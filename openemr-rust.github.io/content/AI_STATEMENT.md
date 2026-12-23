# AI statement

**Effective 2026-12-07.**

## Scope

This covers the use of AI tools in producing this repository: the Rust and
SvelteKit source, tests, specifications, CI, and documentation.

**The software ships no AI.** No model is trained, embedded, or called at
run time. AI is used to build the software, as a compiler is.

## Levels

Terms from the W3C AI Content Disclosure vocabulary: **none**,
**ai-assisted**, **ai-generated** (with human prompting and review),
**autonomous** (without meaningful human oversight).

| Activity | Level |
| --- | --- |
| Rust and SvelteKit source, CI | ai-generated |
| Tests and golden cases | ai-generated |
| Specification text in `spec/` | ai-generated |
| Documentation, including this file | ai-generated |
| Decisions recorded as the maintainer's (`tasks.md` "Decide …", `W-06`) | none |
| Committing and pushing to a development branch | autonomous: under the maintainer's standing permission (2026-12-07), without review before each push |
| Merging, publishing | none: done only when the maintainer asks |

Only committing and pushing is **autonomous**.

## Accountability

The maintainer is the author of, and accountable for, every change,
whatever tool produced it. Commits made in a Claude Code session carry a
`Co-Authored-By:` trailer naming the tool. That is disclosure, not
authorship.

## Controls

AI-produced work goes through the same gates as any other, each enforced by
a check: clippy `pedantic` with zero warnings (`W0.31`); unit and
live-database tests; the golden-response replay against PHP OpenEMR 8.6.0,
which fails on any undocumented difference; `cargo deny check`
(`W0.37`); and the repository checks in `openemr-schema/tests/repository.rs`
(cryptography inventory, audit register, spec register).

## The failure mode to watch

The characteristic failure of AI-written work is confident prose that
nothing substantiates. `W0.3` and `W0.4` exist for it, and
[`spec/audit.md`](spec/audit.md) records the cases found here (`W-05`,
`W-07`: counts in `plan.md` that did not match OpenEMR).

## Data

No patient data exists in this repository or its test fixtures, and
therefore none in any prompt (`W0.30`).

## Licensing

Generated code is held to the same originality and licensing expectations
as written code (`GPL-3.0-or-later`, `W0.36`). Much of this project
reproduces the behaviour of PHP OpenEMR, which is also GPL-3.0-or-later.

## Limitations

This is a self-declaration; no third party has reviewed it. Review depth is
one person's. The gates prove what they test, not correctness.
