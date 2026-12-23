# CLAUDE.md

Guidance for Claude Code in this repository. Read
[`AGENTS.md`](AGENTS.md); this file adds only what trips up automated
work. **Not normative** (`W0.2`): [`spec/index.md`](spec/index.md)
governs.

- Commit and push only when the maintainer asks or has given standing
  permission.
- Queries are checked offline: set `SQLX_OFFLINE=true` for builds, and
  regenerate `openemr-db/.sqlx/` after changing a query.
- Clippy runs `pedantic`, whose `too_many_lines` stops a function at 100
  lines; split a long function rather than allow the lint.
- The live tests (`#[ignore]`) need `OPENEMR_TEST_DATABASE_URL`. CI runs
  them in parallel, so tests that share rows take a lock; add
  `--test-threads=1` only to find which test fails. A panicked live test can leave rows behind;
  clean them before the next run, or later tests fail for unrelated
  reasons.
- `golden_record` needs `OPENEMR_GOLDEN_URL` and the containers in
  `golden/compose.yaml`; it does nothing without them.
- PHP OpenEMR's source is the reference. Read it (without comments, which
  are often stale) before writing a requirement, and say which file a
  requirement comes from.
- Decisions marked for the maintainer (`tasks.md` "Decide …", `W-06`,
  security-key storage) are not yours to make: write the options down and
  stop.
