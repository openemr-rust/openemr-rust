# AGENTS.md

Guidance for anyone, human or agent, working in this repository.

**Not normative.** The specifications decide what must be true; where this
file disagrees with one, this file has a defect (`W0.2`). Start at
[`spec/index.md`](spec/index.md).

## What this is

A rewrite of OpenEMR 8.6.0 in Rust: axum and Axa, sqlx, PostgreSQL 19, and
a SvelteKit 3 / Svelte 5 / Lily Design System web app.
`GPL-3.0-or-later`. Research work in progress; not certified, not in
production use (`W0.13`).

## Layout

One Cargo workspace (`W0.14`):

| Crate | Role |
| --- | --- |
| `openemr-core` | domain types and rules, no I/O |
| `openemr-auth` | password hashing compatible with OpenEMR's `AuthHash` |
| `openemr-db` | PostgreSQL access: connection checks, migrations, repositories (sqlx, checked against `openemr-db/.sqlx/`) |
| `openemr-schema` | generates the PostgreSQL DDL from OpenEMR's `database.sql`; repository checks |
| `openemr-migrate` | copies an OpenEMR MySQL database into PostgreSQL and verifies the copy |
| `openemr-server` | the axum/Axa service: API, OAuth 2, sessions |
| `openemr-web` | the SvelteKit app (pnpm) |

Also: `spec/` (normative), `plan.md` (decisions), `tasks.md`
(backlog), `golden/` (PHP OpenEMR in containers, the oracle).

## How to work

1. Read the requirement first. If there is none, write it, with its
   source in OpenEMR, before the code (`W0.5`). A changed requirement
   gets a row in the change history of `spec/index.md`.
2. Check OpenEMR's source for the behaviour; where it is uncertain, record
   a golden case (`openemr-server/tests/golden/`) rather than guess.
3. A deliberate difference from OpenEMR says "Differs from OpenEMR" in the
   requirement, with the reason.
4. Tests cite requirement ids. A live test leaves the database clean.
5. Run every check (`CONTRIBUTING.md`) before saying a change is done.
6. Write what you could not finish in `tasks.md` or `spec/audit.md`
   (`W0.4`).

## Rules that are easy to break

- Never claim more than is verified (`W0.3`); a claim about CI cites a
  run (`W0.35`).
- No patient data anywhere (`W0.30`).
- Errors are RFC 9457 problem documents (`W0.18`), except where `W-06`
  is pending.
- After changing a query, in `openemr-db`:
  `DATABASE_URL=… cargo sqlx prepare -- --all-targets` (without
  `--all-targets` the tests' queries leave the cache).
- Do not add `ring` or another cryptographic crate without updating
  `spec/crypto-inventory.md` (`W0.28`).
