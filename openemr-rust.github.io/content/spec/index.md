# The openemr-rust specification

This directory is the **root of the specification tree**. It is normative for
the repository: what the crates are, how they relate, what an identifier
means, what a parity claim means, and how a change lands. The plan is
[`plan.md`](../plan.md); the work list is [`tasks.md`](../tasks.md). Neither
is normative.

Requirements use RFC 2119 keywords (MUST, SHOULD, MAY). Every normative
statement has a stable identifier. The trace is: OpenEMR behavior or a
standard → requirement → code → test → matrix.

Requirement prefix for this document: `W0`.

## Single source of truth

- **W0.1** A normative statement MUST exist in exactly one place in this
  repository.
- **W0.2** A README, rustdoc comment, `CLAUDE.md`, `AGENTS.md`,
  `plan.md`, `tasks.md`, or commit message is descriptive. Where one
  disagrees with a specification, the specification governs and the other
  file has a defect.
- **W0.3** Documentation MUST NOT claim more than is verified. "The same code
  path works elsewhere" is not evidence.
- **W0.4** Every known divergence between specification, documentation,
  code, and PHP OpenEMR MUST appear in an audit register with evidence a
  reader can check. A gap not written down reads as a pass.
- **W0.5** A requirement MUST be written before the code that implements it
  lands.

## Identifiers

- **W0.6** Identifiers are permanent. A withdrawn requirement keeps its
  identifier, with a note saying why. Identifiers are never reused or
  renumbered.
- **W0.7** Each specification document takes its own prefix, registered
  below. No document MAY allocate identifiers under another document's
  prefix.
- **W0.8** A citation outside its own directory, in code, tests, commit
  messages, and findings, SHOULD use the qualified form `<domain>:<id>`, for
  example `api:AP3.4`.

| Prefix | Domain | Document | Status |
| --- | --- | --- | --- |
| `W0` | repository | this file | written |
| `OS1` | operations: PostgreSQL 19, TLS, multi-site, configuration, backup, packaging | [`operations/index.md`](operations/index.md) | written: `OS1.1`–`OS1.8`, `OS1.10`–`OS1.15` |
| `SC2` | schema: MySQL to PostgreSQL generation rules | [`schema/index.md`](schema/index.md) | written: `SC2.1`–`SC2.25` |
| `MG3` | migration: MySQL import and verifier | [`migration/index.md`](migration/index.md) | written: `MG3.1`–`MG3.18` |
| `AC4` | access: authentication, MFA, ACL, OAuth 2, SMART | [`access/index.md`](access/index.md) | ACL and passwords written: `AC4.1`–`AC4.12`, `AC4.20`–`AC4.24`, `AC4.30`–`AC4.193` |
| `AU5` | audit: logs, hash chain, ATNA | [`audit-log/index.md`](audit-log/index.md) | events, API rows, tamper report, SQL statements, requests, report page, API request events written: `AU5.1`–`AU5.23` |
| `AP6` | standard REST API | [`api/index.md`](api/index.md) | surface, route table, bearer tokens, version and product, resource scopes and ACL, lists, service answers, facilities, practitioners, users, facility and practitioner writes, patients and their writes, encounters and their writes, SOAP notes, vitals, medical problems, allergies, medications, surgeries, dental issues, appointments, immunizations, drugs, prescriptions, procedures, insurance companies, documents, employers, insurance policies, charge reopening, messages, transactions, background services, session callers, additions for the user interface written: `AP6.1`–`AP6.144` |
| `FH7` | FHIR R4, US Core, Bulk Data | [`fhir/index.md`](fhir/index.md) | route table, access the request checks, the patient read and search, and the two public documents, the patient context and encounters, conditions, allergies, immunizations, medication requests, vital signs, laboratory results, smoking, practitioners, organizations, locations, procedures, laboratory reports, goals, care plans, care teams, related persons, devices, specimens, service requests, referrals, clinical note reports, clinical note documents, filed documents, advance directives, observation form entries, stated preferences, occupations, sexual orientation, pregnancy, advance directive observations, average blood pressures, coverage, appointments, provenance, medications, dispenses, practitioner roles, persons, groups, tasks, media, questionnaires, responses, value sets and operation definitions, and the patient, practitioner, organization, condition, immunization, goal, care plan, care team, practitioner role, person, medication, device, related person, coverage and service request and encounter writes, the allergy and appointment creates, the observation, medication request and task writes, the writes OpenEMR declines, and provenance included in searches, paging, searches by change, the patient sort and remaining searches, and the telecom and address searches of practitioners, persons, organizations and locations, the task and response dates, the goal target and description, the report and note document codes, the observation code, the specimen searches, the coverage payor and type, bulk data export, a referral's own task, clients limited to an address book entry, writes limited to a token's patient, typed reference searches, and condition, service request and goal status searches written: `FH7.1`–`FH7.352` |
| `UI8` | user interface | [`ui/index.md`](ui/index.md) | screen inventory and the patient finder, demographics, encounter list, and encounter notes and vitals, writing a note and vitals, problems, medications, appointments, allergies, new patients and editing, editing a note, adding problems, medications, surgeries and dental issues changing and deleting them, adding and deleting allergies, insurance, prescriptions, immunizations, employers and transactions read, the day's calendar, opening an encounter, deleting an appointment, the week's calendar, adding a referral, laboratory results, the About page, an encounter's details, stopping a prescription, changing a referral, changing an encounter, the most recent vitals, the other transaction types and changing them, the month's calendar, the vitals over time and their graph, a day's providers side by side, the audit report in the menu written: `UI8.1`–`UI8.47` |
| `BL9` | billing and X12 | `billing/index.md` | planned |
| `IO10` | C-CDA, QRDA, HL7 v2, Direct | `interop/index.md` | planned |
| `CQ11` | CDR, CQM, AMC | `quality/index.md` | planned |
| `PT12` | patient portal | `portal/index.md` | planned |
| `TR13` | translation: `xl()` and language direction | [`translation/index.md`](translation/index.md) | written: `TR13.1`–`TR13.12` |
| `CP14` | containerization: rootless Podman, `Containerfile`, OCI images, supply-chain independence | [`containerization-with-podman/index.md`](containerization-with-podman/index.md) | written: `CP14.1`–`CP14.26` |
| `RV` | Rust toolchain and MSRV | `rust-msrv/index.md` | planned |
| `W-` | repository audit findings | [`audit.md`](audit.md) | written |

## Source of truth for parity

- **W0.9** The parity target is OpenEMR **8.6.0**, database schema version
  **589**, ACL version **15**, as published in `openemr/openemr`. A later
  OpenEMR release MUST be adopted as a named delta with its own requirements,
  not by editing existing ones.
- **W0.10** Where OpenEMR's behavior and a standard it implements disagree
  (FHIR, US Core, SMART, X12, C-CDA), the requirement MUST say which one this
  project follows and why. The disagreement MUST be recorded in the audit
  register.
- **W0.11** Where this project deliberately differs from OpenEMR, the
  requirement MUST say so in the words "differs from OpenEMR", with the
  reason.

## Parity ladder

- **W0.12** Each feature has one level, recorded in
  [`parity-matrix.md`](parity-matrix.md):

  | Level | Means | Evidence required |
  | --- | --- | --- |
  | **Specified** | Requirements exist. | The requirement identifiers. |
  | **Implemented** | Code exists and its own tests pass. | Test names that cite the requirements. |
  | **Parity-tested** | Matches PHP OpenEMR 8.6.0. | A golden-response or golden-output suite recorded against PHP OpenEMR, passing in CI. |
  | **Certified-tested** | Passes the external tool for that criterion. | The tool, its version, the date, and the result file (Inferno, Cypress, C-CDA validator). |

- **W0.13** A level MUST NOT be claimed without its evidence. Passing an
  external test tool is not ONC certification, and no document MAY describe
  this project as certified, HIPAA-compliant, or production-ready without the
  evidence those words require.

## Architecture

- **W0.14** The repository is one Cargo workspace, plus one pnpm package,
  `openemr-web`, for the user interface.
- **W0.15** `openemr-core` MUST NOT depend on another workspace crate, an
  async runtime, a database driver, or an HTTP library.
- **W0.16** Dependencies MUST point inward, toward `openemr-core`. Only
  `openemr-server` MAY depend on every crate.
- **W0.17** A clinical, billing, or access rule MUST be enforced below the
  HTTP layer, so it applies equally to the API, the UI, the portal, the
  importer, and background jobs.
- **W0.18** The HTTP service MUST be built on Axum and Axa. Errors MUST be
  RFC 9457 problem documents.
- **W0.19** Database access MUST use sqlx, at the version Axa depends on.
  Queries SHOULD use the compile-time checked macros, with the offline cache
  committed and checked in CI.
- **W0.20** The runtime database MUST be PostgreSQL 19 or later. MySQL and
  MariaDB are import sources only.
- **W0.21** A crate MUST NOT be created by copying another crate.
- **W0.38** The user interface MUST be built with SvelteKit 3, Svelte 5,
  and the Lily Design System (`@lilydesignsystem/svelte-*`), as a static
  build (`@sveltejs/adapter-static`), served by `openemr-server` (`OS1.8`)
  or by any static web server (`W0.44`). A screen MUST NOT be built from another
  component library where a Lily component exists for that purpose.
- **W0.39** The user interface MUST read and write only through the
  project's own REST and FHIR APIs. It MUST NOT have its own server-side
  data access.
- **W0.40** Every screen MUST meet WCAG 2.2 AA, checked by automated tests in
  CI. Lily targets AAA; a screen that falls short of AAA MUST say where.
  The automated check is axe-core (`openemr-web/e2e/a11y.spec.ts`, rules
  tagged WCAG 2.0, 2.1, and 2.2 A and AA) on every page in each of its
  states, signed out and signed in; a new page MUST be added to it. axe
  finds only part of what WCAG asks, so it does not by itself show a
  screen meets AA, and AAA is not yet checked.


### Front end and back end

- **W0.41** The front end and the back end MUST be separate programs. The
  front end is `openemr-web` (`W0.38`): every page a person sees, with its
  script, styles, and words. The back end is the Cargo workspace
  (`openemr-server` and the crates under it): data, rules (`W0.17`), and
  storage. Each MUST build, test, and release on its own; neither imports,
  includes, or generates code from the other.
- **W0.42** The back end MUST answer only data: JSON, FHIR JSON, RFC 9457
  problem documents, files a user asked for, and redirects. It MUST NOT
  render HTML pages. Amended 2026-12-07: the OAuth 2 pages, rendered by the
  back end until then, are the front end's.
- **W0.43** The only interface between them MUST be the HTTP API this
  specification states (`AP6`, `AC4`'s `/auth` and `/oauth2`, `FH7`,
  `TR13.6`, `AU5.14`). The front end MUST NOT rely on behaviour the
  specification does not state: a page that needs something new needs its
  endpoint specified first. `W0.39` is the same rule seen from the data.
- **W0.44** Each MUST run without the other's build. The back end serves
  every API with no front end (`OS1.8` with `OPENEMR_WEB_DIR` unset). The
  front end is a static build that any static web server can host; served
  by the back end (`OS1.8`) or behind one reverse proxy with it, the two
  share an origin, which is the only deployment specified so far. A front
  end on another origin (CORS, cookies, the API's base URL) is not yet
  specified.
- **W0.45** Their checks MUST be separate. The back end's (`cargo`, the
  live tests, the golden replay) MUST NOT need Node or the front end's
  build; the front end's (`pnpm`: type checks, unit tests, Playwright,
  axe) exercise the back end only over HTTP.
## Clinical safety

- **W0.22** A resource that was deleted or deactivated MUST answer `410
  Gone`. One that never existed MUST answer `404 Not Found`. Clinical
  history MUST NOT be removed by an application path.
- **W0.23** A failed migration or verification MUST stop and report. It MUST
  NOT continue with partial data.
- **W0.24** A read or write of patient data MUST be audited with who, what,
  when, and from where. Audit records MUST be append-only and tamper-evident.
- **W0.25** Identifiers that external systems already hold, such as
  `uuid_registry` values exposed through FHIR, MUST NOT change during
  migration.

## Security and supply chain

- **W0.26** `unsafe_code` is forbidden in every crate.
- **W0.27** Connections to a remote database MUST use verified TLS with no
  plaintext fallback.
- **W0.28** Every cryptographic dependency in the lock file MUST be named in a
  cryptography inventory. The `ring` provider MUST NOT be built unless the
  inventory records an exception.
- **W0.29** A token verifier MUST NOT take its algorithm from the token alone.
  The allowed algorithms are fixed per issuer or per client.
- **W0.30** Patient data MUST NOT appear in logs, error bodies, panic
  messages, or test fixtures committed to the repository, except synthetic
  data marked as synthetic.

## Quality gates

- **W0.31** The tree MUST build with zero warnings under `-D warnings` and
  clippy `pedantic`.
- **W0.32** `missing_docs`, `missing_errors_doc`, and `missing_panics_doc`
  MUST be `deny`.
- **W0.33** Release builds MUST enable `overflow-checks`.
- **W0.34** Every parser of input from outside the process MUST have a fuzz
  target.
- **W0.35** A claim about CI MUST cite a run. Read the latest run before
  writing one.

- **W0.46** Live fixtures that replace site data, delete rows by range or
  recreate tables MUST run in a private database created for the test or
  suite. They MUST leave the supplied database intact and drop only databases
  they created. This includes OAuth and golden replay, browser tests and
  the import of OpenEMR's installer fixtures.
  Routine live runs MUST exclude optional fixture writers. Explicitly
  selected writers and live tests MUST fail on missing prerequisites.
  A golden recording limited to a named group MUST leave answers outside
  that group untouched. An unknown or empty selection MUST fail before
  loading fixtures. Replay MUST always check the full set.

## License

- **W0.36** The repository and every crate in it MUST be licensed
  `GPL-3.0-or-later`, the same license as OpenEMR (its `composer.json`
  declares `GPL-3.0-or-later`, and its `LICENSE` is the GNU GPL v3 text).
  If OpenEMR changes its license, this requirement MUST be revisited as a
  named delta (`W0.9`), not edited silently.
- **W0.37** Every dependency MUST be under a license compatible with
  GPL-3.0-or-later. CI MUST enforce this with an allow-list.

## Change history

| Date | Change |
| --- | --- |
| 2026-12-05 | Created: `W0.1`–`W0.35`, prefix register, parity ladder. |
| 2026-12-05 | Added `W0.36`–`W0.37`: license matches OpenEMR. |
| 2026-12-05 | Added `W0.38`–`W0.40`: SvelteKit 3, Svelte 5, and Lily Design System UI. |
| 2026-12-06 | `W0.40`: names the axe-core check and its limits. |
| 2026-12-06 | Registered `TR13`, translation. |
| 2026-12-06 | `AP6` written: the standard API's surface and its 100 routes. |
| 2026-12-06 | `MG3` written: the importer's run, values, files, report, and verifier. |
| 2026-12-06 | `MG3.17` added: the importer's command (environment, transport, target schema, exit status); `MG3.4` names a row without a primary key by its identity column; `MG3.8` refuses non-UTF-8 character sets; `MG3.14` follows OpenEMR's `path_depth` file lookup, skips deleted and expired documents, and fails on CouchDB documents; `MG3.16` defines its canonical value form. |
| 2026-12-06 | `AC4.74`–`AC4.80` written in `access/oauth2.md`: the OAuth 2 server's endpoints, grants and lifetimes, PKCE, and discovery, each difference from OpenEMR marked. |
| 2026-12-06 | `AC4.81`–`AC4.91`: dynamic client registration; `post_logout_redirect_uris` validated, unlike OpenEMR. |
| 2026-12-06 | `AC4.92`–`AC4.99`: the authorization request; a disabled client refused at `authorize`, and no exception text in a 500, unlike OpenEMR; `AC4.74` corrected to `provider/login` and `client/<path>`. |
| 2026-12-06 | `AC4.100`–`AC4.106`: the OAuth 2 login, with the second factor for staff; patient (portal) login refused until `PT12`. |
| 2026-12-06 | `AC4.107`–`AC4.113`: consent, denial, scope narrowing, the code, and the trusted-user record. |
| 2026-12-06 | `AC4.114`–`AC4.121`: the token endpoint, client secrets, `private_key_jwt` assertions (RS384 only), replay records per client (unlike OpenEMR), and the code exchange. |
| 2026-12-06 | `AC4.122`–`AC4.128`: the password grant with its TOTP step, refresh rotation; patient password grant refused until `PT12`. |
| 2026-12-06 | `AC4.129`–`AC4.135`: the access token, the token response, launch context, and the ID token; no unverified `email_verified` claims, unlike OpenEMR. |
| 2026-12-06 | `AC4.136`–`AC4.141`: token introspection; nothing disclosed about an inactive token, a string `scope`, and the no-store headers sent, unlike OpenEMR. |
| 2026-12-06 | `AC4.142`–`AC4.149`: logout, and the site's OAuth 2 keys kept as OpenEMR keeps them so its tokens survive migration; the JWK document. |
| 2026-12-06 | `AC4.150`–`AC4.156`: the scope grammar, permissions and constraints, and when a set of scopes grants one. |
| 2026-12-06 | `AC4.157`–`AC4.162`: the server's scope list, scope validation and narrowing, descriptions; no module scopes, and patient write scopes held until `FH7`. `AC4.116` and `AC4.146` cite `AC4.56` for database encryption. |
| 2026-12-06 | `AC4.163`–`AC4.167`: the consent cards, their categories, and how a consent form narrows the request. |
| 2026-12-06 | `AC4.168`–`AC4.174`: SMART launch tokens, EHR launch without screens, patient selection, and the style object; an unknown patient refused and the style served as an object, unlike OpenEMR. |
| 2026-12-06 | `AC4.175`–`AC4.179`: reading a registration, token rotation, and decision support source attributes. |
| 2026-12-06 | `AC4.180`: OAuth 2 error bodies are RFC 6749 objects; the conflict with `W0.18` added to `W-06`. |
| 2026-12-06 | `AC4.181`–`AC4.182`: the site, the base URL and the system-scopes setting; `AC4.74`'s 404 is a `W0.18` problem document; `AC4.157` cites `AC4.182`, not `AC4.85`. |
| 2026-12-06 | `AC4.148`: the keys are checked once per process, not per request, and the file modes are set whatever the umask. |
| 2026-12-06 | `AC4.84`: metadata of the wrong JSON type is an OAuth 2 error, unlike OpenEMR. |
| 2026-12-06 | `AC4.93`–`AC4.97`, `AC4.180`: corrected from league/oauth2-server 8.5.5's code: the order of the checks, a missing `client_id` is `unsupported_response_type`, loopback redirect URIs, the challenge method, error members include `message`, `state` added to error redirects (unlike OpenEMR). |
| 2026-12-06 | `AC4.100`, `AC4.102`: the login page is server-rendered with no script and strict headers; staff email is not checked, as in OpenEMR. |
| 2026-12-06 | `AC4.103`: the login held in the session for the code instead of re-posted credentials; security keys unavailable on the scriptless login page. |
| 2026-12-06 | `AC4.109`: the deny redirect as league builds it; `AC4.111`, `AC4.112`: an opaque random code, stored only as its SHA-256, with what it binds as JSON. |
| 2026-12-06 | `AC4.115`, `AC4.121`, `AC4.129`: a public client's enabled and grant checks, when a code is spent, the opaque refresh token kept as its digest, whole-second token times. |
| 2026-12-06 | `AC4.117`: whose assertions are checked, the order of the key set and claims, a missing `exp`, and the `kid` choosing the key. |
| 2026-12-06 | `AC4.121`, `AC4.128`: the refresh token carries its access token's id; when a refreshed response holds a refresh token; the refresh checks' order and messages. |
| 2026-12-06 | `AC4.86`: a stored `grant_types` naming no supported grant; `AC4.126` corrected: the password grant's refresh token only with `offline_access`. |
| 2026-12-06 | `AC4.119` corrected: a client credentials request without an assertion is `invalid_request`. |
| 2026-12-06 | `AC4.139`: the access token MUST be stored; `AC4.140`: refresh tokens found by digest, their scopes from their access token, no `jti`. |
| 2026-12-06 | `AC4.145`: the logout 401 is a `W0.18` problem document pending `W-06`. |
| 2026-12-06 | `AC4.171`: name matching; the search form is always shown. |
| 2026-12-06 | `AC4.174`: how the primary logo is found. |
| 2026-12-06 | `AC4.81`, `AC4.83`: an empty body, `{}` and a list reach the scope check, with league's empty-scope hint (golden harness). |
| 2026-12-06 | `AP6.2` amended; `AP6.10`–`AP6.23` written: bearer tokens for the standard API, `GET /api/version`, `GET /api/product`. |
| 2026-12-06 | `AP6.1`, `AP6.2`, `AP6.21` amended; `AP6.24`–`AP6.27` written: route matching, resource scopes, and the ACL check. |
| 2026-12-06 | `W0.38` amended; `W0.41`–`W0.45` written: the front end and the back end are separate programs, joined only by the specified API. |
| 2026-12-06 | `AP6.21` amended; `AP6.28` written: `GET /api/list/:list_name`. |
| 2026-12-06 | `AP6.21` amended; `AP6.29`–`AP6.33` written: service answers, links, missing uuids, `GET /api/facility`, `GET /api/facility/:fuuid`. |
| 2026-12-06 | `AP6.21` amended; `AP6.34`, `AP6.35` written: `GET /api/practitioner`, `GET /api/practitioner/:pruuid`. |
| 2026-12-06 | `AP6.21` amended; `AP6.36`, `AP6.37` written: `GET /api/user`, `GET /api/user/:uuid`. |
| 2026-12-06 | `AP6.21` amended; `AP6.38`–`AP6.40` written: the facility write checks, `POST /api/facility`, `PUT /api/facility/:fuuid`. |
| 2026-12-06 | `AP6.21` amended; `AP6.41`–`AP6.43` written: the practitioner write checks, `POST /api/practitioner`, `PUT /api/practitioner/:pruuid`. |
| 2026-12-06 | `AP6.21` amended; `AP6.44`–`AP6.46` written: `GET /api/patient`, its pages and sorts, the patient record, `GET /api/patient/:puuid`. |
| 2026-12-06 | `AP6.21` amended; `AP6.47`–`AP6.49` written: the patient write checks and active status, `POST /api/patient`, `PUT /api/patient/:puuid`. |
| 2026-12-06 | `AP6.21` amended; `AP6.50`–`AP6.52` written: the encounter record, `GET /api/patient/:puuid/encounter`, `GET /api/patient/:puuid/encounter/:euuid`. |
| 2026-12-06 | `AP6.21` amended; `AP6.53`–`AP6.55` written: `POST /api/patient/:puuid/encounter`, `PUT /api/patient/:puuid/encounter/:euuid`. |
| 2026-12-06 | `AP6.21` amended; `AP6.56`–`AP6.58` written: the SOAP note reads, `POST` and `PUT`. |
| 2026-12-06 | `AP6.21` amended; `AP6.59` written: the vitals reads. |
| 2026-12-06 | `AP6.21` amended; `AP6.60`, `AP6.61` written: the vitals `POST` and `PUT`. |
| 2026-12-06 | `AP6.21` amended; `AP6.62`–`AP6.65` written: the medical problem reads and diagnosis coding. |
| 2026-12-06 | `AP6.21` amended; `AP6.66`–`AP6.68` written: the medical problem writes. |
| 2026-12-06 | `AP6.21` amended; `AP6.69`, `AP6.70` written: the allergies. |
| 2026-12-06 | `AP6.21` amended; `AP6.71`, `AP6.72` written: the medications, surgeries and dental issues. |
| 2026-12-07 | `AP6.21` amended; `AP6.73`–`AP6.76` written: the appointments. |
| 2026-12-07 | `AP6.21`, `AP6.30` amended; `AP6.77`, `AP6.78` written: the immunizations. |
| 2026-12-07 | `AP6.21` amended; `AP6.79`, `AP6.80` written: the drugs. |
| 2026-12-07 | `AP6.21` amended; `AP6.81`–`AP6.84` written: the prescriptions. |
| 2026-12-07 | `AP6.21` amended; `AP6.85`, `AP6.86` written: the procedures. |
| 2026-12-07 | `AP6.21` amended; `AP6.87`–`AP6.91` written: the insurance companies. |
| 2026-12-07 | `AP6.21` amended; `AP6.92`–`AP6.97` written: the patient documents. |
| 2026-12-07 | `AP6.21` amended; `AP6.98`–`AP6.101` written: the patient employers. |
| 2026-12-07 | `AP6.21` amended; `AP6.102`–`AP6.108` written: the patient insurance policies. |
| 2026-12-07 | `AP6.21` amended; `AP6.109`–`AP6.112` written: reopening charges. |
| 2026-12-07 | `AP6.21` amended; `AP6.113`–`AP6.118` written: patient messages and transactions. |
| 2026-12-09 | `FH7.199` written: `OperationDefinition`, none defined. |
| 2026-12-09 | `FH7.24` and the route table amended; `FH7.196`–`FH7.198` written: `ValueSet` read and search. |
| 2026-12-09 | `FH7.24` amended; `FH7.193`–`FH7.195` written: `QuestionnaireResponse` read and search. |
| 2026-12-09 | `FH7.24` amended; `FH7.190`–`FH7.192` written: `Questionnaire` read and search. |
| 2026-12-09 | `FH7.24` amended; `FH7.187`–`FH7.189` written: `Media` read and search. |
| 2026-12-09 | `FH7.24` amended; `FH7.184`–`FH7.186` written: `Task` read and search. |
| 2026-12-09 | `FH7.24` and the route table amended; `FH7.181`–`FH7.183` written: `Group` read and search. |
| 2026-12-09 | `FH7.24` amended; `FH7.178`–`FH7.180` written: `Person` read and search. |
| 2026-12-09 | `FH7.24` amended; `FH7.175`–`FH7.177` written: `PractitionerRole` read and search. |
| 2026-12-09 | `FH7.24` amended; `FH7.172`–`FH7.174` written: `MedicationDispense` read and search. |
| 2026-12-09 | `FH7.24` amended; `FH7.169`–`FH7.171` written: `Medication` read and search. |
| 2026-12-09 | `FH7.24` amended; `FH7.166`–`FH7.168` written: `Provenance` by id. |
| 2026-12-09 | `FH7.24` amended; `FH7.162`–`FH7.165` written: `Appointment` read and search. |
| 2026-12-09 | `FH7.24` amended; `FH7.158`–`FH7.161` written: `Coverage` read and search. |
| 2026-12-09 | `FH7.64` amended; `FH7.155`–`FH7.157` written: average blood pressures. |
| 2026-12-09 | `FH7.64` and `FH7.144` amended; `FH7.153`, `FH7.154` written: advance directive observations; a search by patient alone. |
| 2026-12-09 | `FH7.64`, `FH7.72` and `FH7.144` amended; `FH7.151`, `FH7.152` written: pregnancy observations; `social-history` and `survey` searches. |
| 2026-12-09 | `FH7.64` amended; `FH7.148`–`FH7.150` written: occupation and sexual orientation observations. |
| 2026-12-09 | `FH7.64` amended; `FH7.145`–`FH7.147` written: stated preference observations. |
| 2026-12-08 | `FH7.64` amended; `FH7.142`–`FH7.144` written: observation form entries. |
| 2026-12-08 | `FH7.132`, `FH7.135` and `FH7.139` amended; `FH7.140`, `FH7.141` written: advance directives. |
| 2026-12-08 | `FH7.132` and `FH7.135` amended; `FH7.136`–`FH7.139` written: filed documents and `Binary`. |
| 2026-12-08 | `FH7.24` amended; `FH7.132`–`FH7.135` written: clinical note documents. |
| 2026-12-08 | `FH7.93` and `FH7.96` amended; `FH7.128`–`FH7.131` written: clinical note reports. |
| 2026-12-08 | `FH7.122` and `FH7.125` amended; `FH7.126`, `FH7.127` written: referrals as `ServiceRequest`. |
| 2026-12-08 | `FH7.24` amended; `FH7.122`–`FH7.125` written: `ServiceRequest` read and search, procedure orders only. |
| 2026-12-08 | `FH7.24` amended; `FH7.118`–`FH7.121` written: `Specimen` read and search. |
| 2026-12-08 | `FH7.24` amended; `FH7.114`–`FH7.117` written: `Device` read and search. |
| 2026-12-08 | `FH7.24` and `FH7.108` amended; `FH7.109`–`FH7.113` written: `RelatedPerson` read and search. |
| 2026-12-08 | `FH7.24` amended; `FH7.105`–`FH7.108` written: `CareTeam` read and search. |
| 2026-12-08 | `FH7.24` amended; `FH7.101`–`FH7.104` written: `CarePlan` read and search. |
| 2026-12-08 | `FH7.24` amended; `FH7.97`–`FH7.100` written: `Goal` read and search. |
| 2026-12-08 | `FH7.24` amended; `FH7.93`–`FH7.96` written: `DiagnosticReport` read and search, laboratory only. |
| 2026-12-08 | `FH7.24` amended; `FH7.87`–`FH7.92` written: `Procedure` read and search. `FH7.91` awaits the maintainer. |
| 2026-12-08 | `FH7.24` amended; `FH7.82`–`FH7.86` written: `Location` read and search, homes kept private. |
| 2026-12-08 | `FH7.24` amended; `FH7.78`–`FH7.81` written: `Organization` read and search. |
| 2026-12-08 | The maintainer decided `FH7.33`, `FH7.48` and `FH7.53`; a partly given dose is now `completed` and subpotent (`FH7.51` amended). |
| 2026-12-08 | `FH7.24` amended; `FH7.73`–`FH7.77` written: `Practitioner` read and search, with the patient directory view. |
| 2026-12-08 | `FH7.64` amended; `FH7.69`–`FH7.72` written: smoking status and pack-years as observations. |
| 2026-12-08 | `FH7.61` and `FH7.64` amended; `FH7.65`–`FH7.68` written: laboratory results as observations. |
| 2026-12-08 | `FH7.24` amended; `FH7.59`–`FH7.64` written: `Observation` read and search, vital signs only. |
| 2026-12-08 | `FH7.24` amended; `FH7.55`–`FH7.58` written: `MedicationRequest` read and search. |
| 2026-12-08 | `FH7.24` amended; `FH7.50`–`FH7.54` written: `Immunization` read and search. `FH7.53` awaits the maintainer. |
| 2026-12-08 | `FH7.24` amended; `FH7.44`–`FH7.49` written: `AllergyIntolerance` read and search. `FH7.48` awaits the maintainer. |
| 2026-12-08 | `FH7.24` amended; `FH7.36`–`FH7.43` written: `Condition` read and search, and category-limited scopes. |
| 2026-12-07 | `FH7.24` amended; `FH7.30`–`FH7.35` written: `Encounter` read and search. `FH7.33` awaits the maintainer. |
| 2026-12-07 | `FH7.11` and `FH7.23` amended; `FH7.26`–`FH7.29` written: a request in a patient's context reaches only that patient. |
| 2026-12-07 | `FH7.23`–`FH7.25` written: the SMART configuration and the `CapabilityStatement`, describing only what is built. |
| 2026-12-07 | `AP6.45` amended at the maintainer's request: a surname's suffix only as its last word, and no repeated addresses or previous names. |
| 2026-12-07 | `FH7.17`–`FH7.22` written: `GET /fhir/Patient`. |
| 2026-12-07 | `FH7.12`–`FH7.16` written: `GET /fhir/Patient/:uuid`. |
| 2026-12-07 | `FH7.4` amended; `FH7.6`–`FH7.11` written: the checks every FHIR request passes. |
| 2026-12-07 | `FH7.1`–`FH7.5` written: the 136 FHIR routes and what each asks of its caller. |
| 2026-12-07 | `AC4.103` and `AC4.183` amended: security keys on the OAuth 2 sign-in page. |
| 2026-12-07 | `W0.42`, `AC4.74`, `AC4.170`–`AC4.173`, and `AU5.23` amended; `AC4.186` written: patient selection moves to the front end, and the back end renders no page. |
| 2026-12-07 | `W0.42`, `AC4.107`–`AC4.109`, and `AU5.23` amended; `AC4.185` written: the consent page moves to the front end. |
| 2026-12-07 | `W0.42`, `AC4.98`, `AC4.100`, `AC4.103`, `AC4.106`, `AC4.107`, `AC4.173`, and `AU5.23` amended; `AC4.183`, `AC4.184`, `OS1.11` written: the OAuth 2 sign-in page moves to the front end, and a browser can finish the code flow. |
| 2026-12-07 | `AC4.65` and `AP6.123` amended: the email loop obeys its background service row. |
| 2026-12-07 | `AU5.13` and `AU5.20` amended; `AU5.21`–`AU5.23` written: the events of authorization server requests, without secrets. |
| 2026-12-07 | `AU5.16`–`AU5.20` written: the `api` event of each standard API request. |
| 2026-12-07 | `AP6.21` amended; `AP6.119`–`AP6.123` written: background services. Every route of `AP6.9` is served. |
| 2026-12-10 | `UI8.1`–`UI8.5` written: the screen inventory of `interface/`, every row planned. |
| 2026-12-10 | `UI8.6` written: the patient finder. |
| 2026-12-10 | `UI8.7` written: the demographics screen, read only. |
| 2026-12-10 | `UI8.8` written: the encounter list on the demographics screen. |
| 2026-12-10 | `UI8.9` written: the encounter screen, with vitals and SOAP notes, read only. |
| 2026-12-10 | `UI8.10` written: writing a SOAP note from the encounter screen, the first change made through the session API. |
| 2026-12-10 | `UI8.11` written: recording vitals from the encounter screen. |
| 2026-12-10 | `UI8.12` written: medical problems and medications on the demographics screen. |
| 2026-12-10 | `UI8.13` written: a patient's appointments on the demographics screen. |
| 2026-12-10 | `AP6.129` amended: the FHIR API takes the session for reads. `UI8.14` written: allergies from FHIR. |
| 2026-12-10 | `UI8.15` written: entering a new patient. |
| 2026-12-10 | `UI8.16` written: editing a patient's basic fields. |
| 2026-12-10 | `UI8.17` written: editing a SOAP note. |
| 2026-12-10 | `UI8.18` written: adding a medical problem, medication, surgery or dental issue. |
| 2026-12-10 | `UI8.19` written: changing or ending one. |
| 2026-12-10 | `UI8.20` written: deleting one, after confirming. |
| 2026-12-10 | `UI8.21` written: adding and deleting an allergy; `UI8.14` shows an allergy by its title. |
| 2026-12-11 | `UI8.6` amended: the finder also searches by mobile phone, email, city and postal code. |
| 2026-12-11 | `UI8.22` written: a patient's insurance policies, read. |
| 2026-12-11 | `UI8.23` written: a patient's prescriptions, read. |
| 2026-12-11 | `UI8.24` written: a patient's immunizations, read from FHIR. |
| 2026-12-11 | `UI8.25` written: a patient's employers, read. |
| 2026-12-11 | `UI8.26` written: a patient's transactions (referrals), read. |
| 2026-12-10 | `AP6.2`, `AP6.3` amended; `AP6.124`–`AP6.129` written: the signed-in session calls the standard API, with the form token on changes. `AP6.56` and `FH7.91` amended: the SOAP list takes only `soap` forms; past surgeries are `completed`. |
| 2026-12-12 | `AP6.9` amended; `AP6.130`, `AP6.131` written, decided by the maintainer: a day filter on the appointment lists, and the visit categories a new encounter may take. |
| 2026-12-12 | `UI8.27`, `UI8.28` written: the day's calendar, and opening an encounter. |
| 2026-12-12 | `UI8.29` written: deleting an appointment from the demographics screen. |
| 2026-12-12 | `UI8.30` written: the calendar's week view. |
| 2026-12-12 | `UI8.31` written: adding a referral. |
| 2026-12-12 | `UI8.32` written: laboratory results listed. |
| 2026-12-12 | `UI8.33` written: the About page. |
| 2026-12-12 | `UI8.34` written: an encounter's details and changing its reason; `UI8.31` amended: a referral's group is the user's own. |
| 2026-12-12 | `UI8.35` written: stopping a prescription; `UI8.23` amended. |
| 2026-12-12 | `UI8.36` written: changing a referral; `UI8.26`, `UI8.31` amended. |
| 2026-12-12 | `UI8.37` written: changing an encounter's date, category, class and reason; `UI8.34` amended. |
| 2026-12-12 | `UI8.38` written: the most recent vitals on the demographics screen. |
| 2026-12-12 | `UI8.39` written: adding the other transaction types; `UI8.31` amended. |
| 2026-12-12 | `UI8.40` written: changing a transaction of another type; `UI8.39` amended. |
| 2026-12-12 | `UI8.41` written: the calendar's month view; `UI8.30` amended. |
| 2026-12-12 | `UI8.42` written: the vitals over time; `UI8.38` amended. |
| 2026-12-12 | `UI8.43` written: a graph of one vital sign; `UI8.38`, `UI8.42` amended. |
| 2026-12-12 | `UI8.44` written: a day's providers side by side; `UI8.30` amended. |
| 2026-12-12 | `TR13.12` written: a user's own language setting does not change the session's. |
| 2026-12-12 | `UI8.45` written: the audit log tamper report in the main navigation, for administrators. |
| 2026-12-17 | `FH7.200`–`FH7.207` written: `Patient` create and update. |
| 2026-12-18 | `FH7.208`–`FH7.212` written: `Practitioner` create and update. |
| 2026-12-18 | `FH7.213`–`FH7.217` written: `Organization` create and update (facilities). |
| 2026-12-19 | `FH7.218`–`FH7.224` written: `Condition` create and update (medical problems). |
| 2026-12-19 | `FH7.225`–`FH7.228` written: `AllergyIntolerance` create. |
| 2026-12-19 | `FH7.229`–`FH7.234` written: `Immunization` create and update. |
| 2026-12-19 | `FH7.235`–`FH7.239` written: `Goal` create and update. |
| 2026-12-19 | `FH7.240`–`FH7.244` written: `CarePlan` create and update; `FH7.102` amended (an empty line description is kept, as OpenEMR). |
| 2026-12-19 | `FH7.245`–`FH7.249` written: `CareTeam` create and update. |
| 2026-12-19 | `FH7.250`–`FH7.253` written: `PractitionerRole` create and update. |
| 2026-12-19 | `FH7.254`–`FH7.257` written: `Person` create and update. |
| 2026-12-19 | `FH7.258`–`FH7.261` written: `Medication` create and update. |
| 2026-12-19 | `FH7.262`–`FH7.265` written: `Device` create and update; `FH7.116` amended (a year or month is sent as it is). |
| 2026-12-20 | `FH7.266`–`FH7.270` written: `RelatedPerson` create and update. |
| 2026-12-20 | `FH7.271`–`FH7.274` written: `Appointment` create. |
| 2026-12-20 | `FH7.275`–`FH7.279` written: `Coverage` create and update. |
| 2026-12-20 | `FH7.280`–`FH7.285` written: `ServiceRequest` create and update. |
| 2026-12-20 | `FH7.286` written: the FHIR writes OpenEMR declines with `405`. |
| 2026-12-20 | `FH7.287`–`FH7.290` written: `Encounter` create and update. |
| 2026-12-20 | `FH7.291`–`FH7.293` written: `Observation` write routing and refusals. |
| 2026-12-20 | `FH7.293`–`FH7.296` written: the vital-signs `Observation` write. |
| 2026-12-20 | `FH7.297`–`FH7.300` written: `MedicationRequest` create and update. |
| 2026-12-20 | `FH7.301`–`FH7.306` written: `Task` create and update, with versions. |
| 2026-12-21 | `FH7.307`–`FH7.310` written: `_revinclude=Provenance:target` on searches. |
| 2026-12-21 | `FH7.311` written: every search pages by `_offset`, where OpenEMR's mostly ignore it. |
| 2026-12-21 | `FH7.312` written: `_lastUpdated` on the patient search. |
| 2026-12-21 | `FH7.313` written: `_lastUpdated` on twenty-six more searches. |
| 2026-12-21 | `FH7.314` written: `_lastUpdated` on questionnaires and responses, as OpenEMR. |
| 2026-12-21 | `FH7.315` written: `_lastUpdated` on value sets. |
| 2026-12-21 | `FH7.316` written: `_lastUpdated` on groups. |
| 2026-12-21 | `FH7.317` written: `_lastUpdated` on observations. |
| 2026-12-21 | `FH7.318` written: `_sort` on the patient search, ignored elsewhere as OpenEMR. |
| 2026-12-21 | `FH7.319` written: the patient search by e-mail, phone, telecom and address. |
| 2026-12-21 | `FH7.320` written: the patient search by `active` and `generalPractitioner`. |
| 2026-12-21 | `FH7.321` written: `:missing` on the patient search. |
| 2026-12-22 | `FH7.322`–`FH7.324` written: telecom and address searches of practitioners, persons, organizations and locations; the capability statement names every parameter built. `FH7.325` written: `authored-on` and `authored`. `FH7.326` written: the goal's `target-date` and `description`. |
| 2026-12-22 | `FH7.327` written: the diagnostic report's `code`. |
| 2026-12-22 | `FH7.328` written: the note document's `type`. |
| 2026-12-22 | `FH7.329` written: the observation's `code` without a category, and a search naming nothing. |
| 2026-12-22 | `FH7.330` written: the specimen's `identifier`, `accession`, `type`, `collected` and `status`. |
| 2026-12-22 | `FH7.331` written: the coverage's `payor` and `type`; the capability statement no longer names the service request, coverage and dispense parameters not built. |
| 2026-12-23 | After the audit of 2026-12-22: `AP6.132`–`AP6.136` written: a write is one transaction, a failure's cause is logged, a uuid is given once, numbers are taken in turn, and a text too long is refused. `AP6.41`, `AP6.55`, `AP6.93`, `AP6.120` and `AU5.19` amended. |
| 2026-12-23 | `AC4.187`–`AC4.190` written: each authorization request has its own sign-in, a client's name, password hashing apart from requests, and the bound user checked again. `AC4.61`, `AC4.87`, `AC4.96`, `AC4.104`, `AC4.117`, `AC4.118`, `AC4.127` and `AC4.128` amended. |
| 2026-12-23 | `MG3.3` amended: a `float` is read with every digit it has. |
| 2026-12-23 | `SC2.24` written: lookup indexes. `FH7.24` amended: the capability statement names `create` and `update`. |
| 2026-12-23 | `FH7.97` and `FH7.101` amended: `_id` takes several ids. `parity-matrix.md` written (`W0.12`). |
| 2026-12-23 | `AC4.153` amended: a second `?` ends a scope's query, and an unclosed `[` in a name reads as `_`, as PHP does. |
| 2026-12-23 | `MG3.5`, `MG3.16`: source columns this schema does not have stop the import and the verifier, each named; a schema table missing from the source, or not readable, stops the import and fails the verifier unless allowed with `--allow-missing`. `MG3.17`: that option; the transport rules are checked on the options the driver connects with; reports name a connection by user, place and database only. `MG3.18` written: statements bounded by bytes as well as rows. |
| 2026-12-23 | `MG3.1` amended: a target whose seeded rows were added to, changed or taken from is refused. `MG3.4`, `MG3.6` amended: the next ids are part of the run's transaction, so the importer connects as the owner of the tables. |
| 2026-12-23 | `UI8.46` written: unsaved text is not replaced or left without asking. `UI8.47` written: what a change that did not land says, and only a `401` is signed out. `UI8.10`, `UI8.15`, `UI8.18` amended to match. `UI8.16` amended: the form follows the address, and there is none until the patient is read; `UI8.7`: a patient that could not be read is not "No such patient". `UI8.43` amended: a blood pressure with one part missing keeps the other on its own line. `UI8.36`, `UI8.37`, `UI8.40` amended: a change saved but not read again is not called unchanged. |
| 2026-12-23 | `AP6.137` written: an upload's file is removed when its transaction is not kept. |
| 2026-12-24 | `MG3.17` amended: the importer has TLS however it is built, and says when a source takes a password only under encryption. |
| 2026-12-24 | `AP6.138` written: the standard API's reads leave out what belongs to an encounter whose sensitivity the user may not see. |
| 2026-12-24 | `OS1.7` amended: TLS uses `aws-lc-rs` with the hybrid post-quantum key exchange first, and `ring` is not built. |
| 2026-12-24 | `AU5.8`, `AU5.14`, `AU5.15` amended: a tamper report that did not check every entry says so. `MG3.6` amended: a deleted `log` row's id is not given again. `AC4.112` amended: a user has one trusted row for a client. |
| 2026-12-24 | `AC4.147` corrected: `oauth2key` is kept and encrypts nothing, so a refresh token OpenEMR issued is refused after a migration. `AC4.79`, `AC4.80` amended: the discovery document names each way a client may authenticate, and no response mode or claim that is not served. |
| 2026-12-24 | `AC4.161` and `AC4.185` amended: the consent page says in words what a scope without a card allows, as OpenEMR's does. |
| 2026-12-24 | `SC2.7` amended: a `ZEROFILL` column is unsigned. `OS1.3` amended: `DATABASE_URL` stops the start in a production-like environment. |
| 2026-12-24 | `FH7.3`, `FH7.5`, `FH7.28` and `AP6.6` amended to say what a request for a patient is answered: the FHIR reads are built, no write takes such a token yet, and the standard API takes none. |
| 2026-12-24 | `UI8.1`–`UI8.5` amended: the inventory holds every screen of OpenEMR's five menu files; where the focus goes when a control goes away; a list is shown as soon as its own answer comes. Each has a test. |
| 2026-12-24 | `FH7.203` and `FH7.209` amended: which address a write keeps, when an end is only a year or a month, and that one with no end is kept over any that ended. |
| 2026-12-24 | `AC4.45` amended: signing out ends the session on every server over the database, not only where it was done. `AC4.191` written: a server answers one session's requests in turn. |
| 2026-12-25 | `CP14.1`–`CP14.26` written in `containerization-with-podman/index.md` with dependency inventory and independence report; `OS1.12` added (`openemr-server health` without `curl`); `OS1.3`, `AC4.12`, `AC4.42`, and `MG3.17` amended to accept `<NAME>_FILE` mounted secret files; `W-23` opened for remaining optional/CI Docker and Chromium dependencies. |
| 2026-12-26 | `OS1.13`–`OS1.15` written in `operations/index.md`: cross-platform release binary archives, the Homebrew tap formula (`brew install`), and Windows Package Manager manifests (`winget install`). |
| 2026-12-27 | Added `W0.46` for fixture isolation and explicit live-test prerequisites. Clarified bundled deployment startup in `CP14.14` and release verification in `CP14.25`. |
| 2026-12-27 | Clarified writer exclusion, source name collisions, null depth and verifier prerequisites in `MG3.1`, `MG3.5`, `MG3.14`, `MG3.16`. Corrected the `UI8.10` cross-reference. |
| 2026-12-27 | Refreshed the Fedora 45 image digest in `CP14.2` and the container inventory. |
| 2026-12-27 | Updated `OS1.15` to Winget manifest schema 1.28.0 for new submissions per the [community repository template](https://github.com/microsoft/winget-pkgs/blob/master/.github/PULL_REQUEST_TEMPLATE.md). |
| 2026-12-27 | Specified the list id tie-breaker for equal ValueSet sequences in `FH7.196` after [CI replay](https://github.com/openemr-rust/openemr-rust/actions/runs/52094748743) exposed locale-dependent pagination. |
| 2026-12-28 | Clarified IPv4 and IPv6 loopback handling for the health command in `OS1.12`. |
| 2026-12-28 | Corrected stale scope summaries in access, API, FHIR, schema and translation. Reconciled the descriptions of audit filters in `AU5.8` and `AU5.15` with `AU5.9` and `AU5.14`. |
| 2026-12-28 | Named the search columns compared under `SC2.23` in `AP6.44`, `AP6.87`, `AP6.99` and `AP6.102` (`W-04`). |
| 2026-12-29 | Named the FHIR Patient search and sort columns under `SC2.23` in `FH7.18`, `FH7.319` and `FH7.318`. Clarified the single joined address row in `FH7.319` and `FH7.321` from `PatientService::search`. |
| 2026-12-29 | Required distinct archive checksums and a valid calendar date before generating package manifests in `OS1.13` and `OS1.15`. |
| 2026-12-29 | Named the practitioner and user directory joins and the code and SNOMED comparisons under `SC2.23` in `AP6.34`, `AP6.36` and `AP6.65` (`W-04`). |
| 2026-12-29 | Distinguished exact filters from collated list and location lookups in `AP6.50`, `AP6.53`–`AP6.55`, `AP6.62`, `AP6.69`, `AP6.71`–`AP6.73`, `AP6.77`, `AP6.81`–`AP6.82`, `FH7.36`, `FH7.44` and `FH7.82` (`W-04`). |
| 2026-12-29 | Clarified non-root MariaDB initialization and the PHP oracle's startup dependency in `CP14.12`. |
| 2026-12-29 | Recorded mixed-case problem and allergy writes and their exact read back in `AP6.67`, `AP6.68`, `AP6.70` and `FH7.223`, including the rollback on a FHIR refusal. |
| 2026-12-29 | Limited selective PHP recording to the chosen cases in `W0.46` so image differences (`W-09`) cannot overwrite unrelated answers. |
| 2026-12-29 | Named the immunization, medication and dispense comparisons under `SC2.23` in `AP6.77`, `FH7.170` and `FH7.173`. |
| 2026-12-29 | Distinguished exact result and procedure filters from collated note, lab, surgery and observation lookups in `FH7.65`, `FH7.87`, `FH7.93`, `FH7.128`, `FH7.142` and `FH7.327` (`W-04`). |
| 2026-12-29 | Defined form matching and patient agreement for SOAP, vitals, care plans and assessment visits in `AP6.56`, `AP6.59`, `FH7.59`, `FH7.97`, `FH7.155` and `FH7.194`. Corrected the units reference in `FH7.60`. |
| 2026-12-29 | Defined directory lookups and write comparisons in `FH7.106`, `FH7.109`, `FH7.175`, `FH7.252` and `FH7.268`. Limited related participants to current relationships with the team's patient in `FH7.107`. |
| 2026-12-29 | Named the employer and social history SQL comparisons and exact PHP keys in `AP6.98`, `FH7.69` and `FH7.149`. |
| 2026-12-29 | Specified how Group mappings and ValueSet list ids compare, retaining the exact calendar token in `FH7.181` and `FH7.196` (`W-04`).
| 2026-12-29 | Defined bidirectional Observation UUID matching and decoded path fields in `FH7.59`. Required patient agreement and specified form directory comparisons for vital sign writes in `FH7.295`–`FH7.296`. |
| 2026-12-29 | Specified the screening history option comparisons in `FH7.151`, form and line ownership in `FH7.97` and `FH7.238`, and shared visit deletion checks for FHIR writes in `FH7.237`. |
| 2026-12-29 | Named the remaining `SC2.23` SQL comparisons and exact PHP/binary checks in `FH7.78`, `FH7.114`, `FH7.126`, `FH7.231`, `FH7.265`, `FH7.268`, `FH7.272`, `FH7.289`, `FH7.303`, `AP6.92`, `AP6.95`, `AP6.107`, `AP6.115`, `AP6.117`, `AP6.119`, `AP6.131`, `AC4.171` and `AC4.179` (`W-04`). |
| 2026-12-31 | `FH7.332`–`FH7.341` written: bulk data export. `FH7.3`, `FH7.24`, `FH7.139`, `FH7.183` and `FH7.199` amended to match. `AC4.192` written: the installer's service users, without whom no backend service had a token on a new installation; `AC4.12` amended. `SC2.25` written: a migration adds them to an installation made earlier. |
| 2026-12-31 | `FH7.342`–`FH7.343` written: updating a referral's own task, and the message to its referrer. `FH7.306` amended. |
| 2026-12-31 | `FH7.344`–`FH7.345` written: a client limited to an address book entry has its own tasks and referrals. `AP6.15`, `FH7.11` and `FH7.306` amended. |
| 2026-12-31 | `AP6.139`–`AP6.142` written: saving a referral makes, moves and announces its FHIR Task. `AP6.118` amended. |
| 2026-12-31 | `FH7.346`–`FH7.347` written: a token bound to a patient writes for no other. `FH7.224` and `FH7.306` amended. |
| 2026-12-31 | `AC4.191` amended: one session's requests are answered beside each other, no longer in turn. |
| 2026-12-31 | `FH7.347` amended: the bound patient is named where the resource's own patient is read, by a reference the writes resolve. |
| 2026-12-31 | `FH7.348` written: a reference search parameter takes a resource type as its modifier. |
| 2026-12-31 | `FH7.351` written: a token whose patient cannot be reached writes for no one. `FH7.349` and `FH7.350` were withdrawn the same day. |
| 2026-12-31 | `AC4.193` and `AP6.143` written: a NUL, which the database cannot hold, is refused and is no longer a server failure. |
| 2027-01-01 | `FH7.312` amended: a year 0 and a zone the database does not have are no longer a server failure. |
| 2027-01-01 | `FH7.349` and `FH7.350` written, as the maintainer decided: conditions are searched by code, clinical and verification status, onset and encounter, and orders and referrals by category, code, status, intent and date. `FH7.42` and `FH7.125` amended. |
| 2027-01-01 | `FH7.352` written: goals are searched by the status they are sent with. `FH7.100` amended. |
| 2027-01-01 | `AP6.144` written, as the maintainer decided: a number or date the database does not take is `422`. |
