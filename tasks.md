# Tasks — `openemr-rust`

Execution list for [`plan.md`](plan.md). **`[x]` means verified**, with the
evidence in the line. It never means intended. The specification governs what
must be true ([`spec/index.md`](spec/index.md)); this file only orders the
work.

Triage: **P0** blocks everything. **P1** is the first useful release
(importer, identity, standard API). **P2** is FHIR, the UI, and billing.
**P3** is the rest of parity. Size: S (hours), M (days), L (weeks), XL (a
track).

## P0 — foundation

- [x] **Measure the source system** (S). OpenEMR `master` at `72d558ee`,
      2026-12-05: 8.6.0, schema 589, ACL 15, 295 tables, 95 standard routes,
      127 FHIR routes, 36 FHIR controllers, 35 forms. Figures in
      `plan.md` §The source system.
- [x] **Write `plan.md`, `tasks.md`, `spec/index.md`** (S). 2026-12-05.
- [x] **Decide the license** (S). GPL-3.0-or-later, the same as OpenEMR,
      decided by the maintainer 2026-12-05 (`W0.36`). `LICENSE` is
      OpenEMR's file, copied unchanged.
- [ ] **Apply the license to every crate** (S). `license =
      "GPL-3.0-or-later"` in the workspace package table, inherited by every
      crate; `deny.toml` allows only GPL-3.0 compatible licenses (`W0.37`).
- [ ] **Decide the name and trademark position** (S, maintainer). Record it
      in `TRADEMARKS.md`.
- [x] **Decide the UI stack** (S). SvelteKit 3, Svelte 5, and
      `@lilydesignsystem`, decided by the maintainer 2026-12-05
      (`plan.md` decision 10, `W0.38`). Peer dependencies checked the same
      day: Lily's Svelte packages need `svelte ^5.0.0`; SvelteKit 3.5.0 needs
      `svelte ^5.57.1`, Vite 8, TypeScript 6 or 7.1.
- [ ] **Scaffold `openemr-web`** (M). SvelteKit 3, Svelte 5, Vite 8,
      TypeScript, `@sveltejs/adapter-static` 4, pnpm, `@lilydesignsystem/svelte-headless`
      and a Lily theme. `openemr-server` serves the build; CI runs
      `svelte-check`, the unit tests, and the build.
- [ ] **Decide multi-site layout** (S): database per site or schema per
      site. Specify as `OS1.x`.
- [ ] **Create the workspace** (M). Root `Cargo.toml` with the crates in
      `plan.md` §Architecture. Edition 2024, `rust-toolchain.toml` pinned as
      openehr-rust pins it, MSRV N−2. Workspace lints: `missing_docs`,
      `missing_errors_doc`, `missing_panics_doc` deny; `unsafe_code` forbid;
      clippy pedantic; `overflow-checks = true` in release. Create each crate
      new. Do not copy a sibling.
- [ ] **Verify sqlx 0.9 against PostgreSQL 19** (S). Connect, run a
      migration, prepare a `query!` offline cache, and read `uuid`,
      `jsonb`, `timestamptz`, `numeric`. Record the transcript as
      evidence, or a finding if anything fails.
- [ ] **Axa skeleton** (M). `openemr-server` with `axa` features
      `postgres-sqlx`, `tracing`, `openapi`, `problem`. `/_health/live`
      and `/_health/ready`; readiness fails when the database is down. Test
      both.
- [ ] **TLS to PostgreSQL** (S). Rustls with `aws-lc-rs`, verified name and
      chain, no plaintext fallback. Live tests: trusted name passes; wrong
      name, unknown CA, plaintext-only fail. Same as openehr-rust `db:D-15`.
- [ ] **CI** (M). fmt, clippy with `-D warnings`, test, `cargo deny`,
      `sqlx prepare --check`, a PostgreSQL 19 service container, the
      crypto-inventory check (no `ring`), and the docs-claims check.
- [ ] **Repository documents** (M). README with the independence statement
      and "not certified, not in production"; SECURITY.md; CONTRIBUTING.md;
      CODE_OF_CONDUCT.md; GOVERNANCE.md; AI_STATEMENT.md; CLAUDE.md and
      AGENTS.md, which are descriptive and point at the spec.
- [ ] **Audit register** (S). `spec/audit.md` with `W-xx` findings, empty
      but present, and the CI check that its counts are correct.

## P1 — importer, identity, standard API

### Specification first

- [ ] **`spec/schema/`** (L). One mapping per OpenEMR table: MySQL type to
      PostgreSQL type, keys, nullability, and the hazards in `plan.md`
      §Data migration. Start with `patient_data`, `users`,
      `users_secure`, `facility`, `form_encounter`, `forms`, `lists`,
      `list_options`, `layout_options`, `uuid_registry`,
      `uuid_mapping`, `globals`, `log`, `api_log`.
- [ ] **`spec/migration/`** (M). Importer and verifier requirements:
      zero dates, collations, serialized columns, encryption, sequences,
      documents. Fail closed.
- [ ] **`spec/access/`** (M). The ACL model, every OpenEMR ACO section
      listed, and the rule that migrated permissions are identical.
- [ ] **`spec/api/`** (M). The 95 standard routes, each with method, path,
      scope, request, response, and status codes.

### Build

- [ ] **PostgreSQL schema for the P1 tables** (L). sqlx migrations, applied
      twice cleanly in CI.
- [ ] **`openemr-migrate`** (L). Reads MySQL 8 at schema 589 and writes
      PostgreSQL 19. Refuses any other schema version by name.
- [ ] **Verifier** (M). Per table: row count, normalized row digest,
      foreign-key coverage. Zero discrepancies is the only pass.
- [ ] **Import fixtures** (M). `sql/database.sql` plus
      `example_patient_data.sql` from OpenEMR 8.6.0, then a de-identified
      real database.
- [ ] **Password verification** (S). PHP `password_hash` bcrypt and
      Argon2 verified as stored; rehash on login. Test vectors generated by
      PHP 8.4.
- [ ] **CryptoGen compatibility** (M). Decrypt OpenEMR-encrypted values and
      documents with the site's keys. Test vectors generated by PHP OpenEMR.
- [ ] **Login, sessions, MFA** (L). TOTP and WebAuthn, lockout,
      password-expiration globals.
- [ ] **ACL engine and gacl import** (L). Prove, for every migrated user and
      every ACO, the same permission as in PHP OpenEMR.
- [ ] **Audit log** (M). OpenEMR `log` and `api_log` semantics, plus the
      hash chain from openehr-rust. Reads are audited too.
- [ ] **OAuth 2 authorization server** (L). Client registration, auth code
      with PKCE, refresh tokens, client credentials with JWT assertion,
      introspection, pinned algorithms per client.
- [ ] **Golden-response harness** (M). Record requests and responses
      against PHP OpenEMR 8.6.0 in a container; replay against Rust; diff
      with documented normalizations only.
- [ ] **Standard API, 95 routes** (XL). Patient, encounter, vitals, SOAP,
      medical problem, allergy, medication, surgery, dental issue,
      appointment, immunization, prescription, procedure, drug, facility,
      practitioner, user, insurance, insurance company, list, document,
      message, transaction, product, version.

## P2 — FHIR, clinical UI, billing

- [ ] **`spec/fhir/`** (L). The 127 routes and 36 resources, US Core
      3.1.0 profiles, search parameters, and `uuid_registry` identifiers.
- [ ] **FHIR R4 resources** (XL). Evaluate `fhir-rust` first: license,
      validation, US Core support.
- [ ] **SMART App Launch v1 and v2** (L). EHR launch, standalone launch,
      scopes, `.well-known/smart-configuration`.
- [ ] **Bulk Data export** (L). `$export` for system, group, and patient,
      on the Axa job queue.
- [ ] **Inferno g(10) run** (M). Record the result as evidence, pass or fail.
- [ ] **`spec/ui/`** (M). Screen inventory mapped from `interface/`, each
      screen naming the API calls it uses and the Lily components it is
      built from; accessibility target WCAG 2.2 AA at minimum.
- [ ] **Clinical UI** (XL). Patient finder (Lily `svelte-data-grid`,
      `svelte-filter`), demographics (`svelte-headless-identifiers`),
      encounter, issues, vitals, SOAP, LBF renderer driven by
      `layout_options`, documents, calendar (`svelte-calendar`), messages,
      patient flow board (`svelte-kanban-board`). Playwright and axe tests
      for each screen.
- [ ] **Translations in the UI** (M). OpenEMR's `lang_*` tables served by
      the API, plus Lily's `svelte-locale-translations` for component
      labels.
- [ ] **Billing** (XL). Fee sheet, code types, fee schedules, claims, X12
      837P and 837I, 835 posting, 270 and 271, statements, CMS-1500 and UB-04.
      X12 output must match PHP OpenEMR byte for byte on the fixtures.

## P3 — parity

- [ ] **C-CDA import and export** (XL). ONC C-CDA validator.
- [ ] **QRDA I and III, CQM, CDR, AMC** (XL). Cypress.
- [ ] **HL7 v2 lab orders and results** (L). Evaluate `hl7-rust` and
      `er7-rust`, including GPL-3.0 compatibility.
- [ ] **Direct messaging** (M).
- [ ] **eRx** (L). Weno module.
- [ ] **Patient portal** (XL).
- [ ] **Modules** (XL). Telehealth, fax/SMS, prior authorization, EHI
      export, dashboard context, DORN.
- [ ] **Reports** (L). The reports in `interface/reports/`, each with a
      golden output.
- [ ] **Translations** (M). `lang_*` tables and the `xl()` lookup
      semantics.
- [ ] **Cut-over** (L). Backup and restore, upgrade path, rollback, and
      performance against PHP OpenEMR on the same hardware, published with
      the method.
- [ ] **Fuzzing** (M). Every parser of outside input: X12, HL7 v2, C-CDA,
      FHIR JSON, CSV imports, uploads.
