# Contributing

Thank you for looking. Read this first: the rules are written down and
checked by CI, and they are not negotiated per patch.

**Status:** research work in progress. Not certified, not in production
use (`W0.13`).

## What helps most

1. **Golden cases.** A request to PHP OpenEMR 8.6.0 whose answer this
   server gets wrong, added to `openemr-server/tests/golden/` (see its
   README). A recorded difference is worth more than a described one.
2. **Specification review.** Read a file under [`spec/`](spec/index.md)
   against OpenEMR's source and say where it is wrong or silent.
3. **The backlog.** [`tasks.md`](tasks.md), in order.

## The rules a change is held to

1. **Specification first** (`W0.5`). The requirement is written before
   the code lands, with a row in the change history of `spec/index.md`
   when an existing requirement changes.
2. **Never claim more than is verified** (`W0.3`, `W0.13`).
3. **A gap not written down reads as a pass** (`W0.4`). What you find and
   cannot fix goes in [`spec/audit.md`](spec/audit.md) with evidence.
4. **No patient data** in code, tests, fixtures, logs, or issues
   (`W0.30`). Test data is synthetic and marked so.
5. **Licensing.** Contributions are under `GPL-3.0-or-later` (`W0.36`);
   every dependency passes `cargo deny check` (`W0.37`). Do not paste
   code you may not license that way.

## The checks

CI runs these; run them before you push (see [`README.md`](README.md) for
the database):

```sh
cargo fmt --all --check
RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets
cargo doc --workspace --no-deps
cargo test --workspace
OPENEMR_TEST_TLS_DIR=… OPENEMR_TEST_TLS_PORT=… OPENEMR_TEST_DATABASE_URL=… OPENEMR_TEST_MYSQL_URL=… cargo test --workspace -- --ignored --skip golden_record --skip write_a_pair_for_php
(cd openemr-db && DATABASE_URL=… cargo sqlx prepare --check -- --all-targets)
cargo deny check
shellcheck --severity=warning examples/*.sh scripts/*.sh containers/*/*.sh golden/*.sh
scripts/container-build.sh --target all --block-docker-google
scripts/container-build.sh --target mariadb --block-docker-google
scripts/container-test-mariadb.sh
scripts/container-verify.sh --target full
scripts/container-test-compose.sh
python3 scripts/container-test-release.py
python3 scripts/test-package-manifests.py
OPENEMR_TEST_DATABASE_URL=… scripts/try-examples.sh   # after cargo build -p openemr-server
(cd fuzz && for t in $(cargo fuzz list); do cargo fuzz run "$t" -- -max_total_time=30; done)
(cd openemr-web && pnpm run check && pnpm run test && pnpm run build)
(cd openemr-web && OPENEMR_TEST_DATABASE_URL=… pnpm run test:e2e)
(cd openemr-rust.github.io && pnpm run sync && pnpm run test && pnpm run build && pnpm run test:a11y)
```

CI runs the live tests in parallel, as above, so two that share rows
can interfere with each other. Use a dedicated disposable test database.
The PostgreSQL test role needs `CREATEDB` for private databases used by
the server, key, concurrency, browser and example tests (`W0.46`).
Use `--test-threads=1` to diagnose interference.

Two fixture writers run only when explicitly selected. See the
[golden instructions](openemr-server/tests/golden/README.md) for PHP
recording. To create a synthetic key pair for the PHP round trip, set
`OPENEMR_KEY_OUT` to an empty private directory and run
`cargo test -p openemr-auth --test oauth_keys -- --ignored write_a_pair_for_php`.

A live test MUST leave the database as it found it. The importer's make
their MySQL or MariaDB source in a database of their own, so the account in
`OPENEMR_TEST_MYSQL_URL` must be allowed to create one, and on MySQL to
create a user.

Test a change to the importer's connections with the importer built alone
(`cargo test -p openemr-migrate -- --include-ignored`) on a MySQL 8 server
just started, as CI's `mysql8` job does: beside the server it borrows the
server's features, and MySQL lets an account it remembers in without TLS.

The fuzz targets in `fuzz/` (`W0.34`) need the nightly toolchain, which
`fuzz/rust-toolchain.toml` selects, and `cargo install cargo-fuzz`. A
parser of outside input gets a target there, as well as its property
tests. A crash leaves its input in `fuzz/artifacts/`; turn it into a unit
test before fixing it. `fuzz/seeds/<target>/` holds a few well-formed
inputs each target starts from (`cargo fuzz run <target> corpus/<target>
seeds/<target>`); with them a FHIR search reaches in 30 seconds what it
did not in five minutes without.

## Releasing

Only at the maintainer's request. Every crate is released together, at one
version ([`CHANGELOG.md`](CHANGELOG.md)):

1. On a local release branch from `main`, set the new version in
   `[workspace.package]` and on the `openemr-*`
   entries of `[workspace.dependencies]` in the root `Cargo.toml`, and in
   `openemr/Cargo.toml`, which does not inherit it. Move the changelog's
   Unreleased entries under the new version. When
   `cargo semver-checks --baseline-version <last>` finds a breaking change,
   the middle number goes up (0.1.3 to 0.2.0): the published crates ask for
   each other by compatible version, so a break in a patch release stops the
   earlier ones from building.
2. `SQLX_OFFLINE=true cargo publish --workspace --dry-run --allow-dirty`
   packages and builds each crate as crates.io will, in dependency order.
3. Commit the release changes. Run the checks above, allowing only the
   two version-specific manifest tests to wait for the archives. Tag
   that commit `v<version>` and push the tag so
   `.github/workflows/release.yml` builds the native archives and
   `SHA256SUMS.txt` (`OS1.13`). The release job generates and tests
   both manifests before uploading. Verify the published downloads
   against the checksums.
4. Run `scripts/update-package-manifests.sh --version <version>` to update
   `packaging/homebrew/Formula/openemr-rust.rb` (`OS1.14`) and
   `packaging/winget/manifests/o/openemr-rust/openemr-rust/<version>/`
   (`OS1.15`). Use `--release-date YYYY-MM-DD` if publication was on
   a previous UTC day. Commit the manifests, run the full checks and
   push the branch. Merge to `main` after tag and branch CI pass.
5. Run `SQLX_OFFLINE=true cargo publish --workspace` from `main`.
   If crates.io returns `429 Too Many Requests`, publish the refused
   crate alone with `-p` after the time it names. The fuzz crate is
   never published. Publish the Homebrew tap with
   `scripts/publish-homebrew.sh`.
6. Re-sync and publish the website: `cd openemr-rust.github.io && pnpm run
   sync`, merge the change, then `scripts/publish-site.sh`.

## AI-assisted contributions

Welcome, under the same rules, with the same human accountable for the
change. See [`AI_STATEMENT.md`](AI_STATEMENT.md).

## Conduct

[`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) (Contributor Covenant 3.0).
