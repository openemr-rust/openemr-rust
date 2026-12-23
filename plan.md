# Plan — `openemr-rust` monorepo

Goal: rewrite [OpenEMR](https://github.com/openemr/openemr) in Rust, on
**Axum**, **Axa**, and **sqlx**, over **PostgreSQL 19**. The rewrite keeps
OpenEMR's clinical, billing, and interoperability behavior and its data. It
does not keep the PHP code, MySQL, phpGACL, or the jQuery/Angular 1 UI.

This project is not affiliated with, endorsed by, or certified by the OpenEMR
Foundation or the OpenEMR project.

Method: **specification-driven development, with audited claims.** This is the
method of the sibling repository `~/git/openehr-rust/openehr-rust` (see
[§Comparison](#comparison-with-openehr-rust)). Behavior is written in `spec/`
before it is implemented. Every normative statement has a permanent
identifier. Known gaps go in an audit register. A `[x]` in
[`tasks.md`](tasks.md) means *verified*, not *intended*. The root of the
specification tree is [`spec/index.md`](spec/index.md).

## The source system, measured

Measured on 2026-12-05 from a shallow clone of `openemr/openemr` `master` at
`72d558ee`. These figures are the scope baseline. Re-measure before relying on
them (`W0.3`).

| What | Count | Where |
| --- | --- | --- |
| Release | 8.6.0, database schema version 589, ACL version 15 | `version.php` |
| Language and runtime | PHP 8.4, Laminas, Symfony components, Twig and Smarty, Doctrine DBAL over MySQL | `composer.json`, `AGENTS.md` |
| Tables | 297 `CREATE TABLE` statements, all InnoDB (295 at first; corrected 2026-12-05, audit `W-05`) | `sql/database.sql` (15,887 lines) |
| Schema upgrades | 41 `*_upgrade.sql` files, from 2.6.0 through 8.6.0 | `sql/` |
| Standard REST routes | 100 (95 at first; corrected 2026-12-06, audit `W-07`) | `apis/routes/_rest_routes_standard.inc.php` |
| FHIR R4 routes | 136 (127 at first; corrected 2026-12-07, audit `W-11`) (US Core 3.1.0 profile set, plus SMART on FHIR) | `apis/routes/_rest_routes_fhir_r4_us_core_3_1_0.inc.php` |
| FHIR resource controllers | 36 | `src/RestControllers/FHIR/` |
| Patient-portal routes | 5 | `apis/routes/_rest_routes_portal.inc.php` |
| Encounter forms | 35 directories, including the data-driven LBF | `interface/forms/` |
| Service classes | 135 entries | `src/Services/` |
| Modules | 7 custom modules, about 20 Laminas modules | `interface/modules/` |
| License | GPL-3.0-or-later (`composer.json`); GNU GPL v3 text in `LICENSE` | `LICENSE`, `composer.json` |

OpenEMR's own target architecture, which this plan reads but does not adopt
wholesale, is in `docs/architecture/` of that repository: `layers.md`,
`subsystems.md`, `api.md`, `compliance.md`, `migration.md`.

## Decisions

Each is a recommendation. The ones marked **open** need the maintainer before
code depends on them.

1. **License: GPL-3.0-or-later, matching OpenEMR. Decided 2026-12-05.**
   OpenEMR's `composer.json` declares `GPL-3.0-or-later`, its `LICENSE` is
   the GNU GPL v3 text, and its file headers say "GNU General Public License
   3". This repository uses the same license (`W0.36`), with `LICENSE`
   copied from OpenEMR and `license = "GPL-3.0-or-later"` on every crate.
   That also fits the work: a rewrite that reproduces OpenEMR's code, schema,
   and behavior is a derivative work. The openehr-rust family's seven-way
   expression does not apply here. Every dependency must be GPL-3.0
   compatible, which `deny.toml` enforces.
2. **Name and trademark. Open.** "OpenEMR" is the project's name. Before any
   publication, record permission or a naming decision in `TRADEMARKS.md`,
   as openehr-rust did for openEHR.
3. **One Cargo workspace.** openehr-rust gives each crate its own workspace,
   because it publishes eight independent libraries. This is an application.
   One workspace, one lock file, and one `cargo test` fit an application
   better. Crates stay split so the domain core has no I/O.
4. **Axa as the service shell.** Axa 0.24 (`axa = { version = "0.24",
   features = ["postgres-sqlx", ...] }`) supplies `AppContext`, the
   middleware stack, health and readiness probes, RFC 9457 problem details,
   configuration, migrations through sqlx, the job queue, graceful shutdown,
   and optional OpenAPI, sessions, tracing, Prometheus, and templates.
   Axa 0.24.2 depends on **sqlx 0.9**. Pin sqlx to the version Axa uses so
   the build has one sqlx.
5. **sqlx, with checked queries.** Write SQL by hand. Use
   `query!`/`query_as!` with an offline `.sqlx/` cache committed, so
   CI checks every query against the schema without a live database. Do not
   add an ORM; OpenEMR's tables are the contract.
6. **PostgreSQL 19 only.** Declare 19 as the floor (`OS1.x`) and test
   against it in CI. Use its features freely: `uuid` columns, `jsonb`,
   `timestamptz`, identity columns, row-level security, generated columns,
   `MERGE`. **Verify before depending on it** that sqlx 0.9 connects to and
   introspects PostgreSQL 19; openehr-rust has evidence for 18, not 19.
7. **Transport security as openehr-rust has it.** Rustls with the
   `aws-lc-rs` provider, the hybrid post-quantum key exchange preferred, no
   plaintext fallback to a remote database, and no `ring` (openehr-rust
   `W0.42`, `db:D-15`).
8. **Authentication: OAuth 2 and SMART on FHIR are required.** OpenEMR is an
   OAuth 2 / OpenID Connect authorization server, and SMART App Launch v1 and
   v2 need signed JWTs (`RS384`, `ES384`) for client assertions and ID
   tokens. openehr-axa refuses JWT and uses PASETO `v4.public` only.
   That refusal cannot hold here. Instead, pin the allowed algorithms per
   client and never read the algorithm from the token alone. PASETO stays
   available for internal service-to-service tokens.
9. **Authorization: replace phpGACL.** OpenEMR stores access control in 24
   `gacl_*` tables (28 at first; corrected 2026-12-05, audit `W-05`). Rebuild it as a role- and section-based model that
   reproduces OpenEMR's ACO sections (`admin`, `patients`, `encounters`,
   `acct`, `sensitivities`, …) exactly. Migrate each existing grant, and
   test that every migrated user has the same permission on every ACO as
   before.
10. **UI: SvelteKit 3, Svelte 5, Lily Design System. Decided 2026-12-05.**
    The maintainer chose SvelteKit 3 with Svelte 5 and `@lilydesignsystem`.
    SvelteKit 3.5.0 (npm `latest`, checked 2026-12-05) requires
    `svelte ^5.57.1`, `vite ^8.0.12`, `@sveltejs/vite-plugin-svelte ^7`,
    and TypeScript `^6.0.0 || ^7.1.0`. Every Lily Svelte
    package declares `peerDependencies: { "svelte": "^5.0.0" }` (checked
    2026-12-05 in `@lilydesignsystem/svelte-headless` 0.13.1, `svelte-data-grid`
    0.11.2, `svelte-calendar` 0.7.2, `svelte-date-time-picker` 0.2.2, and
    the others), which SvelteKit 3's Svelte floor satisfies.
    The parts:
    - `@lilydesignsystem/svelte-headless`: 473 headless, accessible,
      unstyled components, targeting WCAG 2.2 AAA.
    - Helpers that match OpenEMR screens: `svelte-data-grid` (patient lists,
      worklists, reports), `svelte-calendar` (appointments),
      `svelte-date-time-picker`, `svelte-filter` (report and finder
      criteria), `svelte-kanban-board` (patient flow board),
      `svelte-markdown-editor` (notes), `svelte-headless-identifiers`
      (national patient identifiers), `svelte-locale-translations`, and
      the picker bar (theme, locale, time zone, text size).
    - A Lily theme for styling, since the components are unstyled.
    - SvelteKit 3 with `@sveltejs/adapter-static` 4 (whose peer dependency is
      `@sveltejs/kit ^3`), built to static files that
      `openemr-server` serves. Rust stays the only server: no Node.js
      process in production, and every screen reads and writes through the
      REST and FHIR APIs, so the UI cannot bypass a rule the API enforces.
    This replaces Twig, Smarty, jQuery, Angular 1, and Bootstrap. Lily ships
    `lily-design-system-migrate-from-bootstrap`, which may help map
    OpenEMR's Bootstrap 4.6 screens. Lily's Svelte packages offer
    `GPL-3.0-only` among their license choices (every Lily package checked
    2026-12-05 lists it); this project takes Lily under `GPL-3.0-only`,
    decided by the maintainer 2026-12-05. That is compatible with this
    project's `GPL-3.0-or-later`: the distributed web build, which combines
    the two, is then under GPL-3.0.
11. **Data migration is a product, not a script.** Most users will
    arrive with a MySQL database at schema 589. `openemr-migrate` reads it
    and writes PostgreSQL 19, and a verifier proves the result is complete.
    See [§Data migration](#data-migration).

## Architecture

```text
openemr-rust/
├── Cargo.toml                 workspace
├── spec/                      normative specification (spec/index.md)
├── openemr-core/              domain types and rules; no I/O, no async
├── openemr-db/                sqlx repositories, migrations, .sqlx cache
├── openemr-schema/            database.sql → PostgreSQL DDL generator (SC2)
├── openemr-auth/              users, MFA, password hashing, ACL, OAuth 2/OIDC, SMART
├── openemr-audit/             audit log, tamper evidence, ATNA export
├── openemr-api/               standard REST API (/apis/{site}/api/…)
├── openemr-fhir/              FHIR R4 / US Core, Bulk Data, CapabilityStatement
├── openemr-web/               SvelteKit 3 + Svelte 5 + Lily Design System; pnpm, not Cargo
├── openemr-portal/            patient portal
├── openemr-billing/           fee sheet, claims, X12 837/835/270/271, ERA posting
├── openemr-interop/           C-CDA, QRDA, HL7 v2 lab results, Direct messaging
├── openemr-cqm/               clinical decision rules, CQM, AMC
├── openemr-docs/              document storage (filesystem, S3), templates
├── openemr-migrate/           MySQL 8 → PostgreSQL 19 importer and verifier
├── openemr-server/            the binary: Axa app, routes, tasks, configuration
└── openemr-fuzz/              fuzz targets for every parser of outside input
```

Rules (normative in `spec/index.md`):

- Dependencies point inward. `openemr-core` depends on no other workspace
  crate and does no I/O. That keeps clinical rules testable without a
  database.
- A clinical rule lives in `openemr-core` or a domain crate, never in an
  HTTP handler. A rule applied at the HTTP edge does not apply to the
  importer, the portal, or a background job (openehr-rust `db:S1.19`).
- Every handler is an Axum handler on an Axa `AppRoutes` table. Every error
  is an RFC 9457 problem document.
- Multi-site is a deployment concern. OpenEMR's `sites/<site>/` becomes one
  PostgreSQL database per site, or one schema per site; decide in `OS1`.

## Data migration

The PostgreSQL schema keeps OpenEMR's table and column names wherever the
meaning is unchanged. A shared vocabulary reduces mistakes in a 297-table
mapping. Each table's mapping is written in `spec/schema/` before its
migration exists.

Hazards to specify, each with a test:

- MySQL zero dates (`0000-00-00`, `0000-00-00 00:00:00`) become `NULL`
  plus a recorded count. Never coerce them to an epoch.
- `TINYINT(1)` booleans, `ENUM`, `SET`, unsigned integers, and
  `ON UPDATE CURRENT_TIMESTAMP` have no direct PostgreSQL equivalents.
- Case- and accent-insensitive MySQL collations make searches match that a
  byte comparison would not. Name searches need `citext` or ICU
  nondeterministic collations, or OpenEMR users will find fewer patients.
- PHP-serialized and JSON-in-`TEXT` columns, such as some globals, layout
  options, and form payloads, are parsed into `jsonb` only where a test pins
  the format.
- Encrypted columns and documents use OpenEMR's `CryptoGen` keys from the
  `keys` table and `sites/<site>/documents/logs_and_misc/methods`.
  Decrypting them needs a compatible implementation and the site's key
  files.
- Password hashes in `users_secure` and the portal tables are PHP
  `password_hash` output (bcrypt or Argon2). Verify them as they are and
  rehash on the next login. Never force a reset.
- `uuid_registry` and `uuid_mapping` hold the identifiers FHIR clients
  already have. They MUST survive unchanged.
- Sequence tables (`sequences`, `gacl_*_seq`, `categories_seq`,
  `edi_sequences`) become identity columns or sequences set past the
  maximum migrated value.
- Documents on disk or in CouchDB move with their checksums verified.

The verifier compares the two databases table by table: row counts, a
per-row content digest after normalization, and foreign-key coverage. It
fails closed. A migration that loses one row is a failed migration.

## Phases

Each phase ends with evidence, not a date. Exit criteria are specified, not
summarized here; the tasks are in `tasks.md`.

| Phase | Scope | Exit evidence |
| --- | --- | --- |
| **0. Foundation** | Repository, license decision, spec tree, workspace, CI, PostgreSQL 19 in CI, Axa skeleton serving `/_health/*` | CI green on a pushed head; a readiness probe that fails when the database is down |
| **1. Schema and import** | PostgreSQL schema for the core clinical tables, `openemr-migrate` and its verifier | The `example_patient_data.sql` fixture and a de-identified real database import and verify with zero discrepancies |
| **2. Identity and access** | Login, MFA (TOTP, U2F/WebAuthn), password verification, the ACL model, sessions, audit log | Every migrated user has the same permissions on every ACO as in PHP OpenEMR |
| **3. Standard API** | The 100 standard routes, response for response | A golden-response suite recorded against PHP OpenEMR 8.6.0 passes against Rust |
| **4. FHIR and SMART** | The 136 FHIR routes, US Core 3.1.0 profiles (plan for US Core 6.1/7.0 under USCDI v3), SMART App Launch, Bulk Data export | Inferno (ONC g(10)) test kit passes; FHIR validator clean on every resource returned |
| **5. Clinical UI (SvelteKit 3 + Svelte 5 + Lily)** | Patient demographics, encounters, issues (problems, allergies, medications), vitals, SOAP, LBF, documents, calendar, messages | Clinician walkthroughs scripted with Playwright |
| **6. Billing** | Fee sheet, code systems, claims, X12 837P/837I, 835 ERA posting, 270/271 eligibility, statements, UB-04 and CMS-1500 PDFs | X12 output byte-identical to PHP OpenEMR for the fixture set |
| **7. Interoperability and quality** | C-CDA import and export, QRDA I and III, CQM, CDR, AMC, HL7 v2 lab orders and results, Direct | ONC tools (C-CDA validator, Cypress) pass |
| **8. Portal and modules** | Patient portal, telehealth, fax/SMS, eRx (Weno), EHI export | Module parity table complete |
| **9. Cut-over** | Side-by-side operation, performance, backup and restore, upgrade path | A site runs on Rust in production with a rollback plan proven |

Phases 3 and 4 can run in parallel once phase 2 is done. The UI builds on the
API, not beside it.

## Comparison with openehr-rust

`~/git/openehr-rust/openehr-rust` is the closest model: the same maintainer,
Rust, Axa, PostgreSQL, a clinical domain, and a spec-first method. It is a
**library family** for the openEHR Reference Model. This is an **application
rewrite** of a running EHR. Adopt its method. Do not copy its architecture
where the problem differs.

| Topic | openehr-rust | openemr-rust | Why |
| --- | --- | --- | --- |
| Product | Libraries plus an unpublished HTTP service (`openehr-axa`) | One deployable application | OpenEMR is a product with users |
| Workspaces | 18 crates, each its own workspace, no root | One workspace | No independent publishing |
| Specification | `spec/index.md` (`W0`), domain trees, `lib:`/`db:` qualification | Same shape, `W0` plus registered domain prefixes | Proven; prevents the identifier collision it records |
| Audit registers | `W-xx`, `A-xx`, `D-xx`, CI `claims` job | `W-xx` plus per-domain registers | Same rule: a gap not written down reads as a pass |
| Conformance | One ladder (Dialect, Schema, Store, Verified) | Parity ladder: Specified, Implemented, Parity-tested, Certified-tested | The question here is "does it match OpenEMR?" |
| Storage model | openEHR documents, deliberately not shredded | Relational, OpenEMR's tables | OpenEMR's data is already relational |
| Database access | Blocking `postgres` crate behind a sync `Store` trait | Async sqlx 0.9 through Axa's `postgres-sqlx` | User decision; matches Axa's pool and probes |
| Engines | Six dialects; SQLite and PostgreSQL 18 verified | PostgreSQL 19 only | One engine; no dialect layer |
| HTTP | Axum, Axa 0.24, `tower_governor` rate limit | Axum, Axa 0.24 with features | Same |
| UI | None (API only) | SvelteKit 3 static build, Svelte 5, Lily Design System | OpenEMR is used by clinicians in a browser |
| Tokens | PASETO `v4.public` only; JWT refused | OAuth 2, OIDC, SMART JWT with pinned algorithms; PASETO internal | SMART on FHIR requires JWT |
| Deleted vs absent | `410` vs `404` (`db:S1.20`) | Keep; OpenEMR soft-deletes (`activity`, `deleted`) | Same clinical reason |
| Audit | Append-only, hash-chained, HMAC-capable | Same, plus OpenEMR's `log`, `api_log`, ATNA, and its tamper report | ONC §170.315(d)(2) |
| Lints | `missing_docs` deny, `unsafe_code` forbid, clippy pedantic, zero warnings, `overflow-checks` in release | Same | Proven |
| Toolchain | Edition 2024, pinned `1.100.1`, MSRV N−2 (`RV`) | Same | Family convention |
| Supply chain | `deny.toml`, crypto inventory, no `ring`, Dependabot, signed commits | Same | Same threat model |
| Testing | Unit, live-database `#[ignore]`, fuzz, mutants, coverage goal 100% | Same (mutants and coverage weekly), plus golden responses from PHP OpenEMR and certification tool runs | Parity needs an oracle |
| License | Seven-way choice | GPL-3.0-or-later, the same as OpenEMR | Derivative work; decision 1 |

Things to carry over as written, not reinvent:

- The five rules in openehr-rust `CLAUDE.md`: never claim more than is
  verified; a gap not written down reads as a pass; a guard is only as wide as
  its input list; never create a crate by copying a sibling; specification
  first.
- `openehr-axa/src/settings.rs`: one reader for optional security settings,
  which distinguishes absent, empty, invalid, and configured.
- `openehr-axa` status-code discipline: `If-Match` required on updates, weak
  `ETag`, `401` bodies identical whether or not the record exists, paging
  with a stated `total`.
- The family repositories `fhir-rust`, `hl7-rust`, `er7-rust`, and
  `snomed-rust` may supply FHIR, HL7 v2, and SNOMED CT types. Evaluate each
  for license compatibility with GPL-3.0 and for conformance evidence before
  depending on it.

## Risks

| Risk | Consequence | Mitigation |
| --- | --- | --- |
| Scope | OpenEMR is about twenty years of features; a full rewrite is years of work | Phase by parity evidence; ship the API and importer first so the work is useful early |
| ONC certification | OpenEMR is certified; this code is not, and certification does not transfer | State it in README; plan certification as phase 9 work, not an assumption |
| Silent data loss in migration | Clinical history missing with no error | Fail-closed verifier; zero discrepancies is the only pass |
| Behavior drift | Clinicians see different results (for example, a patient search finds fewer people) | Golden responses recorded from PHP OpenEMR; collation tests |
| Licensing | A dependency incompatible with GPL-3.0 | `cargo deny` license allow-list in CI (`W0.37`) |
| PostgreSQL 19 maturity in drivers | sqlx or tooling gaps | Verify in phase 0; record the result as evidence |
| Upstream keeps moving | Target changes during the rewrite | Pin parity to OpenEMR 8.6.0, schema 589; track later releases as named deltas |

## Non-goals

- MySQL or MariaDB as a runtime database. They are import sources only.
- Running PHP modules inside the Rust application.
- Pixel-identical UI.
- Claims of HIPAA compliance or ONC certification without the evidence those
  claims require.
