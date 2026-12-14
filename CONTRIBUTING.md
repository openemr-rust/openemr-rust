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
OPENEMR_TEST_DATABASE_URL=… cargo test --workspace -- --ignored
(cd openemr-db && DATABASE_URL=… cargo sqlx prepare --check)
cargo deny check
shellcheck --severity=warning examples/*.sh scripts/*.sh
OPENEMR_TEST_DATABASE_URL=… scripts/try-examples.sh   # after cargo build -p openemr-server
(cd fuzz && for t in $(cargo fuzz list); do cargo fuzz run "$t" -- -max_total_time=30; done)
(cd openemr-web && pnpm run check && pnpm run test && pnpm run build)
(cd openemr-web && OPENEMR_TEST_DATABASE_URL=… pnpm run test:e2e)
(cd openemr-rust.github.io && pnpm run sync && pnpm run test && pnpm run build && pnpm run test:a11y)
```

CI runs the live tests in parallel, as above, so two that share rows
fail there even when each passes alone; such a test takes a lock, as
`openemr-server/tests/oauth.rs` does. Add `--test-threads=1` only to
find which test it is.

A live test MUST leave the database as it found it.

The fuzz targets in `fuzz/` (`W0.34`) need the nightly toolchain, which
`fuzz/rust-toolchain.toml` selects, and `cargo install cargo-fuzz`. A
parser of outside input gets a target there, as well as its property
tests. A crash leaves its input in `fuzz/artifacts/`; turn it into a unit
test before fixing it. `fuzz/seeds/<target>/` holds a few well-formed
inputs each target starts from (`cargo fuzz run <target> corpus/<target>
seeds/<target>`); with them a FHIR search reaches in 30 seconds what it
did not in five minutes without.

## AI-assisted contributions

Welcome, under the same rules, with the same human accountable for the
change. See [`AI_STATEMENT.md`](AI_STATEMENT.md).

## Conduct

[`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) (Contributor Covenant 3.0).
