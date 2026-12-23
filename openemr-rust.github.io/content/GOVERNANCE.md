# Governance

Who decides, on what basis, and where the decision is written down.

## Decision rights

One maintainer, the owner of the `openemr-rust` organisation on GitHub,
decides. There is no board, no steering committee, no voting, and no legal
entity, and this file does not pretend otherwise.

This project is independent of the OpenEMR project and the OpenEMR
Foundation. It is not affiliated with, endorsed by, or supported by either.
How it may use the name "OpenEMR" is an open decision (`plan.md`, decision
2; `TRADEMARKS.md` when made).

## The specification governs

- A requirement is written before the code that implements it lands
  (`W0.5`).
- A README, rustdoc comment, `CLAUDE.md`, `AGENTS.md`, `plan.md`,
  `tasks.md`, or commit message is descriptive. Where one disagrees with
  a specification, the specification governs and the other file has a
  defect (`W0.2`).
- PHP OpenEMR 8.6.0 is the reference for behaviour. A deliberate
  difference is written in the requirement as "Differs from OpenEMR", with
  the reason; the golden-response harness lists each one it sees
  (`openemr-server/tests/golden/`).
- Identifiers are permanent: never renumbered, never reused (`W0.6`).

## Where each kind of decision is recorded

| Decision | Recorded in |
| --- | --- |
| What the software must do | a numbered requirement in [`spec/`](spec/index.md) |
| A change to a requirement | the requirement, and a dated row in the change history of `spec/index.md` |
| A known gap, defect, or divergence | [`spec/audit.md`](spec/audit.md), with evidence (`W0.4`) |
| A conformance level | its evidence, per `W0.12` and `W0.13` |
| An open question for the maintainer | `tasks.md` ("Decide …") or the audit register |
| What is next | [`tasks.md`](tasks.md) |

A decision that exists only in an issue comment, a chat, or a tool session
is not a decision this project has made.

## How disagreement is settled

By evidence, in this order: run it (a failing test or a recorded response
from PHP OpenEMR outranks an opinion); cite it (a requirement, an RFC, or
OpenEMR's source); then the maintainer decides and writes the decision
down where the table above says.

## Changing this file

By pull request, like everything else.
