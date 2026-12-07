# Faster test automation

**First, optimize `pkcs5` in Cargo’s test profile and cache a pinned SQLx CLI in CI.** Both address work on the Rust job’s critical path. The profile change cut median local test execution for the OAuth binary from 70.80 s to 30.21 s (57%). The CLI install alone occupied 55 s in the hosted run for this checkout. Keep the real key operations, database migrations, golden replay and SQLx query check.

## Where the time goes

GitHub Actions ran these jobs concurrently. Durations below are elapsed job or step times obtained from `gh run view <id> --json jobs`. The second run is a different commit and illustrates timing variability. Its Rust job passed and its dependency job failed. [Audited commit, run 47781179738](https://github.com/openemr-rust/openemr-rust/actions/runs/47781179738) · [Later run 47798375184](https://github.com/openemr-rust/openemr-rust/actions/runs/47798375184)

| Job or step | Audited commit `8f93dcb` | Later commit `3381349` |
| --- | ---: | ---: |
| **Rust job** | **7m41s** | **5m17s** |
| ↳ Clippy | 68 s | 44 s |
| ↳ Default workspace tests, including build | 120 s | 79 s |
| ↳ Ignored workspace tests | 141 s | 85 s |
| ↳ Install SQLx CLI | 55 s | 38 s |
| ↳ Check SQLx query metadata | 25 s | 17 s |
| **Browser job** | **3m03s** | **3m14s** |
| ↳ Build Rust server | 83 s | 72 s |
| ↳ Install Chromium and OS dependencies | 21 s | 37 s |
| ↳ Build static site and run Playwright | 37 s | 30 s |
| **Web checks job** | **26 s** | **32 s** |
| **Dependency policy job** | **57 s** | **52 s** |

## 1. Compile the expensive key-handling dependency with optimization

The matching CI log reports **110.58 s for the OAuth binary** within the 141 s ignored-test step. Its live fixture creates a fresh site directory, and a missing key makes the application generate and load an encrypted RSA key pair. Multiple tests exercise that path. The manifest already enables optimization for five password-hashing packages. A test-only override for `pkcs5` applies the same idea to encrypted key handling. [CI log](https://github.com/openemr-rust/openemr-rust/actions/runs/47781179738) · [OAuth fixture](../../../openemr-server/tests/oauth.rs) · [Key creation](../../../openemr-db/src/oauth_keys.rs) · [Existing profiles](../../../Cargo.toml)

Add this override to the root manifest for the trial.

```toml
[profile.test.package.pkcs5]
opt-level = 3
```

To repeat the trial, set `OPENEMR_TEST_DATABASE_URL` to a disposable, migrated PostgreSQL 19 database. Run each command on the same machine. Cargo reports compilation and test execution separately.

```sh
cargo test --locked -p openemr-server --test oauth -- --ignored --test-threads=1
cargo test --locked -p openemr-server --test oauth \
  --config profile.test.package.pkcs5.opt-level=3 -- --ignored --test-threads=1
```

| Local OAuth binary, Rust 1.100.1 | Run 1 | Run 2 | Run 3 | Median |
| --- | ---: | ---: | ---: | ---: |
| Existing profile | 73.96 s | 70.80 s | 67.13 s | **70.80 s** |
| Only `pkcs5` optimized | 31.72 s | 26.03 s | 30.21 s | **30.21 s** |

These are harness times. The first baseline came from the serial workspace run. The remaining measurements ran the OAuth binary on its own against the same disposable PostgreSQL database, alternating settings for the last four runs. The first profile switch took a further 14.56 s to rebuild affected crates. All 19 tests reported success each time, including golden replay. The manual oracle recorder returns early unless explicitly enabled. Measure the full Rust job on both a clean runner and a cache hit before adopting it.

## 2. Remove repeated SQLx CLI builds

The Rust job installs `sqlx-cli --version ^0.9` from source immediately before `cargo sqlx prepare --check`. Pin an exact compatible CLI version, install under a dedicated prefix, and cache its executables by runner OS, architecture, Rust toolchain, CLI version and Cargo features. Install on a miss and verify the restored CLI version on a hit. Continue running the live metadata check in `openemr-db` on every applicable change. The 38–55 s install is the upper bound on savings per hit, before cache overhead. [Workflow](../../../.github/workflows/ci.yml) · [Audited run](https://github.com/openemr-rust/openemr-rust/actions/runs/47781179738)

## 3. Reuse compiled dependencies across runs

The Rust and browser jobs start on separate runners. Both compile the server’s dependency graph, and the workflow configures a pnpm store cache but no Rust build cache. Trial a dependency-artifact or compiler cache for each Rust build. Include the lockfile, toolchain, target, build flags and profile configuration in the key. Keep the SQLx offline inputs and embedded migrations in Cargo’s normal invalidation path. Compare cache transfer time and artifact size with time saved on a repeat commit and on a one-file Rust edit. A whole local `target/` tree includes many stale builds and gives a poor estimate of a CI cache’s value. [Workflow](../../../.github/workflows/ci.yml) · [Toolchain pin](../../../rust-toolchain.toml)

Keep the browser job independent while testing caching. Its server build consumed 83 s, but the entire browser job finished over four minutes before Rust on the audited run. Making it wait for the full Rust job to publish a server artifact could extend the critical path. Measure both elapsed time and aggregate runner minutes if trying a dedicated producer job. [Audited run](https://github.com/openemr-rust/openemr-rust/actions/runs/47781179738)

## 4. Use Node for the current web unit tests

All six Vitest files passed in the Node environment with **30/30 tests**. Three alternating local runs per environment gave the following process wall times, including Vitest startup. The medians were 1.07 s with jsdom and 0.67 s with Node. This saves about 0.4 s per local run and is a lower priority for overall CI latency. Set Node as the default for these tests and select jsdom at file level for tests that need a DOM. Keep Playwright and axe on Chromium. [Vitest configuration](../../../openemr-web/vite.config.ts) · [Unit tests](../../../openemr-web/src/lib) · [Browser configuration](../../../openemr-web/playwright.config.ts)

| Vitest environment | Run 1 | Run 2 | Run 3 |
| --- | ---: | ---: | ---: |
| jsdom | 1.60 s | 1.07 s | 0.91 s |
| node | 1.12 s | 0.67 s | 0.58 s |

Recheck from `openemr-web` with `pnpm exec vitest run --environment jsdom` and `pnpm exec vitest run --environment node`. The measurements used the installed Vitest binary directly and excluded the package script’s SvelteKit sync.

## 5. Isolate fixtures before adding test workers

The OAuth tests hold a process-wide mutex while changing site globals and keys. The golden replay executes 628 manifest entries with ordered writes and reads. The full import fixture drops tables in its configured source database. Playwright uses one worker, a fixed user ID and cleanup that removes shared keys. Extra workers sharing those resources could delete each other’s fixtures and make a faster run unreliable. [OAuth harness](../../../openemr-server/tests/oauth.rs) · [Import test](../../../openemr-migrate/tests/fixture_import.rs) · [Browser fixture](../../../openemr-web/e2e/database.ts)

If live tests remain the slowest step after the first two changes, measure the import and OAuth groups separately. The full import fixture took 14.86 s locally. Trial running it alongside the server tests with its own MariaDB and PostgreSQL databases. Give each OAuth worker its own migrated database and site directory before relaxing the mutex. Preserve ordering within dependent golden scenarios, and make the replay fail if a listed recording is missing. Compare executed cases and post-test database state as well as elapsed time. [Import and replay findings](2026-12-07.md)

## How to decide

Trial the test profile and CLI cache separately on the same source revision. Record at least three comparable runs, cache hit/miss, Rust job wall time, ignored-test duration, and time until all required jobs finish. Also record cache transfer and runner minutes. Keep the improvement that reduces elapsed time across repeated runs with the same tests, golden cases and SQLx metadata checks passing. The hosted timings above are baselines. The experiments changed local command options only.
