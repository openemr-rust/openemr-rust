# Cryptography inventory

Every cryptographic dependency in `Cargo.lock` (`W0.28`). Derived
2026-12-05 from `Cargo.lock` and `cargo tree`, brought up to date
2026-12-24. `openemr-schema/tests/repository.rs` fails when a crypto crate
in `Cargo.lock` is missing here, or a crate here is gone from it.

| Crate | Pulled in by | Use | Status |
| --- | --- | --- | --- |
| `rustls-webpki` | `rustls` | certificate chain and host name verification | allowed |
| `rustls`, `tokio-rustls` | `axa`, `sqlx-core`, `lettre` | TLS, including SMTP TLS and STARTTLS for the email queue (`AC4.65`) | allowed |
| `aws-lc-rs`, `aws-lc-sys` | `rustls` (`aws_lc_rs` feature, from `axa`, `lettre` and `openemr-server`; `tls-rustls-aws-lc-rs`, from `axa-postgres-sqlx` and `openemr-migrate`) | rustls crypto provider for every TLS connection, with the hybrid post-quantum key exchange `X25519MLKEM768` (`OS1.7`); AWS-LC, a C library, built from source | allowed |
| `ring` | an optional dependency of `rustls-webpki` | in the lock file, not built: that feature is off, and `deny.toml` refuses a build that has it | not used (audit `W-01`, closed) |
| `webpki-roots` | `sqlx-core`, `lettre` | trust roots for database and SMTP TLS | allowed |
| `sha2`, `hmac`, `hkdf`, `digest`, `subtle` | `sqlx-postgres` | SCRAM-SHA-256 authentication | allowed |
| `sha1`, `sha2`, `digest` | `sqlx-mysql`, via `openemr-migrate` | the importer's source connection: `mysql_native_password` (SHA-1) and `caching_sha2_password` (SHA-256) scrambles; built without `mysql-rsa`, so `caching_sha2_password` needs TLS (`MG3`) | allowed |
| `sha1`, `sha3` | `openemr-migrate` | the verifier's document digests as OpenEMR stores them: SHA-1 hex for a hash under 50 characters, otherwise SHA3-512 (`MG3.14`); integrity against the stored value, not a secret | allowed |
| `sha3` | `openemr-server` | the SHA3-512 digest a new document stores, as OpenEMR does (`AP6.95`); integrity, not a secret | allowed |
| `sha2` | `openemr-migrate` | the verifier's SHA-256 row hashes, summed per table (`MG3.16`); a comparison of the copy with its source, not a secret | allowed |
| `md-5` | `sqlx-postgres` | the legacy `md5` password method | allowed; servers SHOULD require SCRAM |
| `rand`, `getrandom` | `sqlx-postgres` | SCRAM nonce | allowed |

| `bcrypt`, `blowfish` | `openemr-auth` | bcrypt password hashes (`AC4.20`–`AC4.24`) | allowed |
| `argon2`, `blake2` | `openemr-auth` | Argon2i and Argon2id password hashes | allowed |
| `sha-crypt`, `sha2` | `openemr-auth` | SHA-512 crypt password hashes (OpenEMR `SHA512HASH`) | allowed |
| `sha3`, `keccak` | `openemr-db` | SHA3-512 audit log and API log checksums (`AU5.3`, `AU5.7`, `AU5.8`); integrity against OpenEMR's tamper report, not a secret | allowed |
| `password-hash`, `phc`, `mcf`, `base64ct`, `ctutils`, `cmov` | `argon2`, `sha-crypt` | hash string formats; constant-time comparison | allowed |
| `getrandom` | `openemr-auth`, `openemr-db`, `bcrypt` | salts, IVs, and new site keys (`AC4.61`) from the operating system | allowed |
| `cookie` (`signed`, `private`), `aes-gcm` 0.10 and 0.11, `aes`, `ghash`, `polyval`, `hmac`, `sha2` | `axum_session` via `axa-web-session` | signed session cookies and AES-GCM encryption of session data at rest (`AC4.42`) | allowed; two `aes-gcm` versions recorded, to drop when `axum_session` aligns |
| `aes` 0.9, `cbc`, `cipher`, `block-padding`, `inout`, `hmac`, `sha2` | `openemr-auth` | OpenEMR `CryptoGen` values: AES-256-CBC with HMAC-SHA-384 (HMAC-SHA-256 for versions 2 and 3) (`AC4.56`) | allowed |
| `sha1`, `hmac` | `openemr-auth`, `openemr-db` (`sha1` only) | TOTP codes: RFC 6238 HMAC-SHA-1, as the authenticator apps and OpenEMR use (`AC4.58`); recomputing legacy SHA-1 audit checksums in the tamper report (`AU5.8`) | allowed; SHA-1 here is HMAC, which RFC 6238 fixes, not a collision-resistant hash |
| `p256`, `ecdsa`, `elliptic-curve`, `primefield`, `primeorder`, `sha2` | `openemr-auth` | U2F security key signatures: ECDSA P-256 with SHA-256, verification only (`AC4.67`) | allowed |
| `crypto-bigint`, `ff`, `group`, `sec1`, `der`, `spki`, `signature`, `rfc6979`, `hybrid-array` | `p256`, `ecdsa`, `elliptic-curve`, `digest` | elliptic-curve arithmetic, key and signature encodings for U2F verification (`AC4.67`); `rfc6979` is deterministic signing, built but unused here | allowed |
| `aead`, `ctr`, `universal-hash`, `crypto-common` | `aes-gcm` 0.10 and 0.11, `cipher`, `digest` | the AEAD interface, CTR mode inside AES-GCM, and the RustCrypto common traits | allowed |
| `rand` 0.8, 0.10, `rand_core`, `chacha20` | `cookie` (0.8), `axum_session` and `sqlx-postgres` (0.10) | random session ids and SCRAM nonces; `chacha20` is `rand` 0.10's generator, seeded from the operating system | allowed |
| `rand` 0.9, `rand_chacha` | an optional dependency of `rust_decimal` | in the lock file, not built: that feature is off | allowed |
| `rsa` 0.10, `pkcs1`, `pkcs8`, `spki`, `der`, `crypto-bigint`, `sha2`, `signature` | `openemr-auth` | the OAuth 2 server's RSA keys (`AC4.146`): 2048-bit generation, RS256 signing of tokens, RS256 and RS384 verification (`private_key_jwt`, `AC4.116`); RSASSA-PKCS1-v1_5 signatures only, never PKCS#1 v1.5 encryption | allowed; 0.10 is the release patched for RUSTSEC-2023-0071 (Marvin, timing) |
| `pkcs5`, `pbkdf2`, `hmac`, `sha2`, `aes` 0.9, `cbc`, `scrypt`, `salsa20` | `rsa` (`pkcs5` feature), via `openemr-auth` | the private key file as OpenEMR writes and reads it: PBES2 with PBKDF2-HMAC-SHA-256 and AES-256-CBC (`AC4.146`); `scrypt` and `salsa20` are PBES2's other key derivation, built but never chosen here | allowed |
| `pbkdf2`, `hkdf`, `hmac`, `sha2`, `aes` 0.9, `cbc` | `openemr-auth` | OpenEMR `PasswordBasedCrypto`: PBKDF2-HMAC-SHA-384 and HKDF-SHA-384 keys, AES-256-CBC with HMAC-SHA-384 (`AC4.68`), for TOTP secrets the installer wrote under a password hash (`AC4.69`) | allowed |
| `zeroize` | `bcrypt` | clears intermediate state | allowed |

`crc` is in the lock file too, but it is a checksum, not cryptography.
