# Security policy

**This software is research work in progress. It is not certified, not
audited, and not in production use anywhere (`W0.13`). Do not deploy it
with real patient data.**

## Reporting a vulnerability

Do not open a public issue with the details of a vulnerability.

Private vulnerability reporting is **not yet enabled** on
<https://github.com/openemr-rust/openemr-rust>. Until it is, open a public
issue that says only that you have a security report and asks for a private
channel, or message the maintainer directly from their GitHub profile.

A vulnerability in PHP OpenEMR itself belongs to the OpenEMR project, not
here: see <https://github.com/openemr/openemr/security>. If the same flaw
exists in both, report it to OpenEMR first.

### Never send patient data

A reproduction MUST be synthetic (`W0.30`). If a real record triggered
the problem, rebuild it with invented values. A report containing real
patient data will be deleted, not filed, and you will be asked for a
synthetic one.

### What to include

The commit, what you did, what you expected, what happened, and why you
think it is a security problem. A failing test is the best form.

## What to expect

One person maintains this project, so these are commitments one person can
keep:

| Stage | Commitment |
| --- | --- |
| Acknowledgement | within 5 working days |
| Assessment: is it a vulnerability, and how severe | within 14 days of acknowledgement |
| A fix, or a stated reason there will not be one | agreed with you, by severity |
| No acknowledgement within 14 days | you are released from coordinated disclosure |

## Supported versions

The crates on crates.io are early releases of research work (0.1.x). Only
the latest is supported, and fixes land on `main` first.

## Where the security posture is written down

- [`spec/index.md`](spec/index.md): the repository rules, including
  cryptography (`W0.28`, `W0.29`) and patient data (`W0.30`).
- [`spec/access/`](spec/access/index.md): authentication, ACL, sessions,
  MFA, OAuth 2 (`AC4`).
- [`spec/crypto-inventory.md`](spec/crypto-inventory.md): every
  cryptographic crate in the lock file.
- [`spec/audit.md`](spec/audit.md): known divergences, with evidence.
