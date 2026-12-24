# Audit log

Normative. Prefix `AU5` (registered in [`../index.md`](../index.md)).
What OpenEMR 8.6.0 writes when it records an event, from
`EventAuditLogger::newEvent`, `recordLogItem`, `getEvents`,
`Audit\LogTablesSink::record`, and `interface/reports/audit_log_tamper_report.php`.

## Events

- **AU5.1** An event is one `log` row: `date` (the database clock, whole
  seconds, in the session zone, `SC2.12`), `event`, `category` (the
  event, as `newEvent` sets it), `user`, `groupname`, `comments`,
  `user_notes` (empty), `patient_id`, `success` (1 or 0), `crt_user`
  (empty), `log_from` (`open-emr`), `menu_item_id`, `ccda_doc_id`.
- **AU5.2** `comments` holds the base64 of the comment's UTF-8 bytes, as
  OpenEMR stores it.
- **AU5.3** The checksum is the lower-case hex SHA3-512 of the row's values
  in the order of `AU5.1`, joined with nothing between them, each written
  as PHP's `implode` writes it: null as empty, numbers in decimal. It MUST
  equal PHP's for the same row (vectors from PHP 8.6).
- **AU5.4** Beside each `log` row, one `log_comment_encrypt` row:
  `log_id`, `encrypt` `No`, `checksum`, `checksum_api` empty (no API
  data), `version` 4. **Differs from OpenEMR:** OpenEMR writes the audit
  rows on a connection of their own, so they outlive a rolled-back
  transaction; here they are written on the caller's connection, so a
  caller MUST commit a transaction that holds an audit row even when the
  operation failed. `openemr_db::login::attempt` (`AC4.39`) is such a
  caller: its transaction holds no work that should be undone.
- **AU5.5** Login, API, and password re-entry events (`AC4.35`) are
  always written: `newEvent` has no setting that turns them off.

## API requests

- **AU5.6** An API request's event is a `log` row (`AU5.1`) and one
  `api_log` row: `log_id`, `user_id`, `client_id` (empty when there is
  no OAuth 2 client), `patient_id`, `ip_address` (the client as the audit
  log names it, `AC4.41`), `method`, `request`, `request_url`,
  `request_body`, `response`, and `created_time`, which is the event's
  `date`. Its `log_comment_encrypt` row carries `checksum_api` (`AU5.7`)
  beside `checksum`.
- **AU5.7** `checksum_api` is the lower-case hex SHA3-512 of the
  `api_log` values in the order of `AU5.6`, from `log_id` to
  `created_time`, joined as `AU5.3` joins them. It MUST equal PHP's for
  the same row (vectors from PHP 8.6, `openemr-db/tests/fixtures/audit-api-golden.php`).

- **AU5.16** Each standard API request (`AP6`) to a served site is one such
  event, refused or not (`ApiResponseLoggerListener`): event and category
  `api`, comment "api log", success 1, `user` and `groupname` the token
  user's and `user_id` their id, `client_id` the token's client; all
  empty (`user_id` 0) for a request the bearer check refuses. `patient_id`
  is 0, and `NULL` in `log`, as for any OpenEMR staff token.
- **AU5.17** `request` is the resource of the matched route (`AP6.25`),
  empty when no route matches or the scope check refuses;
  `request_url` the path and query as sent.
- **AU5.18** The global `api_log_option` (default 2) chooses: 0 writes no
  event; 1 leaves `request_body` and `response` empty; 2 stores the request
  body when its media type is `application/json`, `application/fhir+json`
  or `application/x-www-form-urlencoded`, and the response body when its
  `Content-Type` is exactly one of the first two and it is not a file sent
  for download (`Content-Disposition`). A NUL, which
  PostgreSQL text cannot hold, is stored as U+FFFD.
- **AU5.19** The row MUST be written even if the caller leaves once the
  request is accepted. When it cannot be written, a `GET` is answered
  `500` and the data is not sent; another method's answer stands, its
  change being made, and the failure goes to the service log. A request
  whose work panics is answered `500` and its row written too.
- **AU5.20** **Differs from OpenEMR:** the body of a refused request is not
  read (`AP6.95`), so not stored; `request_url` is the path and query as
  sent, where OpenEMR's has `dispatch.php` added and its query rewritten;
  and a download refused "Access denied" is audited here, where OpenEMR
  writes no event.
- **AU5.21** Each request under `/oauth2/default/` is one such event too,
  with no user and no client (`user_id` 0), and `request` empty, whoever
  signs in. `AU5.18` and `AU5.19` hold for it.
- **AU5.22** Secrets MUST NOT be stored from them (`ApiLogRedactor`), each
  replaced by `[REDACTED]`: a query, whole; at `token`, the members
  `client_assertion`, `client_secret`, `code`, `code_verifier`,
  `device_code`, `password` and `refresh_token` of the request and
  `access_token`, `refresh_token` and `id_token` of the response; at
  `registration`, `client_secret` and `registration_access_token`; and at
  every other path the whole request body. A body at `token` or
  `registration` that begins as JSON and does not parse is replaced whole.
  A successful token answer, sent as `application/json; charset=UTF-8`, is
  not stored at all (`AU5.18`). This is the redaction of the OpenEMR image the golden answers were
  recorded from, which hides more than that of the pinned commit.
- **AU5.23** **Differs from OpenEMR:** `client_secret` and
  `registration_access_token` are also removed from what a registered
  client reads back at `client/…`, which OpenEMR stores; no introspection
  answer is stored, as OpenEMR stores none (`AC4.136`); none of
  `login/state` (`AC4.183`), `consent/state` (`AC4.185`) or
  `smart/patient-select/state` (`AC4.186`), which hold a CSRF token, and the
  last patients' details; and a problem
  document (`W-06`), not being `application/json`, is not stored.

## Tamper report

- **AU5.8** The tamper report, as `audit_log_tamper_report.php` makes it
  from `getEvents`, for a date range (both ends inclusive): every
  `log_comment_encrypt` row, joined to its `log` and `api_log` rows,
  where the `log` row's `date` is in range or the `log` row is gone;
  newest `log_id` first, at most 5000 (when there are more, the report says
  that it is not complete). Each column is read as text, a null
  as empty. Then, for each row:
  - no `log` row: reported as deleted, by `log_id`;
  - an empty `checksum` (PHP `empty`: `""` or `"0"`): not reported;
  - a `checksum` shorter than 50 characters is a legacy one: the new value
    is the SHA-1 hex of `date`, `event`, `user`, `groupname`,
    `comments`, `patient_id`, `success`, the stored `checksum` itself,
    and `crt_user`. Because the stored checksum is part of what is hashed,
    such a row never matches and is always reported; this is OpenEMR 8.6's
    behaviour, kept as it is;
  - otherwise the new value is `AU5.3`'s; and, when `checksum_api` is
    not empty, `AU5.7`'s over the `api_log` columns, all empty when that
    row is gone;
  - a row with either value different from what is stored is reported, as
    "Main", "API", or both, with the stored and the new values.

  **Differs from OpenEMR:** OpenEMR stops at 5000 without a word, and can
  then say that no tampering was detected in rows it did not read. The
  report here returns the stored
  `comments`; OpenEMR's page also decrypts and translates them for display,
  and joins `oauth_clients` for the client's name (not yet migrated). The
  user, patient, and event filters of the page are not yet ported.

- **AU5.9** The report's filters, as the page passes them to `getEvents`:
  `form_user` (a `LIKE` pattern on `log.user`), `form_pid` (a `LIKE`
  pattern on `log.patient_id`, as text), and `eventname` (`log.event`
  starts with it; the page clears `type_event` before use, so no suffix
  filter applies). An empty filter is off. The patterns are the user's own,
  so `%` and `_` work as wildcards, as in OpenEMR. A row whose `log` row
  was deleted has no user, patient, or event, so any of these filters
  leaves it out (SQL `NULL LIKE` is not true). `sortby` (`date`, `event`,
  `user`, `groupname`, `patient_id`, `success`, `comments`, `checksum`,
  the values the page's headers set) sorts ascending, `NULL` first, text
  under `openemr_ci` (`SC2.23`); other values are refused (OpenEMR stops
  with an escaping error). Comparisons use `openemr_ci` too. **Differs
  from OpenEMR:** rows equal under the sort are ordered newest `log_id`
  first; MySQL leaves their order open.

## SQL statements

- **AU5.10** A statement is read as `auditSQLEvent` reads it, after PHP's
  `trim`. Never logged: transaction control (`BEGIN`, `START TRANSACTION`,
  `COMMIT`, `ROLLBACK`, `SAVEPOINT`, `RELEASE SAVEPOINT`, `SET
  AUTOCOMMIT =`, any case), the audit log's own statements (`insert into
  log`, `FROM log `, with or without backticks, any case), any containing
  `sequences`, and those starting `SELECT count(`. The query type is the
  first of `select`, `update`, `insert`, `delete`, `replace` the
  statement starts with (any case), else `select`. The comment is the
  statement, then, when there are binds, a space and each bind in single
  quotes, comma-separated, in parentheses (PHP's `(string)`: null and
  false empty, true `1`). The table is looked for in the statement with
  newlines made spaces, cut, for a `select`, before ` where `, and
  otherwise before the first of `(`, ` values `, ` set ` (any case, not at
  the start): the first table of OpenEMR's `LOG_TABLES` list whose name it
  contains (case matters, so `users_secure` counts as `users`) decides the
  category, `other` when none does. **As in OpenEMR:** a statement naming
  any `form_` table, and not `billing`, is decided at the list's first
  entry, so it is `patient-record` and labelled `Billing`. The label is
  `eventCategoryFinder`'s, given the category's value where OpenEMR's code
  expects the query type, so its `delete` branch never applies and an
  unmatched table's label is the category's value. The event is the
  category's value, `-`, and the query type.
- **AU5.11** Whether it is logged (`shouldLogSqlEvent`): never a `select`
  of `other`; always when `gbl_force_log_breakglass` (default true) is
  true and the user is in the ARO group `breakglass` (compared byte for
  byte, never the empty user); otherwise when `enable_auditlog` (default
  true) is true, the query is not a `select` or `audit_events_query`
  (default false) is true, and the category's `audit_events_<value>` is
  true (default true, except `lab-order`, which `globals.inc.php` does not
  list and so is off unless set).
- **AU5.12** A logged statement is one `log` row (`AU5.1`–`AU5.4`): the
  database clock's date, the event, the label as `category`, the session's
  user and group, `success` from the outcome, and `patient_id` the
  request's or session's positive patient id for `patient-record`, else 0.
  **Differs from OpenEMR:** PHP calls `auditSQLEvent` from its database
  layer for every statement; here a caller passes the statements it wants
  audited, so which statements reach it is decided per feature.

## Requests

- **AU5.13** Each request to the service's routes is one `log` row before
  it is served (`logHttpRequest`, which OpenEMR calls from `globals.php`
  on every page), when `enable_auditlog` and `audit_events_http-request`
  (both default true) are true: event `http-request-select` for `GET` and
  any method not listed, `http-request-update` for `POST`, `PUT`, and
  `PATCH`, `http-request-delete` for `DELETE`; the comment the path and,
  when there is one, `?` and the query (`[REDACTED]` in place of an
  authorization server request's, `AU5.22`); user, group, and patient the
  session's, `NULL` when it has none; `success` 1. The health probes are
  not logged, as OpenEMR skips its health check. A request whose row cannot
  be written is refused with a problem document, as OpenEMR's page stops
  when its log write throws. **Differs from OpenEMR:** the web app's own
  files are not logged; OpenEMR's pages and this service's routes are the
  requests that count. The session holds no patient yet, so `patient_id`
  is `NULL`. Also, OpenEMR stores the authorization server's queries, which
  may hold tokens.

## Tamper report service

- **AU5.14** `GET /audit/tamper` serves the tamper report (`AU5.8`,
  `AU5.9`) to a signed-in user who passes `admin`/`super`, as the page
  checks; `401` to anyone not signed in, `403` to anyone else. Its query
  takes the page's names: `start_date` and `end_date`
  (`YYYY-MM-DD HH:MM:SS`; today, by the database clock, from `00:00:00`
  and to `23:59:59` when absent or empty), `form_user`, `form_pid`,
  `eventname`, `sortby`. A start after the end is refused with `400`
  ("Start Date should not be greater than End Date"), as are a date not in
  that form and an unknown sort. The answer is the range used and the
  lines, each `kind` `deleted` (with `log_id`) or `changed` (with `id`,
  `date`, `user`, `patient_id`, `comments`, and `main` and `api`, each
  `null` or `{old, new}`), and `complete`: `false` when there were more
  entries than the report checks (`AU5.8`). **Differs from OpenEMR:** dates are taken only
  in that form, not in the site's date format; the page converts.

## Tamper report page

- **AU5.15** The web page `/reports/audit-tamper` shows the report
  (`AU5.14`) as `audit_log_tamper_report.php` does, all its text through
  `xl` (`TR13`): heading "Audit Log Tamper Report"; a form with Start Date
  and End Date (today's range when opened, the range used shown after
  each load), Include Checksum, and Refresh; the headings Log Types, ID,
  Date, User, PatientID, Comments, and, with checksums, Tampered Checksum
  and Original Checksum (each the new, then the stored value, Main above
  API). Date, User, PatientID, Comments, and Tampered Checksum sort by
  `date`, `user`, `patient_id`, `comments`, and `checksum`. A changed
  row's Log Types is "Main and API", "Main", or "API"; a deleted row is
  "The log entry with following id has been deleted: <id>". With lines, the
  page says "Following rows in the audit log have been tampered"; without,
  "No audit log tampering detected in the selected date range." When the
  report is not complete the page says so in an alert, and then never that no
  tampering was detected in the range. A comment
  is shown base64-decoded, trimmed, bytes that are not UTF-8 as `?`, and a
  leading `success` or `failure` and ` encounter` translated. A refusal
  shows its reason; anyone not signed in is sent to sign in; a user without
  `admin`/`super` is told "You do not have permission to view this
  report." **Differs from OpenEMR:** the patient is chosen by id, as there
  is no patient finder yet; encrypted comments (`encrypt` `Yes`) are not
  decrypted; the sort headers are buttons, marked `aria-sort`.

## Not yet specified

The patient-portal form of `newEvent`, ATNA (syslog) output, the API
request middleware that will call `record_api`.

## Evidence

| Id | Test |
| --- | --- |
| AU5.1–AU5.3 | `openemr-db` `audit::tests::checksums_match_openemrs` (three rows, checksums and stored comments from PHP 8.6) |
| AU5.1–AU5.5 | live `logins_count_lock_rehash_and_expire_as_in_openemr`: every attempt's row, comment, and recomputed checksum |
| AU5.21–AU5.23 | `openemr-server` live `tests/oauth.rs` `the_authorization_server_audits_without_secrets`; `api_log_redact::tests` |
| AU5.16–AU5.18, AU5.20 | `openemr-server` live `tests/oauth.rs` `each_api_request_is_one_api_log_row`; `api_log::tests` (which bodies are stored) |
| AU5.19 | `api_log::tests::only_a_get_is_refused_when_its_event_cannot_be_written`; live `tests/oauth.rs` `each_api_request_is_one_api_log_row` (`a_caller_who_leaves_is_audited`: the caller gone while the work waits); live `tests/audit_always.rs` `a_request_that_panics_is_answered_and_audited` (the authorization server); `work::tests::a_panic_is_no_answer` |
| AU5.7 | `openemr-db` `audit::tests::api_checksums_match_openemrs` (two rows, from PHP 8.6) |
| AU5.8 | `openemr-db` `audit::tests::the_report_judges_rows_as_openemr_does` (legacy SHA-1 value from PHP 8.6); live `tests/audit.rs` `the_tamper_report_finds_edits_and_deletions`: untouched rows pass, an edited `log` row fails Main, an edited `api_log` row fails API, a deleted `log` row is reported by id; `a_report_says_when_it_did_not_check_everything` |
| AU5.6 | live `the_tamper_report_finds_edits_and_deletions`: the stored `checksum_api`, `client_id`, and `created_time` |
| AU5.4 | `openemr-schema` golden test for `20261205000700_audit_checksums.sql` |
| AU5.9 | `openemr-db` live `the_tamper_report_filters_and_sorts_as_get_events_does` (user and patient patterns ignoring case and accents, event prefix, empty filters off, four sorts with `NULL` first and ties by `log_id`, an unknown sort refused, a deleted row left out by a user filter) |
| AU5.10, AU5.11 | `openemr-db` `tests/sql_audit.rs` `statements_are_judged_as_openemr_judges_them`: 49 statements and configurations against OpenEMR 8.6.0's own `EventAuditLogger` under PHP 8.6 with stand-ins for its database, session, and clock (event, label, comment with binds, patient id, success, or not logged); fails when the `form_` quirk is removed (2026-12-06) |
| AU5.11, AU5.12 | `openemr-db` live `a_logged_statement_is_one_log_row` (defaults from the globals, `lab-order` off; the row as written; a `select` skipped, then logged for a breakglass user) |
| AU5.13 | `openemr-server` live `tests/http_audit.rs` `each_request_is_one_log_row_before_it_is_served` (a `GET` and a `POST` with path, query, and no user; health probes not logged; off with either global off) |
| AU5.14 | `openemr-server` live `tests/tamper_report.rs` `only_an_administrator_reads_the_tamper_report` (401, 403 for `doc`, an edited row reported to `admin` as changed with Main, today by default, a reversed range, a bad date, and an unknown sort refused); `audit::tests::timestamps_are_checked` |
| AU5.15 | `openemr-web` `src/lib/audit.test.ts` (dates, the query, each answer, Log Types, comments); browser `e2e/audit.spec.ts` (refused to a non-administrator; today by default; a tampered row with Main, its date, decoded comment, and checksums; a reversed range refused with its reason; axe finds no WCAG 2.2 AA violation in each state) |
