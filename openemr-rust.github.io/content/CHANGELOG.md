# Changelog

Releases of the Rust crates on [crates.io](https://crates.io/search?q=openemr).
Every crate in the workspace is released together, at one version. The
project is research work in progress (`W0.13`): a release marks a point in
the history, not a supported version, and the libraries' interfaces change
with the application.

## Unreleased

- Check a client assertion only against a key fit to sign it, as later
  OpenEMR does. A header with no `kid` is refused when the key set holds
  more than one such key.
- Refuse to register a key set with no keys, and to check an assertion
  against one with more than 50, as later OpenEMR does.
- Refuse a client assertion from its `exp` on, as later OpenEMR does; it
  was accepted for a minute after.
- Refuse a token request whose `client_id` is not the client its assertion
  names, as later OpenEMR does.
- Refuse a client's `jwks_uri` that is, or resolves to, shared,
  documentation or benchmarking address space, or a NAT64 form of an
  internal address, as later OpenEMR does. A key set served from such an
  address, a `100.64.0.0/10` overlay network among them, is no longer
  fetched.
- Add FHIR Bulk Data export: `$export` for the system, all patients and a
  group, `$bulkdata-status`, and the files through `Binary`. It needs
  `rest_system_scopes_api` on and a backend service's token.
- Refuse a FHIR write for any other patient when the token is bound to one,
  as an application launched from a chart is. The user's rights alone
  decided before.
- Make a referral's FHIR `Task` when the referral is saved, cancel it when
  the referral goes elsewhere, and email the recipient that they have one
  (`fhir_referral_tasks`, `fhir_referral_notify_recipient`).
- Let an API client limited to an address book entry read that entry's
  tasks and referrals and update its tasks. It was refused everything.
- Accept a FHIR update of a referral's own `Task`, keeping its code, focus
  and owner, and tell the referrer when it is accepted, rejected,
  completed, failed or cancelled (`fhir_referral_tasks`).
- Create the installer's service users with the first user. Without
  `oe-system` a new installation could issue no token to a backend
  service. A migration adds them to installations made earlier.
- Search FHIR orders and referrals (`ServiceRequest`) by `category`,
  `code`, `status`, `intent` and `authored`. They were refused.
- Answer `422` to a write holding a number or date the database does not
  take. It was a `500`.
- Update dependencies, among them `tokio` 1.55.1, `axa-web-session` 0.4.3,
  and in the web app Lily 0.27 with themes 0.18 and Svelte 5.64.
- Search FHIR goals by `lifecycle-status`, the status each is sent with.
- Search FHIR conditions by `code`, `clinical-status`,
  `verification-status`, `onset-date` and `encounter`. They were refused.
- Take a resource type as the modifier of a FHIR reference search
  parameter, as in `patient:Patient=<uuid>`. Most such searches were
  refused, and those of `Task` found nothing.
- Answer `400` to a request that holds a NUL character, which PostgreSQL's
  text cannot. It was a `500`, at sign-in and in both APIs.
- Answer a FHIR date-time search that names the year 0, or a zone 16 hours
  or more from UTC, without a `500`.
- Answer the requests of one session beside each other, no longer in turn.
  Update `axa` to 0.33.0 and `axa-web-session` to 0.4.2, which keeps a new
  sign-in when an older request of the same browser ends after it.

## 0.5.3 — 2026-12-29

- Close `W-04` (`W-36`): match immunization `drug_units`, document
  categories and `files_white_list`, medical devices, address book
  organizations, referrals and transaction fields, insurance swap
  targets, calendar categories, background services, SMART patient
  searches, DSI attributes and duplicate related-person checks under
  `openemr_ci` while preserving exact PHP/binary checks for dose unit
  codes, media types and referral `status_reason`.
- Confirm Rust MSRV N-2 (`1.99` against Rust `1.101`) and update the
  workspace comment in `Cargo.toml`.

- Reject deleted visits consistently across FHIR care plan, goal, order
  and vital sign writes. Require the form, line and encounter to agree
  on the patient and visit when reading or replacing a care plan.
- Recognize imported pregnancy status, intent and care plan options
  when list names or codes differ in case or accents.

- Prevent a FHIR vital sign write from taking over another patient's
  reading through a conflicting form link.
- Preserve Observation UUIDs when imported mapping fields are reordered
  or URL-encoded. Keep separate IDs for different pressure averages.

- Reuse existing FHIR Group UUIDs and find ValueSet options and updates
  when imported resource names or list IDs differ in case or accents.

- Include a related person on a FHIR care team only while their
  relationship with the team's patient is active.
- Resolve imported practitioner roles, care team titles, contact details,
  occupation, industry and smoking status when SQL identifiers or codes
  differ in case or accents.

- Require matching patient IDs across SOAP and vitals form links and
  questionnaire assessment visits. Use the same eligible readings for
  FHIR vital signs and blood pressure averages.
- Recognize imported care plans and goals when their directory or type
  differs in case or accents.

- Keep deleted Observation entries out of FHIR responses when imported
  form directory names differ in case or accents.
- Match clinical note categories, authors, laboratory flags and report
  codes across case and accent differences. Treat space-only category
  codes as missing when choosing between reports and documents.

- Restore fresh non-root MariaDB installs for the PHP recording suite.
- Match imported immunization codes, medication forms and dispense
  options across case and accent differences.
- Allow problem and allergy updates and deletes when the stored type
  differs in case. Exact reads still return no row for those types.
- Reuse existing Location UUIDs and find medication entries and clinical
  list titles when imported names differ in case or accents.
- Match FHIR encounter diagnoses by token while keeping exact type
  matching for unlinked problems, health concerns and allergies.

- Keep FHIR Patient address filters together on one active address row.
  A search can no longer combine a city and state from two different
  additional addresses.
- Ignore case and accents when matching directory list names and
  SNOMED description suffixes, as OpenEMR does.
- Reject invalid release dates and duplicate archive checksums before
  generating Homebrew and Winget package files.

- Support IPv6 loopback in `openemr-server health`, including the default
  development listener on macOS. For 0.5.2, set `BINDING=127.0.0.1`
  when starting the server locally if the health probe cannot reach it.
- Decode category values the same way on consent cards and in SMART
  scope constraints, including malformed percent escapes.

## 0.5.2 — 2026-12-27

- Order ValueSet lists with equal sequences consistently across PostgreSQL locales.
- Preserve encounter drafts when a save response cannot be confirmed.
  Keep providers with identical names separate and clear stale audit results.
- Lock migration targets before validation, check source versions and character
  sets consistently, and roll back if the final report timestamp fails.
- Stream unencrypted document downloads and use the same file path rules
  for migration verification, REST and FHIR.
- Bootstrap the bundled PostgreSQL service with verified TLS. Check image
  provenance, scan the archive before signing and verify the loaded image.
- Isolate destructive test fixtures, check FHIR addresses and documented
  exceptions more precisely, and reject inconclusive mutation results.
- Update Axa to 0.31.1, async-trait to 0.1.95, Lettre to 0.11.27,
  email_address to 0.3.1 and pnpm to 12.31.0. Refresh the Fedora 45 images.

## 0.5.1 — 2026-12-26

Compatible with 0.5.0.

- `axum_session` is 0.23.3 (session ID UUID verification and `__Host-` cookie
  prefix fix), `async-trait` is 0.1.94, and `proc-macro2` is 1.0.112.

## 0.5.0 — 2026-12-26

Not compatible with 0.4.0: the Axa types in `openemr-server`'s interface are
0.31's (a timed-out write now answers `504` instead of `408`, and non-UTF-8
settings are refused at boot in production).

- **Rootless Podman containerization (`CP14.1`–`CP14.26`).** Minimal
  `FROM scratch` runtime images (`server`, `migrate`, `web-assets`,
  `full`) built from signed Fedora 45 RPMs without shells, package
  managers, Docker, or Google registries (`Containerfile`, `containers/`,
  `scripts/container-*.sh`), with CycloneDX SBOMs, SLSA v1 build
  provenance, OpenSSH Ed25519 release signing, paired Trivy and Fedora
  `dnf advisory` vulnerability scans, and an automated independence test
  suite.
- **Mounted secret files (`<NAME>_FILE`) and shell-less health probe.**
  `DB_URL_FILE` (`OS1.3`), `OPENEMR_SESSION_SIGNING_KEY_FILE` and
  `OPENEMR_SESSION_DATABASE_KEY_FILE` (`AC4.42`),
  `OPENEMR_FIRST_USER_PASSWORD_FILE` (`AC4.12`), and
  `OPENEMR_MIGRATE_SOURCE_URL_FILE` / `OPENEMR_MIGRATE_TARGET_URL_FILE`
  (`MG3.17`) read secrets from mounted files without quoting values or
  paths. `openemr-server health [--ready] [--port <port>]` probes
  loopback liveness and readiness without `curl` or a shell (`OS1.12`).
- The crates need Rust 1.99, two releases behind stable 1.101.
- Axa is 0.31.0 (`axa-postgres-sqlx` 0.2.5, `axa-environment` 0.2.2) and
  `axa-web-session` is 0.4.1, in which requests that come together no longer
  end their session. A server still answers one session's requests in turn
  (`AC4.191`).

## 0.4.0 — 2026-12-24

Not compatible with 0.3.0: `openemr-db`'s `tamper_report` returns a
`Report`, `openemr-server`'s `TamperReport` has one more field, and the Axa
types in its interface are 0.28's. Upgrade if you run more than one server
over one database.

- **Signing out ends the session on every server.** With several servers over
  one database, one that had served the session kept a copy, and went on
  taking its cookie after the user had signed out on another (`AC4.45`). Axa
  is 0.28.1 and `axa-web-session` 0.4.0. Each request with a session now
  reads it from the database, about three short queries. A session that
  cannot be read, or not ended, is answered `503`. A server now answers
  the requests of one session in turn, so a slow one holds up that user's
  others (`AC4.191`). While servers of both versions run, those of the old one
  still keep copies.
- **The audit log tamper report says when it did not check everything.** It
  checks 5000 entries at most, as OpenEMR's does, and used to say nothing of
  the rest (`AU5.8`).
- **An import never gives a deleted log row's id to a new one**, which would
  have shown the deletion as a change (`MG3.6`). A database imported earlier
  is worth a look: its next `log` id should be above every `log_id` in
  `log_comment_encrypt`.
- Two consents given at once for one user and app leave one record, so signing
  out removes it (`AC4.112`).
- **After moving from OpenEMR, users authorize their connected apps again.**
  The refresh tokens OpenEMR issued are not accepted. This has always been so,
  but the specification said the opposite (`AC4.147`).
- **The consent page says in words what an app asks for.** It showed the bare
  names of scopes such as `launch/patient`, `api:fhir` and
  `system/*.$export`; now it shows OpenEMR's descriptions (`AC4.161`).
- The OAuth 2 discovery document lists every way a client may authenticate,
  including `private_key_jwt`, and no longer lists response modes and claims
  that are not served (`AC4.80`).
- A request to the authorization server that fails by a panic is written to
  the audit log, as one to the APIs is (`AU5.21`).
- **The web app keeps the keyboard's place.** Deleting, stopping, editing,
  cancelling and saving used to lose the focus, so the next Tab started again
  from the top of the page (`UI8.3`). A form that opens now takes the focus,
  and a question starts on the answer that changes nothing.
- An encounter's notes no longer wait for its vitals to be read (`UI8.5`).
- **A FHIR write keeps the address in use now.** An address that ended in a
  month or a year, such as `2020-05`, was taken for one with no end, and one
  that had ended could replace one that had not; the past address was then
  stored for the patient, practitioner or organization (`FH7.203`, `FH7.209`).

## 0.3.0 — 2026-12-24

Not compatible with 0.2.1: functions of `openemr-server` take other
parameters.

- **The standard API hides sensitive visits**, as the FHIR API does
  (`AP6.138`). A user whose permissions do not cover a visit's sensitivity no
  longer gets the visit, nor its notes, vitals, problems, surgeries, dental
  issues, procedures or documents. OpenEMR's own API returns them. Allergies
  and medications are always shown. Until this release, a client could read
  what the user's screens hide: upgrade if your site marks visits as
  sensitive.
- **TLS is on `aws-lc-rs`**, with a post-quantum key exchange offered first
  (`OS1.7`); `ring` is no longer built. To use it with PostgreSQL 19, add
  `X25519MLKEM768` to the server's `ssl_groups`. Axa is 0.27.1.

## 0.2.1 — 2026-12-24

Compatible with 0.2.0. Only the importer changes.

- **`openemr-migrate` has TLS when it is installed on its own.** Every release
  up to 0.2.0 lacked it, so `cargo install openemr-migrate` gave a command
  that could not read MySQL 8 with an account of the default kind, nor reach a
  source or target on another machine. It stopped with an error and copied
  nothing. It is now tested against MySQL 8.4 as well as MariaDB.
- The importer says so when a source takes a password only over TLS and offers
  none.

## 0.2.0 — 2026-12-23

Not compatible with 0.1.3: functions of `openemr-db` and `openemr-migrate`
take other parameters.

- **An API write is all or nothing.** A write that fails or is refused leaves
  the database as it was. Simultaneous requests no longer give a record two
  ids or two patients one number, and an encounter keeps its number.
- **The importer refuses what it would lose**: columns the schema does not
  have, and tables missing from the source unless named with
  `--allow-missing`. `verify` fails for the same reasons. An earlier import
  is worth verifying again.
- **The importer refuses a target somebody has changed**, also in the tables
  the migrations fill, whose rows it would replace. An import that stops leaves
  the next ids as they were. It now has to connect as the role that ran the
  migrations.
- An upload that fails late no longer leaves its file on disk.
- A text longer than its column is a `400`, where it was a `500`.
- **The web app** no longer writes a new patient over the one being edited, and
  asks before unsaved text is left.
- Security hardening of the sign-in, OAuth 2 and connection checks.
- A FHIR search of `Goal` or `CarePlan` takes several ids in `_id`, and an
  `Encounter` page reads no more than it needs.
- `spec/parity-matrix.md`: how far each area is, and on what evidence.
- A scope whose query has a second `?`, or a name with an unclosed `[`, is read
  as OpenEMR reads it.
- FHIR `Condition` create and update (`POST /fhir/Condition`,
  `PUT /fhir/Condition/:uuid`), the first write through OpenEMR's generic
  FHIR controller, in 29 golden cases.
- FHIR `AllergyIntolerance` create, in 16 golden cases.
- FHIR `Immunization` create and update, in 27 golden cases.
- FHIR `Goal` create and update, in 22 golden cases.
- FHIR `CarePlan` create and update, in 24 golden cases. A care plan line
  with an empty description is read as OpenEMR reads it.
- FHIR `CareTeam` create and update, in 16 golden cases.
- FHIR `PractitionerRole` create and update, in 18 golden cases.
- FHIR `Person` create and update, in 12 golden cases.
- FHIR `Medication` create and update, in 14 golden cases.
- FHIR `Device` create and update, in 15 golden cases; the device read sends
  a stored year or month as it is, as OpenEMR does.
- FHIR `RelatedPerson` create and update, in 20 golden cases.
- FHIR `Appointment` create, in 19 golden cases.
- FHIR `Coverage` create and update, in 25 golden cases.
- FHIR `ServiceRequest` create and update (procedure orders), in 27 golden
  cases.
- The FHIR writes OpenEMR declines (`Group`, `Location`, `DiagnosticReport`,
  `DocumentReference`, `MedicationDispense`, `Procedure`, `Provenance`)
  answer its `405` and reason, in 14 golden cases.
- FHIR `Encounter` create and update, in 20 golden cases.
- FHIR `Observation` writes are routed as OpenEMR routes them and refused with
  its reasons, in 19 golden cases, and vital signs are written, in 33 golden
  cases.
- FHIR `MedicationRequest` create and update, in 24 golden cases.
- FHIR `Task` create and update, with `If-Match` versions and an `ETag`, in 36
  golden cases.
- FHIR searches take `_revinclude=Provenance:target`, each resource followed
  by its provenance, in 13 golden cases; a task's provenance is read by id.
- Thirty FHIR searches take `_lastUpdated`, as OpenEMR reads a date-time,
  in 86 golden cases: `Patient`, `Encounter`, `AllergyIntolerance`,
  `Immunization`, `Practitioner`, `CareTeam`, `RelatedPerson`, `Device`,
  `Specimen`, `Coverage`, `Appointment`, `Medication`, `PractitionerRole`,
  `Person`, `Task`, `Media`, `Goal`, `CarePlan`, `MedicationRequest`,
  `ServiceRequest`, `Procedure`, `MedicationDispense`, `Condition`,
  `DocumentReference`, `DiagnosticReport`, `Organization`, `Location`,
  `ValueSet`, `Group` and `Observation`; `Questionnaire` and `QuestionnaireResponse` answer it as
  OpenEMR does.
- The FHIR patient search takes `email`, `phone`, `telecom`, the address
  parameters, `active`, `generalPractitioner` and the `:missing` modifier, in
  39 golden cases.
- The FHIR patient search takes `_sort`, as OpenEMR orders it; the other
  searches ignore it, as OpenEMR does. 10 golden cases.
- The FHIR `Practitioner`, `Person` and `Organization` searches take `email`,
  `phone`, `telecom` and the address parameters, and `Location` the address
  parameters, in 64 golden cases; each kind of organization passes over a
  parameter its OpenEMR service lacks, as OpenEMR does.
- The FHIR `Task` search takes `authored-on` and `QuestionnaireResponse`
  `authored`, read as `_lastUpdated` is, in 18 golden cases, and `Goal`
  `target-date` and `description`, in 17.
- The FHIR `DiagnosticReport` search takes `code`, sent to the clinical note
  reports or the laboratory ones by its first code as OpenEMR sends it, in
  16 golden cases, and `DocumentReference` takes `type` for clinical note
  documents, in 12. The `Observation` search takes a `code` without a
  category, asking only the kinds whose OpenEMR service supports it, and a
  search naming nothing, in 12. The `Specimen` search takes `identifier`,
  `accession`, `type` and `collected`, which found nothing before, in 17.
- The FHIR `Coverage` search takes `payor` and `type`, in 11 golden cases.
  The capability statement no longer names search parameters that are not
  built (`ServiceRequest`'s, `Coverage` `status`, `MedicationDispense`
  `status` and `type`); the service request ones answer `501`.
- The FHIR capability statement names every search parameter built, not only
  the first of each resource, and a live test asks each of them (`FH7.25`).
- 26 golden cases record FHIR paging: OpenEMR's searches mostly ignore
  `_offset`, so every page is the first; this server pages by it.
- Dependencies updated: Rust crates to their latest (`base64` 0.23,
  `getrandom` 0.4, `sha3` 0.12, and every compatible release), except the
  Axa family, held where it still builds TLS on `ring` (see tasks.md);
  the web app's packages (Lily 0.23 and themes 0.16, TypeScript 7 with
  the Svelte content mapper, Svelte 5.63, Playwright 1.66, Vite 8.4.5), the site's, pnpm
  12.30.1, and the CI actions.
- The browser session holds no FHIR write scope (`AP6.129`).

## 0.1.3 — 2026-12-18

- FHIR `Patient` create and update (`POST /fhir/Patient`,
  `PUT /fhir/Patient/:uuid`), with OpenEMR's checks, recorded against
  PHP OpenEMR in 28 golden cases.
- FHIR `Practitioner` create and update, in 14 golden cases.
- FHIR `Organization` create and update for facilities, in 10 golden cases.

- Examples in the API docs for the migration's value rules and for the
  paths the server keeps from the web build.
- `CONTRIBUTING.md` says how a release is made.

## 0.1.2 — 2026-12-16

- Each crate has its own README, shown on its crates.io page.
- The API documentation has examples, run as tests: passwords and their
  rules, TOTP codes, access decisions, scopes, schema generation, and
  preparing a database.

## 0.1.1 — 2026-12-16

The first release of the libraries and the service, published at the
maintainer's request:
[`openemr-core`](https://docs.rs/openemr-core),
[`openemr-auth`](https://docs.rs/openemr-auth),
[`openemr-schema`](https://docs.rs/openemr-schema),
[`openemr-db`](https://docs.rs/openemr-db),
[`openemr-migrate`](https://docs.rs/openemr-migrate) and
[`openemr-server`](https://docs.rs/openemr-server).

- `openemr` 0.1.1 (2026-12-15) brings the crate's README up to date: FHIR
  read and search, the SMART launches, the clinical screens, and 1,068
  requests recorded from PHP OpenEMR (672 standard API, 396 FHIR) that the
  tests answer the same way.
- `openemr-schema` exports `DATABASE_SQL`, OpenEMR 8.6.0's
  `sql/database.sql`, so `openemr-migrate` no longer reads a file outside its
  own package.
- The fuzz crate (`fuzz/`) is not published.

## 0.1.0 — 2026-12-07

`openemr` only: the crate's README describes the project.

## 0.0.1 — 2026-12-06

`openemr` only: a placeholder holding the crate name.
