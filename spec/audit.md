# Audit register — repository

Known divergences between the specification, the documentation, the code,
and PHP OpenEMR (`W0.4`). A finding is never deleted; a closed one says how
and when.

| Id | Status | Finding | Evidence | Resolution |
| --- | --- | --- | --- | --- |
| W-01 | open | Axa 0.24.2 installs `ring` as the process rustls provider (`axa::tls::install_provider`), and `axa-postgres-sqlx` 0.2.1 builds sqlx with `tls-rustls-ring-webpki`. `ring` has no post-quantum key exchange, against plan decision 7 and `W0.28`. | `axa-0.24.2/src/tls.rs`; `axa-postgres-sqlx-0.2.1/Cargo.toml` | Recorded as an exception in the [crypto inventory](crypto-inventory.md) (`OS1.7`). Close when Axa offers an `aws-lc-rs` provider and this project uses it. |
| W-02 | closed 2026-12-05 | Axa's production check accepts `sslmode=require` and `verify-ca`, which do not verify the server's host name. | `axa-0.24.2/src/config.rs`, `sslmode` check | `OS1.4`: `openemr_db::check_transport` refuses anything but one `sslmode=verify-full` in production. |
| W-03 | open | The CI workflow (`.github/workflows/ci.yml`) has never run: the repository has no remote. | `git remote -v` is empty | Close with the URL of a green run (`W0.35`). |
