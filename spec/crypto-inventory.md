# Cryptography inventory

Every cryptographic dependency in `Cargo.lock` (`W0.28`). Derived
2026-12-05 from `Cargo.lock` and `cargo tree -i ring`. Re-derive it after
every dependency change.

| Crate | Pulled in by | Use | Status |
| --- | --- | --- | --- |
| `rustls` | `axa`, `sqlx-core` | TLS | allowed |
| `ring` | `rustls` (`ring` feature, from `axa`; `tls-rustls-ring-webpki`, from `axa-postgres-sqlx`) | rustls crypto provider, installed process-wide by Axa | **exception**, audit `W-01`, `OS1.7` |
| `webpki-roots` | `sqlx-core` | trust roots for database TLS | allowed |
| `sha2`, `hmac`, `hkdf`, `digest`, `subtle` | `sqlx-postgres` | SCRAM-SHA-256 authentication | allowed |
| `md-5` | `sqlx-postgres` | the legacy `md5` password method | allowed; servers SHOULD require SCRAM |
| `rand`, `getrandom` | `sqlx-postgres` | SCRAM nonce | allowed |

`crc` is in the lock file too, but it is a checksum, not cryptography.
