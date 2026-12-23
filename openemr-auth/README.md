# openemr-auth

Credentials compatible with PHP OpenEMR's, so that a database moves between
the two in either direction:

- **Passwords** as OpenEMR's `AuthHash` handles them (bcrypt, Argon2,
  SHA-512 crypt): verify a stored hash, decide whether to rehash it, and
  hash a new one; the rules for a new password; and the sign-in decision of
  `AuthUtils::confirmUserPassword`.
- **Second factors**: TOTP codes and U2F security keys.
- **Encrypted values** in OpenEMR's `CryptoGen` and `PasswordBasedCrypto`
  formats.
- **OAuth 2 server keys**: OpenEMR's encrypted RSA signing keys, and RS256
  signatures.

Each is checked against output from OpenEMR's own PHP code (the fixtures
under `tests/`). The rules are [`spec/access`](https://github.com/openemr-rust/openemr-rust/blob/main/spec/access/index.md).

[API documentation](https://docs.rs/openemr-auth).

## Status

Part of [openemr-rust](https://github.com/openemr-rust/openemr-rust), a
rewrite of OpenEMR in Rust. Research work in progress: **not certified, not
in production use, and not for real patient data**. Not affiliated with or
endorsed by the OpenEMR project.

The workspace's crates are released together, at one version
([`CHANGELOG.md`](https://github.com/openemr-rust/openemr-rust/blob/main/CHANGELOG.md)). Their interfaces change with the
application, so depend on `openemr-auth` only at an exact version.

## License

GPL-3.0-or-later, the same license as OpenEMR.
