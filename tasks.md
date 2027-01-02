# Tasks — `openemr-rust`

Execution list for [`plan.md`](plan.md). **`[x]` means verified**, with the
evidence in the line. It never means intended. The specification governs what
must be true ([`spec/index.md`](spec/index.md)); this file only orders the
work.

Triage: **P0** blocks everything. **P1** is the first useful release
(importer, identity, standard API). **P2** is FHIR, the UI, and billing.
**P3** is the rest of parity. Size: S (hours), M (days), L (weeks), XL (a
track).

## Release handoff — 2026-12-29 (0.5.3)

- [x] Closed `W-04` (`W-36`) in `c52de13` against OpenEMR `72d558ee` across
  the remaining clinical, document, appointment, encounter, task, referral,
  organization, insurance, patient search, background, and OAuth client
  lookups, with five synthetic PostgreSQL regressions that failed before
  the fixes and passed after them; refreshed `openemr-db/.sqlx/` with
  `-- --all-targets`.
- [x] Verified Rust MSRV N-2 (`rust-version = "1.99"` against Rust `1.101.0`):
  `rustup run 1.99 cargo check --workspace --locked` passed and `msrv` CI
  passed.
- [x] Checked semver compatibility against `0.5.2` (`cargo semver-checks --baseline-version 0.5.2`:
  no breaking changes across all seven crates), tagged `v0.5.3` (`66601aa`),
  and published the [five native archives](https://github.com/openemr-rust/openemr-rust/releases/tag/v0.5.3)
  via [release run 52605744906](https://github.com/openemr-rust/openemr-rust/actions/runs/52605744906).
  Verified all five downloaded archives locally against `SHA256SUMS.txt`.
- [x] Updated and validated the `0.5.3` Homebrew formula and Winget manifests
  (`2e5e3c0`): `scripts/test-package-manifests.py`, `cargo test -p openemr-schema --test packaging`,
  and `ruby -c packaging/homebrew/Formula/openemr-rust.rb` all passed.
- [x] Branch CI ([run 52620050633](https://github.com/openemr-rust/openemr-rust/actions/runs/52620050633),
  all 10 jobs) and container CI ([run 52620050588](https://github.com/openemr-rust/openemr-rust/actions/runs/52620050588))
  passed on `release-0.5.3` (`2e5e3c0`). Merged `release-0.5.3` into `main`
  (`cc5d811`) and pushed `main` to GitHub, GitLab, and Codefloe.
- [x] Published all seven workspace crates at [0.5.3](https://crates.io/crates/openemr/0.5.3)
  (`openemr`, `openemr-auth`, `openemr-core`, `openemr-schema`, `openemr-db`,
  `openemr-migrate`, `openemr-server`) from `main`.
- [x] Published the `0.5.3` Homebrew formula to `openemr-rust/homebrew-tap`
  (`b2d0249`) via `scripts/publish-homebrew.sh`.
- [ ] Submit the verified `0.5.3` Winget manifests
  (`packaging/winget/manifests/o/openemr-rust/openemr-rust/0.5.3/`) to
  `microsoft/winget-pkgs` and confirm availability in the catalog after review.
- [ ] Verify the live `openemr-rust.github.io` deployment after `scripts/publish-site.sh`
  and delete temporary release branches (`release-0.5.2`, `release-052-intel`,
  `release-0.5.3`) once `main` CI is green.
- [ ] Retry the two blocked patch updates when upstream permits them.
  Axum 0.8.9 requires exactly `matchit` 0.8.4 and `crypto-common` 0.1.7
  requires exactly `generic-array` 0.14.7. Cargo rejected 0.8.6 and 0.14.9
  respectively.
- [ ] Recheck Dependabot alerts if the owner enables them. GitHub returned
  403 because alerts are disabled.
- [ ] Record the long-term naming decision in `TRADEMARKS.md`.
  This release kept the existing package names.

GitHub Pages is the configured deployment target. The research application
has no configured production deployment (`W0.13`).

## 2026-12-29 review

- [x] Matched screening status and intent against their own lists.
  Kept care plan lines with the correct encounter and patient, including
  on replacement. Shared the active encounter lookup across five FHIR
  writers. Two PostgreSQL tests and four write tests reproduced the
  previous behavior (`W-35`).

- [x] Made Observation UUID lookups agree on the resource, source table,
  category, code and calculation. Reuse one ID per code in a batch.
  Both new PostgreSQL regressions failed before the fix. All 21 live
  clinical lookup tests passed afterwards. See `W-34` for vitals writes.

- [x] Reused imported Group UUIDs and matched ValueSet list ids across
  catalog entries, options and change dates (`W-33`). Both synthetic
  regressions failed before correction. All 19 clinical lookup tests
  passed afterwards.

- [x] Limited care team contacts to people with a current relationship
  to the team's patient. Fixed mixed-case and accented directory,
  employer and smoking status lookups (`W-32`). Four new PostgreSQL
  regressions failed before the changes. All 17 clinical lookup tests
  passed afterwards.

- [x] Fixed mismatched form links and missing care plan lines (`W-31`).
  Four live tests failed before the changes and passed afterwards.
  They cover SOAP reads and updates, the two vitals filters, blood
  pressure averages, care plan types and questionnaire visit selection.

- [x] Reproduced a deleted Observation replacing a current one, a note
  classified under the wrong category and a missing laboratory flag
  (`W-30`). All nine PostgreSQL clinical lookup tests now pass. They
  check the report and procedure title comparisons separately, and cover
  grouped code filters, missing values and case and accent differences.

- [x] Fixed missing medication entries, missing list titles and duplicate
  Location mappings (`W-28`). The first three PostgreSQL regressions
  in `openemr-db/tests/clinical_lookups.rs` failed before the change and
  passed after it. The tests distinguish token and exact issue types,
  check group membership and verify the patient and type on list writes.
- [x] Reproduced missing vaccine and drug form titles on PostgreSQL.
  All six clinical lookup tests now pass, including the dispense check
  that keeps the dosage of another patient's prescription out.
- [x] Restored the PHP oracle's fresh MariaDB install (`W-29`). Recorded
  11 mixed-case problem and allergy cases twice, including a refused
  FHIR update. Both recordings agreed. Local PostgreSQL 19 replay passed
  all 1,900 API and 26 OAuth cases. It also verified the saved standard
  API updates and rollback of the refused FHIR write (`FH7.223`).
  See the golden README for the limited recording command. Re-recording
  the full suite still needs `W-09`.

- [x] Fixed FHIR Patient searches that combined fields from different
  additional addresses (`W-26`). The live regression reproduced the false
  match and passed after the query changed to use one joined row.
- [x] Reject duplicate native digests and invalid release dates before
  writing package files (`W-27`). The offline tests passed, and regenerating
  from the published 0.5.2 checksums reproduced all four files unchanged.

## 2026-12-28 review

- [x] Fixed `OS1.12` in source. The 0.5.2 health command tried only IPv4
  when the development server listened on `::1`. The health suite checked
  liveness and an unavailable database on IPv6. The rebuilt binary reached
  the default listener on macOS and served the published UI.
- [x] Fixed inconsistent URL decoding in `AC4.153` and `AC4.163`.
  `scope_and_consent_decode_the_same_category` reproduced the consent
  parser interpreting `%+1` as a control character. PHP reports `% 1`.
  Both paths now share a decoder that consumes at least one byte per step.
- [x] Recheck the [weekly quality run](https://github.com/openemr-rust/openemr-rust/actions/runs/52286495936)
  after integration. Done 2026-12-30: coverage and all four mutation parts
  [passed on `main`](https://github.com/openemr-rust/openemr-rust/actions/runs/52707074784). Coverage stopped on the ValueSet ordering case on
  `main`, and four mutations stalled in the old decoder loops. Keep the
  timeout policy in place. A focused local run caught all 20 mutations
  that compiled. Three failed to compile and none timed out.

## 2026-12-27 follow-up

### P0 — [26 December audit](docs/audits/2026-12-26.md)

- [x] **A. Isolate live fixtures.** Give OAuth and golden replay, browser
  tests and MySQL import their own databases. Remove the 38-table cleanup
  from `ebc4a7b` that could delete concurrent inserts. The live runs left
  synthetic facility 42, both existing site keys and the MariaDB bystander
  intact. The interrupted browser run also preserved the parent.
  A second workspace run exposed a collision on the `sevena` key. After
  sharing the private database guard across server, MFA, site key and
  concurrency tests, all 23 affected cases passed on the same database.
- [x] **B. Preserve drafts on unconfirmed saves** (`UI8.47`). Require
  the expected status and identifiers for notes, vitals, referrals and
  other transactions. Vitest and two Chromium tests exercised malformed
  responses and valid controls against the rebuilt server.
- [x] **C. Bootstrap bundled PostgreSQL** (`OS1.4`, `OS1.5`, `OS1.10`).
  `scripts/container-test-compose.sh` confirmed readiness and a TLS session
  on empty volumes and after restart on local arm64 Podman.
- [x] **D. Load only the verified archive** (`CP14.20`, `CP14.25`).
  Reject ambiguous inputs, failed tag removal, failed loads and missing
  references. `python3 scripts/container-test-release.py` exercised these
  cases with a signed synthetic bundle and a controlled engine.

### Claude Code session review, 13–26 December

Fixture cleanup is tracked in A above. Commit trailers identify the sessions
(`AI_STATEMENT.md`).

- [x] **P1** Make mutation timeouts fail or require explicit, reviewed
  exceptions. Keep the resource limits from `5230f14`. `scripts/test-check-mutants.sh`
  rejected a timeout, missing input and an unexpected miss.
- [x] **P1** Stabilize the PHP fixture for `api-fhir-patient-put-same` and
  restore the address comparison widened in `d97b5c4`. The street regression
  test distinguished a changed line from a generated start date. Both
  synthetic replays matched all three distinct recorded addresses.
- [x] **P2** Consolidate the duplicate FHIR refusal reasons introduced
  in `2856571`. Both paths now use `fhir_unsupported::DECLINED`. Replay
  matched the recorded 405 responses for all 14 routes.
- [x] **P2** Split `openemr-server/tests/oauth.rs` by responsibility.
  It grew from 7,073 to 10,724 lines between `c95b18b` and `f9353cb`.
  The new modules share fixture helpers. The compiled list retained all
  91 original tests and includes four new regression tests.
- [x] **Historical** FHIR writes could select expired addresses. `3658148`
  added shared selection and partial-date cases in `fhir_patient_write.rs`.
- [x] **Historical** The proposed 0.1.4 broke the database library API.
  `e1c3c33` corrected the version to 0.2.0 before publication and added
  the compatibility check to `CONTRIBUTING.md`.

### Remaining findings from the [26 December audit](docs/audits/2026-12-26.md)

- [x] **P1 E–G, P, Q** Share source validation, align document paths,
  collect report times before commit, reject case collisions and exclude
  concurrent writes during import. The live `source_shape`, `fixture_import`
  and `import_run` suites passed, including the final-clock rollback,
  writer lock, null-depth decoy, unsupported version and charset cases.
- [x] **P1 H–I** Separate calendar providers by identity. Clear stale audit
  results on a failed refresh and allow a retry. The two Chromium cases
  for namesakes and refresh failures passed against the rebuilt server.
- [x] **P1 J** Pin each documented golden exception to the expected Rust
  response. Tests rejected a substituted 404, an unrelated body and a
  stale exception, and checked UUID references for consistency. The final
  live replay passed all 1,889 API and 26 OAuth cases using the existing
  PHP recordings.
- [x] **P1 K** Resolve the native release tag once and check version and
  commit identity through publication. In a temporary local Git repository
  the workflow commands accepted the tag and rejected both a different
  dispatch branch and a moved tag. No artifacts were published.
- [x] **P1 L–M** Verify exported provenance, scan the staged archive before
  signing, apply exceptions per package and rescan retained releases.
  All five arm64 export digests matched. Server and full scans passed.
  Local tests covered failed scans, changed bytes, KEVs, partial exemptions
  and previous releases. The scheduled GitHub job has not been exercised here.
- [x] **P1 N** Require selected live test prerequisites, separate oracle
  recording from replay and fail the example harness on missing responses.
  Missing TLS, oracle and PHP key output settings all failed. The key
  writer produced the three expected files in a private directory. The
  FHIR script rejected an empty search and an intermediate 500. The live
  examples passed.
- [x] **P1 O** Verify registry restrictions and read back a marker from
  the site volume after recreating the application. A controlled engine
  tested policy propagation and refusal on an ordinary network error.
  Real arm64 Podman recovered the marker after recreating the server.
  The complete offline independence exercise remains unverified here.
- [x] **P2** Check development instructions, explicit loopback health
  probes, secret exclusions, pinned workflow images, streaming document
  downloads and documentation corrections. `health`, `tls`, `containers`
  and `repository` passed. Both APIs streamed the 64 MiB synthetic file
  through the audit middleware. Encrypted files still require complete
  authentication before serving and decrypt one at a time.

**Local verification.** All 558 standard tests and doctests passed.
All 167 routine live tests passed on a fresh database and again on the
previously conflicting database, preserving all four existing key rows.
All 40 browser cases passed together with longer local timeouts. Each of
the 12 fuzz targets ran for 30 seconds. The five arm64 exports were built
in separate runs after the Podman VM ran out of storage. The full image
passed the hardened runtime checks and a fresh Compose restart.
The PHP oracle was not re-recorded.

## Handoff — 2026-12-05

Read this first. It is the state of the repository at `4be32b3` and what to
do next. The rest of this file is the full task list.

### Where things are

- **Repository**: `~/git/openemr-rust/openemr-rust`, branch `main`, pushed
  to all three remotes (`origin` has one fetch URL, GitHub, and push URLs for
  GitHub, GitLab, Codefloe). Working tree clean.
- **CI**: green on `4be32b3`, [run 47570937331](https://github.com/openemr-rust/openemr-rust/actions/runs/47570937331): web success; rust success; deny success. GitHub Actions only;
  the other forges run no CI.
- **Commits**: `ab74e12` plan, tasks, spec root; `4f80060` Lily under
  GPL-3.0-only; `0f8a61f` workspace, server, PostgreSQL 19 checks,
  openemr-web; `4be32b3` CI fix for pnpm.
- **Uncommitted** (2026-12-05, `/loop continue backlog`): `spec/schema/`,
  crate `openemr-schema` with the vendored `database.sql`, the first two
  generated migrations (38 tables), `spec/access/` and the ACL check, `openemr-db/build.rs` and `tests/schema.rs`, the
  handoff section, audit `W-03` closed and `W-04`, `W-05` added, and the
  table-count corrections. All tests, clippy, `cargo deny`, and
  `sqlx prepare --check` pass locally. Not yet run in CI.

### Decisions made by the maintainer (do not reopen)

| Decision | Where recorded |
| --- | --- |
| Rust, Axum, Axa, sqlx, PostgreSQL 19 | `plan.md` decisions 4–6, `W0.18`–`W0.20` |
| One Cargo workspace plus one pnpm package | `W0.14` |
| License GPL-3.0-or-later, the same as OpenEMR; `LICENSE` copied from OpenEMR | `plan.md` decision 1, `W0.36`–`W0.37` |
| UI: SvelteKit 3, Svelte 5, `@lilydesignsystem`, taken under GPL-3.0-only | `plan.md` decision 10, `W0.38`–`W0.40` |
| Parity target: OpenEMR 8.6.0, schema 589, ACL 15 | `W0.9`, `openemr-core/src/parity.rs` |

### Still open for the maintainer

1. Name and trademark position for "OpenEMR" (`TRADEMARKS.md`).
2. Multi-site: one database per site, or one schema per site (`OS1.9`
   onward).
3. ~~`W-01`: an `aws-lc-rs` TLS provider~~: done 2026-12-24.

### What exists

| Path | What | Evidence |
| --- | --- | --- |
| `plan.md` | goal, decisions, architecture, phases, comparison with openehr-rust | — |
| `spec/index.md` | root spec, `W0.1`–`W0.40`, prefix register, parity ladder | — |
| `spec/operations/index.md` | `OS1.1`–`OS1.8` with an evidence table | tests named there |
| `spec/audit.md` | the audit register | — |
| `spec/crypto-inventory.md` | derived from `Cargo.lock` and `cargo tree` | — |
| `openemr-core` | parity constants; no dependencies (`W0.15`) | 1 unit test |
| `openemr-db` | PostgreSQL ≥ 19 check, production `sslmode=verify-full` check, empty `MIGRATOR` | 5 unit, 3 live tests |
| `openemr-server` | Axa app, health probes, serves `OPENEMR_WEB_DIR` | 4 unit, 6 integration (1 live) |
| `openemr-auth` | OpenEMR-compatible password hashing and the login decision (`AC4.20`–`AC4.36`) | 16 (1 needs PHP) |
| `openemr-schema` | MySQL `database.sql` → PostgreSQL DDL (`SC2`); `upstream/database.sql` vendored from OpenEMR `72d558ee` | 18 unit, 2 upstream |
| `spec/schema/index.md` | `SC2.1`–`SC2.17` | tests named there |
| `openemr-db/migrations/20261205000100_core_tables.sql` | six core tables, generated | live tests in `tests/schema.rs` |
| `openemr-db/migrations/20261205000200_encounters_lists_logs.sql` | eight tables, generated | 3 more live tests in `tests/schema.rs` |
| `openemr-web` | SvelteKit 3 static build, Lily `SkipLink` and `Header`, readiness status page | `svelte-check` clean, 3 vitest |
| `openemr-db/.sqlx/` | offline query cache | `cargo sqlx prepare --check` in `openemr-db`, in CI |
| `compose.yaml` | PostgreSQL 19 on `127.0.0.1:55419` | — |

### How to resume

```sh
cd ~/git/openemr-rust/openemr-rust
podman compose up -d
export DB_URL=postgres://openemr:openemr@127.0.0.1:55419/openemr
export OPENEMR_TEST_DATABASE_URL=$DB_URL DATABASE_URL=$DB_URL
RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets
cargo test --workspace -- --include-ignored
(cd openemr-web && pnpm install && pnpm run check && pnpm run test && pnpm run build)
OPENEMR_WEB_DIR=openemr-web/build cargo run -p openemr-server   # http://localhost:1241/
```

### Next, in order

1. **Next schema batch** (`SC2`, done for the first six tables): see
   "Migrate the remaining tables" under P1 for the command and the order.
2. **`spec/migration/`** (`MG3`) and create `openemr-migrate` (MySQL 8 at
   schema 589 → PostgreSQL 19, fail-closed verifier).
3. **`spec/access/`** (`AC4`): ACL, defaults, passwords, and the login
   decision done (`AC4.1`–`AC4.12`, `AC4.20`–`AC4.24`, `AC4.30`–`AC4.67`).
   Next: MFA (TOTP first; see "Login, sessions, MFA"), then the
   first-user creation that `AC4.10` defers.
4. **Golden-response harness**: PHP OpenEMR 8.6.0 in a container
   (`openemr/openemr` image), record the standard API, replay against Rust.
5. **TLS live test** for `OS1.4`: a PostgreSQL 19 container with a test CA;
   trusted name passes, wrong name, unknown CA, plaintext-only fail.
6. **Browser tests in CI**: Playwright plus axe-core against
   `openemr-server` serving the build (`W0.40`).
7. **CI checks still missing**: crypto inventory against `Cargo.lock`;
   audit-register counts; docs claims.

### Things that will trip you up

- **Axa reads `DB_URL`**, not `DATABASE_URL`; it warns and ignores the
  latter. `DATABASE_URL` is only for sqlx's compile-time macros and
  `cargo sqlx prepare`.
- **Axa's default port is 1241**, and it binds `localhost`, which may be
  IPv6 `::1` only: use `curl http://localhost:1241`, not `127.0.0.1`.
- **Axa installs `aws-lc-rs`** process-wide (`axa::tls::install_provider`,
  `OS1.7`). A dependency that brings `ring` fails `cargo deny check`.
- **SvelteKit 3 is not SvelteKit 2**: no `svelte.config.js` (configuration
  goes in `sveltekit({...})` in `vite.config.ts`); `tsconfig.json` extends
  `$app/tsconfig`; `$lib` is gone, use `#lib` from `package.json`
  `imports` and import `.ts` files with their extension.
- **TypeScript is 7.1**: 7.0 was outside svelte-check 4.7.9's peer range;
  4.8 accepts 7.1.
- **The static build's fallback is `200.html`**, not `index.html`
  (adapter-static would overwrite the prerendered index).
- **New queries need the cache**: after adding or changing a `query!`, run
  `cargo sqlx prepare -- --all-targets` in `openemr-db` with the database up, or CI fails.
- **Live tests share one database**: tests in one file run in parallel, so
  those that rewrite the same rows (`openemr-server/tests/oauth.rs`) take a
  shared lock.
- **Pushing to a forge can hang** on SSH. If `git push` stalls, push each
  forge on its own with
  `GIT_SSH_COMMAND="ssh -o ConnectTimeout=20 -o ServerAliveInterval=10"`.
- **`gh run list --commit` needs the full SHA**; a short one silently matches
  nothing.
- **Clippy `doc_markdown`**: proper names go in `clippy.toml`
  `doc-valid-idents`, not in backticks.
- **Never hand-edit a generated migration.** Regenerate it with
  `openemr-schema`; the golden test fails otherwise (`SC2.1`). Write it
  with a shell redirect: capturing the output in the REPL and writing it
  back dropped the final newline.
- **Never change a migration after it has been applied anywhere.** sqlx
  stores each migration's checksum and refuses a changed one
  (`migration … was previously applied but has been modified`). Add a new
  migration instead. Locally, reset the disposable database with
  `podman exec openemr-rust-pg19 psql -U openemr -d openemr -c "DROP SCHEMA public CASCADE; CREATE SCHEMA public;"`.
- **Count OpenEMR's tables with the parser, not `grep`**: two `CREATE
  TABLE` statements are written irregularly (audit `W-05`).
- **The shell eats backticks in REPL `$` templates**: search Markdown with
  a script, not `grep` patterns containing backticks.
- **`String.prototype.replace` expands `$` patterns in its replacement**:
  a replacement containing `` `$2y$12$` `` inserted the text before the match,
  three times, duplicating `spec/access/index.md` (found and rebuilt
  2026-12-06). Insert text with `split`/`join`, slicing, or `edit`.

## P0 — foundation

- [x] **Measure the source system** (S). OpenEMR `master` at `72d558ee`,
      2026-12-05: 8.6.0, schema 589, ACL 15, 297 tables (first counted as 295, `W-05`), 100 standard routes (first counted as 95, `W-07`),
      136 FHIR routes (first counted as 127, `W-11`), 36 FHIR controllers, 35 forms. Figures in
      `plan.md` §The source system.
- [x] **Write `plan.md`, `tasks.md`, `spec/index.md`** (S). 2026-12-05.
- [x] **Decide the license** (S). GPL-3.0-or-later, the same as OpenEMR,
      decided by the maintainer 2026-12-05 (`W0.36`). `LICENSE` is
      OpenEMR's file, copied unchanged.
- [x] **Apply the license to every crate** (S). Done 2026-12-05: every
      crate inherits it, `openemr-web` declares it. `license =
      "GPL-3.0-or-later"` in the workspace package table, inherited by every
      crate; `deny.toml` allows only GPL-3.0 compatible licenses (`W0.37`).
- [x] **Move the OAuth 2 pages to the front end** (M, `W0.42`). The
      login (`AC4.100`), consent (`AC4.107`), and patient-selection
      (`AC4.173`) pages are rendered by `openemr-server`
      (`oauth_login.rs`, `oauth_consent.rs`, `oauth_patient.rs`). Specify
      the JSON endpoints they need, build the pages in `openemr-web`, keep
      the golden replay's status and redirects, and remove the HTML.
      Login done 2026-12-07 (`AC4.183`, `AC4.184`, `/oauth/sign-in`, browser
      test of the whole code flow, which found that no sign-in could finish
      in a browser: `AC4.106`, `AC4.107`). Consent done 2026-12-07
      (`AC4.185`, `/oauth/authorize`). Patient selection done 2026-12-07
      (`AC4.186`, `/oauth/patient`): the back end renders no page. Security
      keys on the sign-in page (`AC4.103`), 2026-12-07.
- [ ] **Decide the name and trademark position** (S, maintainer). Record it
      in `TRADEMARKS.md`. The crate name `openemr` is held on crates.io by a
      placeholder, `openemr` 0.0.1 (`openemr/`), published 2026-12-06 at the
      maintainer's request; 0.1.0, with a project description, was published
      2026-12-07 at the maintainer's request; 0.1.1, its state brought up to
      date, 2026-12-15 at the maintainer's request. The other six crates
      (`openemr-auth`, `-core`, `-db`, `-migrate`, `-schema`, `-server`) were
      first published at 0.1.1 on 2026-12-16 at the maintainer's request; the
      fuzz crate stays unpublished. All seven at 0.1.2 the same day, at the
      maintainer's request (crate READMEs, examples in the API docs); at
      0.1.3 on 2026-12-18 (FHIR Patient, Practitioner, Organization writes);
      at 0.2.0 on 2026-12-23 (the other FHIR writes, more FHIR searches, and
      the fixes of the 2026-12-22 audit);
      at 0.2.1 on 2026-12-24 (TLS in the importer built alone, `W-19`), at
      0.3.0 the same day (`AP6.138`, `OS1.7`), at 0.4.0 on 2026-12-24
      (session sign-out across servers, `AC4.45`, `W-22`), and at 0.5.0 on
      2026-12-26 (Axa 0.31.0, rootless Podman containerization `CP14`,
      `<NAME>_FILE` secret mounts, and `openemr-server health`, `OS1.12`), and
      at 0.5.1 the same day (`axum_session` 0.23.3).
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
- [x] **Browser tests in CI** (M). Playwright against `openemr-server`
      serving the build (`AC4.66`, CI job `e2e`), and axe-core on every
      page and state, signed out and signed in (`W0.40`,
      `e2e/a11y.spec.ts`), 2026-12-06: no violations; a planted image
      without alt text and an unlabelled input were caught, so the check is
      live. A manual WCAG review is still owed.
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
- [x] **TLS to PostgreSQL** (S). Production requires one
      `sslmode=verify-full` (`OS1.4`, unit-tested, 2026-12-05). Live test
      2026-12-06 (`OS1.10`): against `scripts/tls-postgres.sh` the trusted
      name connects; the wrong name, an unknown CA, and a plaintext server
      are refused, each for that reason; run in CI. The provider is
      `aws-lc-rs` since 2026-12-24 (`OS1.7`).
- [x] **Rootless Podman containerization** (M, `CP14.1`–`CP14.26`).
      2026-12-26: `spec/containerization-with-podman/` (`index.md`,
      `inventory.md`, `independence-report.md`); minimal `FROM scratch`
      runtime stages (`server`, `migrate`, `web-assets`, `full`) built from
      signed Fedora 45 RPMs without shells, package managers, Docker, or
      Google registries; `<NAME>_FILE` secret mounts (`OS1.3`, `AC4.12`,
      `AC4.42`, `MG3.17`); `openemr-server health` (`OS1.12`); CycloneDX
      SBOMs, SLSA v1 provenance, OpenSSH Ed25519 release signing, and paired
      Trivy + Fedora `dnf advisory` scans. Verified on `linux/arm64`
      (`scripts/container-test-independence.sh`) and on `linux/amd64` in CI
      ([run 51959674464](https://github.com/openemr-rust/openemr-rust/actions/runs/51959674464)).
- [ ] **Containerization remaining follow-ups** (M, `CP14.6`, `CP14.25`,
      `W-23`). (1) Transfer a signed portable OCI archive to a second
      physical host and run `scripts/container-verify-release.sh --smoke`
      (`CP14.25`). (2) Replace flagged optional and CI dependencies when
      approved by the maintainer (`W-23`): build the golden oracle PHP
      OpenEMR 8.6.0 image from upstream source `72d558ee` on Fedora 45
      instead of `docker.io/openemr/openemr`, move `.github/workflows/ci.yml`
      and `quality.yml` `services:` from Docker Hub short names
      (`postgres:19`, `mariadb:11`, `mysql:8.4`) to `containers/postgres19`,
      `containers/mariadb`, and source-built MySQL 8.4, and use
      distribution-packaged Chromium with
      `PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1`.
- [x] **Homebrew and Winget package distribution** (S, `OS1.13`–`OS1.15`).
      2026-12-26: `.github/workflows/release.yml`
      ([run 52014285650](https://github.com/openemr-rust/openemr-rust/actions/runs/52014285650))
      built and smoke-tested all five `v0.5.1` release targets
      (`aarch64-apple-darwin`, `x86_64-apple-darwin`,
      `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu`,
      `x86_64-pc-windows-msvc`) and published `SHA256SUMS.txt`.
      `scripts/update-package-manifests.sh` generated
      `packaging/homebrew/Formula/openemr-rust.rb` (published to
      `openemr-rust/homebrew-tap` via `scripts/publish-homebrew.sh`) and
      the Winget v1.10.0 multi-file manifests under
      `packaging/winget/manifests/o/openemr-rust/openemr-rust/0.5.1/`.
      Checked statically by `openemr-schema/tests/packaging.rs`.
- [ ] **Submit Winget manifest to `microsoft/winget-pkgs`** (S, `OS1.15`).
      Submit `packaging/winget/manifests/o/openemr-rust/openemr-rust/<version>/`
      to `microsoft/winget-pkgs` so `winget install openemr-rust.openemr-rust`
      resolves from the default community catalog once the maintainer decides
      the public name and trademark position (`TRADEMARKS.md`).
- [~] **CI** (M). `.github/workflows/ci.yml`: fmt, clippy with
      `-D warnings`, tests including the live ones on a `postgres:19`
      service, `sqlx prepare --check`, `cargo deny`, and the
      `openemr-web` check, test, and build. Green on `4be32b3`,
      [run 47570937331](https://github.com/openemr-rust/openemr-rust/actions/runs/47570937331)
      (2026-12-05). The first run, on `0f8a61f`, failed in the web job:
      `pnpm/action-setup` read the root `package.json`. Red again on every
      push from `c523f15` through `f433d19` (audit `W-08`); fixed and
      green again since, last on `e1c3c33`
      ([run 51461896500](https://github.com/openemr-rust/openemr-rust/actions/runs/51461896500), 2026-12-23).
- [x] **CI checks still missing** (S). 2026-12-06,
      `openemr-schema/tests/repository.rs`, run by `cargo test` in CI: the
      crypto inventory against `Cargo.lock` (it found 18 crates missing,
      now listed); the audit register numbered without gaps, each status
      `open` or `closed <date>`, every `W-<n>` named in the documents
      present; and the spec register's "written" ranges equal to the ids
      each spec file defines, `W0` without gaps. Each check was shown to
      fail on a planted error.
- [x] **Repository documents** (M). 2026-12-06: README (independence,
      not certified, not in production); SECURITY.md; CONTRIBUTING.md;
      CODE_OF_CONDUCT.md (Contributor Covenant 3.0); GOVERNANCE.md;
      AI_STATEMENT.md; CLAUDE.md and AGENTS.md, descriptive, pointing at the
      spec. Still the maintainer's: enabling GitHub private vulnerability
      reporting (off; SECURITY.md says so) and the name decision.
- [x] **Audit register** (S). `spec/audit.md`, 2026-12-05: `W-01` (`ring`
      through Axa, open), `W-02` (Axa accepts `sslmode=require`, closed by
      `OS1.4`), `W-03` (CI never run, open). The CI check of its counts is
      still to do.
- [x] **Cryptography inventory** (S). `spec/crypto-inventory.md`, derived
      from `Cargo.lock` and `cargo tree -i ring` on 2026-12-05.
- [x] **License allow-list** (S). `deny.toml`; `cargo deny check` passes
      (advisories, bans, licenses, sources) on 2026-12-05 (`W0.37`).
- [x] **Raise `W-01` with Axa** (S, maintainer). Axa has been on
      `aws-lc-rs` since 0.25; this project since 2026-12-24.

## P1 — importer, identity, standard API

### Specification first

- [x] **`spec/schema/` rules and generator** (L). 2026-12-05:
      `spec/schema/index.md` `SC2.1`–`SC2.17`; crate `openemr-schema`
      (no dependencies) parses all 297 tables of the vendored
      `openemr-schema/upstream/database.sql` and emits PostgreSQL DDL. The
      whole output (297 tables, 592 indexes, 33 on-update triggers) applied
      in one transaction to PostgreSQL 19.0 with `ON_ERROR_STOP`. 18 unit
      tests and 2 upstream tests (`every_table_in_database_sql_translates`,
      `the_core_tables_migration_is_generated`).
- [x] **Migrate the remaining tables** (L). All 297 done 2026-12-06 (batch
      6: `20261206001900_remaining_tables.sql`, its rows, the `version` row
      `SC2.22`, and `erx_ttl_touch`; `every_table_in_database_sql_is_migrated`
      fails if a table lacks a migration). Earlier: 173 of 297 (2026-12-06; the
      24 `gacl_*` tables in `20261205000300_access_control.sql`, 2026-12-05).
      Batch 3 done 2026-12-06: `20261206001300_documents_billing_forms.sql`
      and its rows (`billing`, `categories`, `documents`, `immunizations`,
      `prescriptions`, seven encounter forms); live test
      `the_third_batch_exists_with_the_document_categories`. Batch 4 done
      2026-12-06: `20261206001500_codes_insurance_history_forms.sql` and its
      rows (50 tables: codes, ICD-10 mappings, insurance, history, notes,
      every remaining `form_*`); live test
      `the_fourth_batch_exists_with_its_seed_rows`. Batch 5 done 2026-12-06:
      `20261206001700_scheduling_procedures_rules_portal.sql` and its rows
      (62 tables); live test `the_fifth_batch_exists_with_its_seed_rows`.
      Batch 2 done 2026-12-05:
      `20261205000200_encounters_lists_logs.sql` (`form_encounter`,
      `forms`, `lists`, `layout_options`, `uuid_mapping`, `globals`,
      `log`, `api_log`); live tests `the_second_batch_exists`,
      `an_enum_column_refuses_a_value_outside_its_list`,
      `every_on_update_column_has_its_trigger`. For each batch: generate with
      `cargo run -p openemr-schema -- openemr-schema/upstream/database.sql <tables…> > openemr-db/migrations/<timestamp>_<name>.sql`
      (shell redirect, so the file ends in a newline), add the entry to
      `MIGRATIONS` in `openemr-schema/tests/upstream.rs`, add it to the
      table in `spec/schema/index.md`, and add live tests for any
      table-specific behavior.
- [x] **Seed data** (M). 2026-12-05: `SC2.18`–`SC2.21`;
      `openemr-schema --rows`; all 5,949 `INSERT`s (7,093 rows, 53 tables)
      applied to PostgreSQL 19 with matching per-table counts;
      `20261205000400_seed_rows.sql` seeds the 38 migrated tables. From now
      on each table batch needs two migrations: DDL, then
      `cargo run -p openemr-schema -- --rows openemr-schema/upstream/database.sql <tables…>`
      into the next migration, listed in `ROW_MIGRATIONS` in
      `openemr-schema/tests/upstream.rs`. (The earlier count of 5,920 was a
      line-based grep; the parser finds 5,949.)
- [x] **Default ACL seed** (M). Done 2026-12-05: `AC4.8`–`AC4.10`,
      `openemr-schema --acl`, migration `20261205000500_default_acl.sql`
      (13 sections, 66 ACOs, 7 groups, 18 ACLs), live test of real default
      permissions per group. Original note: The 13 ACO sections, 66 ACOs, 7 groups, and
      their ACLs are created by PHP code (`Installer::install_gacl`), not by
      `database.sql`, so a fresh database has no permissions. Vendor
      `library/classes/Installer.class.php`, extract the `add_*` calls in
      `install_gacl` strictly, and generate the seed with phpGACL's id
      sequence (`*_seq` start at 9, so ids start at 10) and nested-set
      numbering (`add_group`: root 1–2; each child inserted at the parent's
      `rgt`). Skip only the install user (`$this->iuser`), which belongs
      to user creation.
- [~] **Case-insensitive search** (M). Audit `W-04`. 2026-12-06: the
      `openemr_ci` collation (`SC2.23`), used by the sign-in menu. Left:
      finish naming it per column in each search's spec. The list lookup
      (`AP6.28`) and the patient, insurer, employer and insurance policy
      filters (`AP6.44`, `AP6.87`, `AP6.99`, `AP6.102`) now name the comparisons.
      Directory, terminology and FHIR Patient lookups now name the
      comparisons in `AP6.34`, `AP6.36`, `AP6.65`, `FH7.18`, `FH7.318` and
      `FH7.319`. See `openemr-db/tests/{collation,codes,patient_search}.rs`
      for the exact-match controls. Encounter, condition, allergy, medication,
      prescription and location lookups are covered by `W-28`.
      Drug, dispense and immunization options and mixed-case problem
      and allergy writes now have live tests. See `W-30` for clinical
      notes, procedures, laboratory reports and Observation forms.
      Form directory checks and patient agreement are covered by `W-31`.
      Practitioner roles, care teams, related persons, occupation,
      industry and smoking status are covered by `W-32`. See `W-33` for
      Group UUID mappings and ValueSet list lookups. See `W-34` for
      Observation UUID lookups, resource paths and vitals writes.
      Screening history lists, care plan replacements and FHIR visit
      checks are covered by `W-35`. Next check the `drug_units` list
      used on immunization writes and the document upload list
      `files_white_list`, distinguishing list lookup from validation.
- [x] **`spec/migration/`** (M). Importer and verifier requirements:
      zero dates, collations, serialized columns, encryption, sequences,
      documents. Fail closed. 2026-12-06: `MG3.1`–`MG3.17`, with the
      canonical value form. Open: CouchDB documents, MariaDB-specific types.
- [x] **`spec/access/` ACL decision** (M). 2026-12-05: `AC4.1`–`AC4.7`
      from `AclMain::aclCheckCore` and phpGACL `acl_query`: nested-set
      groups, deny wins, exact return values with no hierarchy, superuser
      first, a failed query never grants.
- [~] **`spec/access/` remainder** (M). `aclCheckAcoSpec` (`AC4.11`) and
      the first user with `openemr-first-user` (`AC4.12`) done 2026-12-06,
      with the installer's TOTP option (`--totp`, `AC4.70`).
      `aclCheckForm`, `aclCheckIssue`, and the calendar
      category ACO done 2026-12-06 (`AC4.71`–`AC4.73`). The authorization server is specified in `spec/access/oauth2.md`.
      Left: launching an app from an EHR screen (`AC4.170`).
- [~] **`spec/api/`** (M). The standard routes, each with method, path,
      scope, request, response, and status codes. 2026-12-06: the shared
      surface and the route table (`AP6.1`–`AP6.9`): OpenEMR 8.6.0 has 100
      standard routes, not 95 (five `$`-operation routes use single-quoted
      keys); the table is tested against the route file. The route sections now
      specify fields and `AP6.25`–`AP6.26` cover resource scopes. The
      error-body decision is still open (audit `W-06`).

### Build

- [~] **PostgreSQL schema for the P1 tables** (L). Started 2026-12-05:
      `openemr-db/migrations/20261205000100_core_tables.sql` (generated)
      holds `patient_data`, `users`, `users_secure`, `facility`,
      `uuid_registry`, `list_options`. `openemr-db/tests/schema.rs` (5
      live tests) checks lower-case columns, `uuid` and identity types, no
      invented primary key on `patient_data`, the on-update trigger
      (advances, keeps an explicit value, ignores a no-op update), and the
      unique `uuid` index. `openemr-db/build.rs` makes Cargo rebuild when a
      migration is added: without it, the first test run used the old,
      empty, embedded set and four tests failed.
- [~] **`openemr-migrate`** (L). Reads MySQL 8 at schema 589 and writes
      PostgreSQL 19. Refuses any other schema version by name. 2026-12-06:
      the crate, with the version check (`MG3.2`) and the value rules
      (`MG3.7`–`MG3.12`), no I/O; then the MySQL reader (session, snapshot,
      version, charset check, rows read as stored), live against MariaDB
      (an account that may create databases; local: `mariadb-install-db` and `mariadbd` under
      `target/mariadb-test`, port 55430; CI: a `mariadb:11` service).
      Then the PostgreSQL writer (`jsonb_populate_recordset` batches, so
      each value passes its column type's input function; identities
      moved), live end to end. Then the run (`run::run`: version, charsets, unknown
      source tables, target check against the seeded tables, every table in
      one transaction) and its report. Live end to end into a freshly migrated
      database (`tests/import_run.rs`). Then the command (`MG3.17`: URLs from the environment,
      transport and target-schema checks, report on standard output). Then the verifier
      (`MG3.16`, `openemr-migrate verify`), live. Then the document file checks
      (`MG3.14`, OpenEMR's `path_depth` lookup, SHA-1 or SHA3-512), live.
      The importer streams each table in batches of 1000. The verifier streams
      too (an order-free digest per table, a second pass only where it
      differs). 2026-12-23: a target changed since its migration is refused,
      its seeded rows compared with `seeds::SEEDED`; a migration that changes
      seeded rows needs that list made again (`tests/seeds.rs` prints it).
      2026-12-24: read live from MySQL 8.4 for the first time; built alone it
      had no TLS and could not sign in (audit `W-19`), fixed in
      0.2.1; CI's `mysql8` job reads MySQL 8.4 with the importer alone.
      Next: CouchDB documents. Driver: sqlx's
      `mysql` feature at the workspace's sqlx version, without its `rsa`
      feature (`rsa` 0.10 is a release candidate with the Marvin timing
      advisory history); so the source connection uses TLS, which
      `caching_sha2_password` then needs no RSA for. Check `cargo deny`
      and the crypto inventory (`W0.28`) when adding it.
- [x] **Verifier** (M). Per table: row count, normalized row digest.
      Zero discrepancies is the only pass. 2026-12-06: `MG3.16`, under
      `openemr-migrate` above. Foreign-key coverage dropped: OpenEMR 8.6.0
      declares no foreign keys (the `references` in `database.sql` are
      comments).
- [~] **Import fixtures** (M). `sql/database.sql` plus
      `example_patient_data.sql` from OpenEMR 8.6.0, then a de-identified
      real database. 2026-12-06: the first two, imported and verified live
      (`openemr-migrate/tests/fixture_import.rs`, about a minute). Next: a
      de-identified real database, which needs a source.
- [x] **Password verification** (S). 2026-12-05: crate `openemr-auth`,
      `AC4.20`–`AC4.24`: verify, needs-rehash, and hash, matching
      `AuthHash` for bcrypt, Argon2i/id, and SHA-512 crypt. Vectors made by
      PHP 8.6 (`php openemr-auth/tests/vectors.php > openemr-auth/tests/vectors.json`);
      a round-trip test runs PHP (CI installs PHP 8.4). Hash crates are
      built with `opt-level = 3` in dev (`Cargo.toml`), or the tests take a
      minute.
- [~] **CryptoGen compatibility** (M). Database values, drive and database
      keys, key creation (`AC4.56`, `AC4.57`, `AC4.61`, 2026-12-05/06), and
      `PasswordBasedCrypto` with the TOTP fallback (`AC4.68`, `AC4.69`,
      2026-12-06), each against PHP OpenEMR. Encrypted documents
      on disk (`encryptForFilesystem`, `AP6.96`, 2026-12-07), against a file
      OpenEMR wrote.
- [~] **Login, sessions, MFA** (L). 2026-12-05: the login decision
      `openemr_auth::login::decide` (`AC4.30`–`AC4.36`, 12 tests): order,
      counters, timing defence, lockout windows, expiry, rehash, exact log
      text. Then `openemr_db::login::attempt` (`AC4.37`–`AC4.40`):
      `groups` and `ip_tracking` migrated (`20261205000600_login_tables.sql`),
      globals read with OpenEMR defaults, counters, rehash; live-tested.
      Every attempt writes its `log` row and SHA3-512 checksum
      (`openemr_db::audit`, `AU5.1`–`AU5.5`, checksums equal PHP's).
      Then `/auth/login`, `/auth/session`, `/auth/logout` with signed,
      encrypted PostgreSQL sessions (`AC4.41`–`AC4.46`, axa-web-session).
      ACL on routes: `SignedIn` extractor, `permit`, and
      `GET /auth/acl/{section}/{value}` (`AC4.47`, `AC4.48`).
      Login page `/login` in `openemr-web` (`AC4.49`).
      Block notices queued in `email_queue` (`AC4.50`).
      Own password change `POST /auth/password` with OpenEMR's rules,
      history, token revocation, and the expiry warning (`AC4.51`–`AC4.54`;
      OpenEMR has no forced change, only the warning).
      Change-password page `/password` (`AC4.55`), verified end to end.
      `CryptoGen` values (`AC4.56`), for TOTP secrets.
      Site keys from the `keys` table and drive key files (`AC4.57`),
      checked against keys OpenEMR's own `CryptoGen` made.
      TOTP codes checked as OpenEMR checks them, used once, with the MFA
      failure counters (`AC4.58`, `AC4.59`).
      The second sign-in step: a held sign-in, `POST /auth/mfa`, and the
      code form on `/login` (`AC4.60`).
      Missing site keys made as `CryptoGen` makes them, and values written
      as `encryptForDatabase` writes them (`AC4.61`), read back by PHP.
      TOTP enrolment and deletion at `/auth/mfa` and `/mfa` (`AC4.62`).
      Verified end to end. Every request re-checks the session as
      `authCheckSession` does, and sign-outs are logged (`AC4.63`).
      Idle sessions time out through `session_tracker` (`AC4.64`).
      The email queue is sent over SMTP (`AC4.65`; templated rows later).
      Browser tests of `/login`, `/password`, and `/mfa` (`AC4.66`).
      Sign-in with OpenEMR's U2F keys through WebAuthn (`AC4.67`).
      `aclCheckAcoSpec` and the first user (`AC4.11`, `AC4.12`).
      Next: decide how new security keys are stored so PHP OpenEMR still
      demands them (see `AC4.67`), then register them.
- [~] **ACL engine and gacl import** (L). Engine done 2026-12-05:
      `openemr_core::access::decide` (6 unit tests) and
      `openemr_db::access::{applicable_acls, check}` (compile-checked
      `query!`, live test `openemr-db/tests/access.rs` covering group
      inheritance, deny precedence, disabled and AXO ACLs, direct user ACLs,
      superuser), now over the real defaults. Remaining: prove for every migrated
      user and every ACO the same answer as PHP OpenEMR (golden harness).
- [~] **Audit log** (M). OpenEMR `log` and `api_log` semantics, plus the
      hash chain from openehr-rust. Reads are audited too. 2026-12-05:
      `newEvent` rows with OpenEMR's SHA3-512 checksum (`spec/audit-log`,
      `AU5.1`–`AU5.5`). 2026-12-06: `api_log` rows and `checksum_api`
      (`AU5.6`, `AU5.7`, PHP golden) and the tamper report's verdicts
      (`AU5.8`, live). The report's filters and sorting (`AU5.9`); SQL statement events and
      categories against OpenEMR's own class (`AU5.10`–`AU5.12`); each
      request logged (`AU5.13`); the report served to administrators
      (`AU5.14`) and shown on its page (`AU5.15`). The standard API
      writes its events (`AU5.16`). The main navigation links the page
      for administrators (`UI8.45`, 2026-12-12).
- [~] **OAuth 2 authorization server** (L). Client registration, auth code
      with PKCE, refresh tokens, client credentials with JWT assertion,
      introspection, pinned algorithms per client. 2026-12-06: the spec's
      first pass (`spec/access/oauth2.md`, `AC4.74`–`AC4.80`: endpoints,
      grants and lifetimes, PKCE, discovery), then registration
      (`AC4.81`–`AC4.91`), then the authorization request
      (`AC4.92`–`AC4.99`), then the login (`AC4.100`–`AC4.106`),
      then consent and the code (`AC4.107`–`AC4.113`), then the token
      endpoint and client authentication (`AC4.114`–`AC4.121`), then the
      password and refresh grants (`AC4.122`–`AC4.128`), then the tokens
      (`AC4.129`–`AC4.135`), then introspection (`AC4.136`–`AC4.141`),
      then logout and the keys (`AC4.142`–`AC4.149`), then the scope
      grammar (`AC4.150`–`AC4.156`), then the server's scopes
      (`AC4.157`–`AC4.162`), then the consent cards
      (`AC4.163`–`AC4.167`), then the SMART paths
      (`AC4.168`–`AC4.174`), then reading a registration
      (`AC4.175`–`AC4.179`), and error bodies (`AC4.180`, pending `W-06`).
      Implementation: the server's scope list (`openemr-core::oauth`,
      `AC4.157`), tested against OpenEMR's `ServerScopeListEntity.php`;
      discovery (`openemr-server::oauth`, `AC4.79`–`AC4.80`, `AC4.181`–`AC4.182`).
      The key formats (`openemr-auth::oauth_keys`, rsa 0.10), tested against
      keys PHP's OpenSSL made and read back by PHP; making, keeping and
      remaking the four keys (`openemr-db::oauth_keys`, `AC4.148`) and
      `GET jwk` (`AC4.149`); the scope grammar and groups
      (`openemr-core::scope`, `AC4.150`–`AC4.156`, `AC4.158`), tested against
      OpenEMR's own classes run in PHP; registration's checks
      (`openemr-server::registration`, `AC4.81`–`AC4.88`); storing clients
      (`openemr-db::oauth_clients`, `AC4.89`–`AC4.90`) and `POST registration`
      (`AC4.91`); reading a registration (`client/<path>`,
      `AC4.175`–`AC4.179`); the authorization request's checks
      (`openemr-server::authorize`, `AC4.93`–`AC4.97`) and `GET`/`POST authorize`
      (`AC4.92`, `AC4.98`, `AC4.99`), except the EHR-launch skip of `AC4.98`
      (with `AC4.170`); the login (`openemr-server::oauth_login`, `AC4.100`–`AC4.102`,
      `AC4.103`–`AC4.106`; TOTP only, see `AC4.103`); the consent choices and
      what an answer grants (`openemr-core::consent`, PHP parity); the consent
      page and its answer (`openemr-server::oauth_consent`, `AC4.107`–`AC4.113`;
      still to add: scope descriptions for non-resource scopes, the user's
      claims, the page's `persist_login`); the token endpoint's
      `authorization_code` grant by secret (`openemr-server::oauth_token`:
      access, refresh and ID tokens) and by assertion (`openemr-server::assertion`,
      `jwks_fetch`; the fetch itself is untested offline); the refresh grant; the password grant (staff;
      patients wait for `PT12`); the client credentials grant; scope narrowing
      (`AC4.159`); the EHR launch context (`AC4.133`);
      introspection; logout (OpenEMR has no revocation endpoint). Missing
      (found 2026-12-12 writing an OAuth example): an administrator's way to
      enable a client, and to grant `password`, as OpenEMR's
      `src/FHIR/SMART/ClientAdminController.php` does; until then a
      confidential client with `user` scopes (`AC4.89`) is usable only
      after an SQL update, so `examples/` has no OAuth example. Next:
      EHR launch without the screens (`AC4.170`, needs the EHR
      session). Done: patient selection (`AC4.171`–`AC4.173`), the SMART
      style (`AC4.174`).
- [x] **Golden-response harness** (M). `golden/compose.yaml` runs PHP
      OpenEMR 8.6.0; `golden_record` records `tests/golden/oauth/cases.json`
      (26 OAuth cases); `golden_oauth_matches_openemr` replays them and
      fails on any difference `differences.json` does not document (with
      its spec reference) or on a documented one that no longer differs.
      Next: cases for the standard API as its routes land, and for flows
      that need a registered client (codes, refresh, assertions).
- [~] **Standard API, 100 routes** (XL). Patient, encounter, vitals, SOAP,
      medical problem, allergy, medication, surgery, dental issue,
      appointment, immunization, prescription, procedure, drug, facility,
      practitioner, user, insurance, insurance company, list, document,
      message, transaction, product, version.
      Done 2026-12-06: the bearer check every route shares (`AP6.10`–
      `AP6.21`), `GET /api/version` and `GET /api/product` (`AP6.22`,
      `AP6.23`); the golden `api` suite. Done: route matching, the resource
      scope, and the ACL check (`AP6.24`–`AP6.27`). Done: `GET /api/list/:list_name`
      (`AP6.28`), with golden cases using a PHP staff token
      (`golden/token.sh`); the facility reads (`AP6.29`–`AP6.33`), with
      `{uuid:<table>}` in golden paths (`golden/uuid.sh`). The practitioner reads (`AP6.34`,
      `AP6.35`), with `golden/fixtures.sql`. The user reads (`AP6.36`, `AP6.37`). The facility writes (`AP6.38`–`AP6.40`). The practitioner
      writes (`AP6.41`–`AP6.43`). The patient reads (`AP6.44`–`AP6.46`). The patient writes
      (`AP6.47`–`AP6.49`). The encounter reads (`AP6.50`–`AP6.52`). The encounter
      writes (`AP6.53`–`AP6.55`). The SOAP notes (`AP6.56`–`AP6.58`). The vitals
      (`AP6.59`–`AP6.61`). The medical problems (`AP6.62`–`AP6.68`). The allergies (`AP6.69`, `AP6.70`). The medications, surgeries and
      dental issues (`AP6.71`, `AP6.72`). The appointments (`AP6.73`–`AP6.76`),
      2026-12-07: unit, live, and 24 golden cases pass (recorded from the image
      of audit `W-09`). The immunizations (`AP6.77`, `AP6.78`), 2026-12-07: 8
      golden cases. The drugs (`AP6.79`, `AP6.80`),
      2026-12-07: 8 golden cases. The prescriptions (`AP6.81`–`AP6.84`),
      2026-12-07: unit and 36 golden cases. The procedures (`AP6.85`, `AP6.86`),
      2026-12-07: a live test and 9 golden cases. The insurance
      companies (`AP6.87`–`AP6.91`), 2026-12-07: unit and 52 golden cases.
      The documents (`AP6.92`–`AP6.97`), 2026-12-07: unit, live, and 38
      golden cases. The patient employers (`AP6.98`–`AP6.101`), 2026-12-07:
      unit and 44 golden cases. The patient insurance policies (`AP6.102`–
      `AP6.108`), 2026-12-07: 72 golden cases. The charge reopening
      (`AP6.109`–`AP6.112`), 2026-12-07: unit, live, and 26 golden cases.
      Patient messages and transactions (`AP6.113`–`AP6.118`), 2026-12-07:
      live and 36 golden cases. The background services (`AP6.119`–
      `AP6.123`), 2026-12-07: unit, live, and 25 golden cases. All 100
      routes are served, each with a golden case. The `api_log` row of each standard API
      request (`AU5.16`–`AU5.20`), 2026-12-07: unit and live tests. The same for the
      authorization server's requests, secrets removed (`AU5.21`–`AU5.23`),
      2026-12-07. The email loop obeys the
      `Email_Service` row (`AC4.65`), 2026-12-07, live test.
      Owed: the work of the `phimail`, `MedEx`, `X12_SFTP`,
      `X12_SFTP_Receive` and `UUID_Service` services (`AP6.123`); the FHIR Task of a referral (`AP6.118`); CouchDB document
      storage; the importer's verifier digesting encrypted files
      (`MG3.14`); document thumbnails; one content type for an empty `404`
      (some routes send `application/json` for `W0.42`, others OpenEMR's
      `text/html`). Owed: a live test of
      `codes::lookup_description` against a populated code set; the FHIR uuid mappings of a new patient
      (`AP6.48`, with the FHIR API); an import must set each identity
      sequence past the largest imported id, as MySQL's `AUTO_INCREMENT`
      continues from it
      (facility, practitioner, user, list); golden cases with a PHP token
      (password grant on in `golden/configure.sh`).

### From the audit of 2026-12-22

The findings fixed on 2026-12-23 are `W-12`, `W-13` and `W-16` in
[`spec/audit.md`](spec/audit.md). Still to do (`W-14`):

- [x] **Limit a search's work by `_count`** (M, audit A-14). Done 2026-12-23:
      an Encounter page reads no more than it takes to fill it, rows are no
      longer compared pairwise, one Observation by id reads only its own
      record, and a care plan only its patient's goals. Live tests
      `fhir_encounters_are_limited`, `fhir_observation_entries_are_limited`.
- [x] **Several ids in `_id`** (S, audit A-18) for `Goal` and `CarePlan`.
      Done 2026-12-23, live test `fhir_goals_are_limited`. `MedicationRequest`
      stays: OpenEMR refuses several ids without a patient
      (`PrescriptionService::getAll`).
- [ ] **Raise test coverage to 99%** (L): Rust is at 95.75%
      (`loop-2027-01-01`, 2027-01-02; `main` 95.19%, 2026-12-30), the web app's unit tests at 25.66% (audit A-16), which
      leaves out the pages, tested in a browser (`openemr-web/e2e`). Measured
      without MySQL and PHP the importer reads far lower than it is.
- [x] **Mutation tests and coverage in CI; Dependabot** (S, audit A-17).
      Written 2026-12-23 (`.github/workflows/quality.yml`, weekly, and
      `.github/dependabot.yml`). First run 2026-12-24: coverage passed;
      the runner of the mutation tests was lost after 72 minutes, probably
      for want of memory, so they now have a limit, run in four parts, and
      fail for a fault that `scripts/mutants-accepted.txt` does not list.
      All four parts passed the same day. Dependabot has run. The mutation tests,
      run by hand that day, missed 97 of 375 faults in `openemr-core` and 56
      of 351 in `openemr-auth`; after new tests, 9 and 15. Of those 24, 19
      change no answer and 5 are in random values the tests cannot judge.
- [x] **Live tests that leave no rows** (S). Done 2026-12-23: the `oauth`
      tests' harness takes away what a test wrote, so they pass again and
      again on one database, and so do the `openemr-db` tests after them. A
      test that panics still leaves its rows.
- [x] **`parity-matrix.md`** (M). Done 2026-12-23:
      `spec/parity-matrix.md`, checked against the specifications by
      `the_parity_matrix_has_every_area`.
- [x] **Name a test for each requirement** (M). The matrix counts those
      that no test or line of evidence names. OAuth 2 done 2026-12-24, with
      new tests, but for `AC4.170`, which is not built; three requirements
      the code did not hold to came to light (`AC4.80`, `AC4.147`,
      `AC4.161`). API requests, values, generation, types and
      configuration done the same day, with one more (`AU5.21`), and
      the two APIs' first rules. The web app's rules done the same day:
      the focus was lost when a button went away or was disabled
      (`UI8.3`), an encounter's notes waited for its vitals (`UI8.5`), and
      31 screens of OpenEMR's menus were not in the inventory (`UI8.1`).
- [ ] **Decide (maintainer): custom columns, paging with `_revinclude`, and
      the language of translated pages** (S). The options are in `W-15`.

## P2 — FHIR, clinical UI, billing

- [ ] **Decide (maintainer): follow OpenEMR's fixes made after 8.6.0** (S).
      Ported 2027-01-02, as hardening: the `jwks_uri` address rules
      (`AC4.85`, upstream `29eb7799`); a client assertion's `client_id`,
      expiry, key choice and key-set size (`AC4.115`, `AC4.117`; `138abcc9`,
      `8a2fcee8`, `22026fc7`, `fd28fb35`, `9f01ce47`). Not ported:
      (1) `bb3f5cfe`, a token request already in flight can save tokens
      after all of a client's tokens are revoked; it needs a column and
      care with the order of locks. Suggested: port it. (2) `e14bf18e`, an
      appointment's end is its start and its length, so one past midnight no
      longer ends before it starts. Suggested: follow. (3) `52e54e4f`, a
      prescription's dispense quantity is in the drug's form (30 tablet),
      not the dose's unit (30 mg). Suggested: follow. (2) and (3) change
      answers that the golden cases compare with 8.6.0. Only commits that
      looked to bear on what is built were read; 890 follow `72d558ee`.

- [~] **`spec/fhir/`** (L). The 136 routes and 35 resource types, US Core
      3.1.0 profiles, search parameters, and `uuid_registry` identifiers.
      2026-12-07: the route table and access rules (`FH7.1`–`FH7.5`), read
      from the source. The request checks (`FH7.6`–`FH7.11`), built and
      compared with OpenEMR, 2026-12-07. `GET /fhir/Patient/:uuid`
      (`FH7.12`–`FH7.16`), 2026-12-07: unit and 9 golden cases.
      `GET /fhir/Patient` (`FH7.17`–`FH7.22`), 2026-12-07: unit, live, and 32
      golden cases. The SMART configuration and `CapabilityStatement`
      (`FH7.23`–`FH7.25`), 2026-12-07. `_lastUpdated` (`FH7.312`),
      2026-12-21: unit, live, and 12 golden cases; on twenty-eight more
      searches (`FH7.313`, `FH7.315`, `FH7.316`), 2026-12-21: 64 golden
      cases and a live test of care plan lines; on `Questionnaire` and
      `QuestionnaireResponse` as OpenEMR (`FH7.314`): 4 golden cases. On `Observation` (`FH7.317`), 2026-12-21: 6 golden cases;
      probing it showed OpenEMR answers a pack-years observation with no
      count (`FH7.71`) and stores its averages (`FH7.157`). `_sort` (`FH7.318`), 2026-12-21: 10
      golden cases and unit tests. `email`, `phone`, `telecom` and the address parameters
      (`FH7.319`), 2026-12-21: 18 golden cases. `active` and
      `generalPractitioner` (`FH7.320`), 2026-12-21: 7 golden cases. `:missing` (`FH7.321`), 2026-12-21: 14 golden
      cases. The practitioner and person telecom and address searches
      (`FH7.322`), the organization ones (`FH7.323`, each kind passing over a
      parameter its service lacks, as OpenEMR does) and the location address
      searches (`FH7.324`), 2026-12-22: 64 golden cases; the capability
      statement names every parameter built, checked by a live test
      (`FH7.25`). Task `authored-on` and response `authored` (`FH7.325`),
      2026-12-22: 18 golden cases. Goal `target-date` and `description`
      (`FH7.326`), 2026-12-22: 17 golden cases. DiagnosticReport `code`
      (`FH7.327`), 2026-12-22: 16 golden cases. DocumentReference `type` for notes
      (`FH7.328`), 2026-12-22: 12 golden cases. Observation `code` without a
      category, and a search naming nothing (`FH7.329`), 2026-12-22: 12 golden
      cases. Specimen `identifier`, `accession`, `type`, `collected` and
      `status` (`FH7.330`), 2026-12-22: 17 golden cases. Coverage `payor` and
      `type` (`FH7.331`), 2026-12-22: 11 golden cases; the capability statement
      had named `ServiceRequest`, `Coverage` `status` and `MedicationDispense`
      parameters that were not built and found nothing: no longer, and the
      service request ones answer `501` as `FH7.125` says. Decide (maintainer): a `type`
      that is not a note type goes, in OpenEMR, to
      `FhirPatientDocumentReferenceService`, which declares `type` a date
      parameter on the text of the document's category codes: `type=x` is a
      `400` asking for a date, `type=ge2020` finds nearly every filed document
      (the code text sorts after `2020`), and no code finds anything. Options:
      (a) emulate it, the date compared with the code text; (b) match the
      category codes as a token, as FHIR defines `type`, a documented
      difference; (c) keep `501`. Suggested: (b), or (c) until it is decided.
      OpenEMR's allergy search has no order (`FH7.47`). Owed: other
      modifiers of the patient tokens and dates (`FH7.22`). Decided
      2027-01-01: the searches OpenEMR answers wrongly are answered as FHIR
      means them, documented differences: `Condition` `code`,
      `clinical-status`, `verification-status`, `onset-date` and
      `encounter` (`FH7.349`), `ServiceRequest` `category`, `code`,
      `status`, `intent` and `authored` (`FH7.350`), and `Goal`
      `lifecycle-status` (`FH7.352`), 2027-01-01.       A number or date the database does not take, in the standard API, was a
      "Server Error"; decided 2027-01-01, it is `422` (`AP6.144`). The ids in
      paths followed (2027-01-01, 5,792 requests over 181 route shapes): only
      errors copied from OpenEMR. The 12 fuzz targets then ran for 15 minutes each
      (2027-01-01, 65 million inputs) with no crash. Mutation tests of
      what that day added (2027-01-02): the faults the full test suite
      missed got new tests; where only the database can judge, the live tests
      do. The weekly quality run, by hand, passed on `14f8765`
      ([run](https://github.com/openemr-rust/openemr-rust/actions/runs/53234937047)):
      95.37% of lines covered, so the floor is now 95.
