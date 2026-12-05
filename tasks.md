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
- [x] **Scaffold `openemr-web`** (M). 2026-12-05: SvelteKit 3.5.0, Svelte
      5.60.2, Vite 8.4.1, TypeScript 6.0.3 (7.0.2 failed svelte-check 4.7.9's
      peer range), adapter-static 4.0.1, `@lilydesignsystem/svelte-headless`
      0.13.1 (`SkipLink`, `Header`) and `@lilydesignsystem/themes` 0.11.0.
      `pnpm run check` (0 errors, 0 warnings), `pnpm run test` (3 passed),
      and `pnpm run build` pass. SvelteKit 3 differs from 2: configuration
      lives in `vite.config.ts`, `tsconfig.json` extends `$app/tsconfig`,
      and `$lib` is replaced by `#lib` in `package.json` `imports`.
- [x] **Serve `openemr-web` from `openemr-server`** (S). 2026-12-05,
      `OS1.8`: `OPENEMR_WEB_DIR`; `tests/web.rs` (4 passed) and unit
      tests. End to end against PostgreSQL 19: `/` and an app path are
      HTML, `/apis/…` is an RFC 9457 `404`; headless Chromium rendered the
      page with no console errors and read "The service is ready." from
      `/_health/ready`.
- [ ] **Browser tests in CI** (M). Playwright and axe-core against
      `openemr-server` serving the build (`W0.40`).
- [ ] **Decide multi-site layout** (S): database per site or schema per
      site. Specify as `OS1.9` onward.
- [x] **Create the workspace** (M). 2026-12-05: `openemr-core`,
      `openemr-db`, `openemr-server`; edition 2024, toolchain 1.100.1,
      MSRV 1.98, workspace lints as specified, `overflow-checks` in release.
      `cargo clippy --workspace --all-targets` with `RUSTFLAGS="-D warnings"`
      is clean. The other crates in `plan.md` §Architecture are created when
      their first requirement is written, not before.
- [x] **Verify sqlx 0.9 against PostgreSQL 19** (S). 2026-12-05, sqlx
      0.9.1 against `postgres:19` (PostgreSQL 19.0, Debian 19.0-2.pgdg13+1,
      `server_version_num` 190000) in podman: `openemr-db/tests/live.rs`
      passes (version check, migrations twice, `uuid`/`jsonb`/
      `timestamptz`/`numeric` round trip); `query_scalar!` compiles against
      the live server; `cargo sqlx prepare --workspace --check` passes with
      the committed `.sqlx/` cache.
- [x] **Axa skeleton** (M). 2026-12-05: `openemr-server` on Axa 0.24.2
      with `postgres-sqlx` (`OS1.2`). `tests/health.rs`: live `200` and
      ready `503` with the database unreachable; ready `200` against
      PostgreSQL 19. The built binary, started with `DB_URL`, answered
      `200` on all three probes and an RFC 9457 `404` on an unknown route;
      in production with `sslmode=require` it refused to start (`OS1.4`).
      `openapi` and `tracing` features are added with the first API route.
- [ ] **TLS to PostgreSQL** (S). Partly done 2026-12-05: production
      requires one `sslmode=verify-full` (`OS1.4`, unit-tested). Not done:
      the provider is Axa's `ring`, not `aws-lc-rs` (audit `W-01`), and
      there is no live test yet against a TLS server (trusted name passes;
      wrong name, unknown CA, and plaintext-only fail).
- [ ] **CI** (M). `.github/workflows/ci.yml` written 2026-12-05: fmt,
      clippy with `-D warnings`, tests including the live ones on a
      `postgres:19` service, `sqlx prepare --check`, `cargo deny`, and the
      `openemr-web` check, test, and build. **Never
      run**: there is no remote (audit `W-03`). Still to add: a script that
      checks `spec/crypto-inventory.md` against `Cargo.lock`, and the
      docs-claims check.
- [ ] **Repository documents** (M). README with the independence statement
      and "not certified, not in production"; SECURITY.md; CONTRIBUTING.md;
      CODE_OF_CONDUCT.md; GOVERNANCE.md; AI_STATEMENT.md; CLAUDE.md and
      AGENTS.md, which are descriptive and point at the spec.
- [x] **Audit register** (S). `spec/audit.md`, 2026-12-05: `W-01` (`ring`
      through Axa, open), `W-02` (Axa accepts `sslmode=require`, closed by
      `OS1.4`), `W-03` (CI never run, open). The CI check of its counts is
      still to do.
- [x] **Cryptography inventory** (S). `spec/crypto-inventory.md`, derived
      from `Cargo.lock` and `cargo tree -i ring` on 2026-12-05.
- [x] **License allow-list** (S). `deny.toml`; `cargo deny check` passes
      (advisories, bans, licenses, sources) on 2026-12-05 (`W0.37`).
- [ ] **Raise `W-01` with Axa** (S, maintainer). An `aws-lc-rs` provider
      option in Axa and `axa-postgres-sqlx` would let this project drop
      `ring`.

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
