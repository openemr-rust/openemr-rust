# Operations

Normative. Prefix `OS1` (registered in [`../index.md`](../index.md)).
Covers the database server, the connection to it, configuration, health,
migrations, serving the user interface, and package distribution. Multi-site
layout is still open (`tasks.md`) and will be `OS1.9` onward.

## Database server

- **OS1.1** The service MUST run only on PostgreSQL 19 or later. At startup
  it MUST read `server_version_num` and refuse to start, naming the version
  it found, when that value is below `190000`.
- **OS1.6** sqlx MUST be the version Axa's `postgres-sqlx` feature depends on
  (0.9 as of Axa 0.24.2), so the build contains one sqlx.

## Configuration

- **OS1.3** Settings MUST be read from the environment through Axa's
  `Config`. The database is `DB_URL`, or `DB_URL_FILE` naming a mounted secret
  file (Axa's `Settings::secret`: refuses when both are set, or when the file
  cannot be read, without quoting any secret; `CP14.15`). Axa does not read
  `DATABASE_URL`: it warns when it is set, and in a production-like
  environment refuses to start. sqlx's build-time macros still
  use `DATABASE_URL`, which is a different, development-only setting. Axa
  refuses to start a production-like environment on an invalid setting;
  this service MUST NOT weaken that.

## Transport

- **OS1.4** In a production-like environment, the database connection
  string MUST contain exactly one `sslmode` parameter, and it MUST be
  `verify-full`. Anything else MUST stop the start with a message that
  does not quote the connection string. This is stricter than Axa, which
  accepts `require` and `verify-ca`; neither verifies the host name
  (audit `W-02`).
- **OS1.10** With `sslmode=verify-full` the service MUST reach a server
  only when the server's certificate chains to the trusted root
  (`sslrootcert`) and names the host connected to. A certificate for
  another name, one from another CA, and a server without TLS MUST each
  fail to connect. Proved live through Axa's own `connect` against a
  PostgreSQL 19 started by `scripts/tls-postgres.sh` (a throwaway CA, a
  second CA, and a certificate for `localhost` only).
- **OS1.7** Every TLS connection the server and the importer make uses the
  rustls provider `aws-lc-rs`, and `ring` is not built (`W0.28`,
  [crypto inventory](../crypto-inventory.md)). TLS 1.3 offers the hybrid
  post-quantum key exchange `X25519MLKEM768` first and the classical ones
  after it, so an older peer connects as before. PostgreSQL 19 takes the
  hybrid one only when its `ssl_groups` names it, which its default
  (`X25519:prime256v1`) does not: a deployment SHOULD set
  `ssl_groups = 'X25519MLKEM768:X25519:prime256v1'`.

## Health

- **OS1.2** The service MUST serve Axa's `/_health/live`,
  `/_health/ready`, and `/_health/startup`. `/_health/live` MUST answer
  `200` while the database is unreachable. `/_health/ready` MUST answer
  `503` while the database is unreachable.
- **OS1.12** `openemr-server health [--ready] [--port <port>]` MUST probe
  `/_health/live` (or `/_health/ready` with `--ready`) on loopback over HTTP
  using the binding's address family. With `localhost` or no binding it
  MUST support both IPv4 and IPv6, trying another address only on a
  connection failure. It MUST use `--port`, else `INTERNAL_PORT`, else
  `PORT`, else `1241`, exiting
  `0` on `2xx` and non-zero otherwise, so a container image without `curl` or
  a shell can run liveness and readiness checks (`CP14.11`, `CP14.17`). Any
  unknown argument to `openemr-server` MUST stop with usage on standard error
  and exit non-zero.

## Migrations

- **OS1.5** Schema migrations MUST be sqlx migrations embedded in the
  binary from `openemr-db/migrations/`. Each MUST apply cleanly to an empty
  database and apply again as a no-op. They run at startup outside
  production; in production only when `DB_AUTO_MIGRATE` says so (Axa's
  rule).

## User interface

- **OS1.8** When `OPENEMR_WEB_DIR` is set, `openemr-server` MUST serve the
  `openemr-web` static build from that directory (`W0.38`), inside Axa's
  middleware stack so the same security headers apply. A path that names no
  file MUST be answered with the build's `200.html`, so the single-page app
  handles its own routes, **except** under the reserved prefixes `/apis`,
  `/oauth2`, `/_health`, `/auth` (`AC4.41`), and `/audit` (`AU5.14`), which MUST answer an RFC 9457 `404`. An API
  client MUST never receive HTML for a mistyped API path. `OPENEMR_WEB_DIR`
  set but empty, naming no directory, or naming one without `200.html` MUST
  stop the start, naming the variable. Unset serves no interface.
- **OS1.11** No page of the interface may be shown inside another site's
  frame, a sign-in page above all: each file `openemr-server` serves from
  `OPENEMR_WEB_DIR` carries `X-Frame-Options: DENY` and
  `Content-Security-Policy: frame-ancestors 'none'`. Whoever serves the
  build another way (`W0.44`) MUST send them too.

## Package distribution

- **OS1.13** Tagged releases (`v<version>`, matching
  `[workspace.package].version` in `Cargo.toml`) MUST publish native release
  archives and `SHA256SUMS.txt` built from locked dependencies
  (`cargo build --release --locked`, `pnpm install --frozen-lockfile`) by
  `.github/workflows/release.yml` for `aarch64-apple-darwin`,
  `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu`,
  `aarch64-unknown-linux-gnu` (`.tar.gz` containing
  `bin/{openemr-server,openemr-first-user,openemr-migrate,openemr-schema}`,
  `share/web/` holding the `openemr-web` static build with `200.html`,
  `LICENSE`, and `README.md`), and `x86_64-pc-windows-msvc` (`.zip`
  containing `openemr-server.exe`, `openemr-first-user.exe`,
  `openemr-migrate.exe`, `openemr-schema.exe`, `share/web/`, `LICENSE`, and
  `README.md` at the archive root). Build runners MUST smoke-test native
  executables before packaging. Before writing either package format,
  `scripts/update-package-manifests.sh` MUST check that each of these five
  distinct native archives has one nonzero SHA-256 digest in the sums file
  and that the five digests are distinct. Differs from OpenEMR: PHP OpenEMR ships PHP
  source archives rather than compiled native executables.
- **OS1.14** The repository MUST keep a Homebrew formula at
  `packaging/homebrew/Formula/openemr-rust.rb`, published to the
  `openemr-rust/homebrew-tap` repository by `scripts/publish-homebrew.sh`
  for `brew install openemr-rust/tap/openemr-rust`. The formula MUST declare
  license `GPL-3.0-or-later` (`W0.36`), match the workspace version, install
  `openemr-server`, `openemr-first-user`, `openemr-migrate`, and
  `openemr-schema` into `bin` and the static UI build into `pkgshare/"web"`
  from SHA-256-pinned `OS1.13` release archives on macOS (`arm64` and
  `x86_64`) and Linux (`arm64` and `x86_64`) (and support `--HEAD` source
  builds with `SQLX_OFFLINE=true`), and define a `test do` block that
  exercises all four installed executables (including `openemr-server health`
  and `openemr-schema` DDL translation) and checks `pkgshare/"web/200.html"`.
  Differs from OpenEMR: PHP OpenEMR does not ship a Homebrew formula.
- **OS1.15** The repository MUST keep Windows Package Manager (`winget`)
  v1.28.0 multi-file manifests (`openemr-rust.openemr-rust.yaml`,
  `openemr-rust.openemr-rust.locale.en-US.yaml`, and
  `openemr-rust.openemr-rust.installer.yaml`) under
  `packaging/winget/manifests/o/openemr-rust/openemr-rust/<version>/` for
  `winget install --manifest` and `microsoft/winget-pkgs`
  (`winget install openemr-rust.openemr-rust`). The manifests MUST declare
  license `GPL-3.0-or-later` (`W0.36`), match the workspace version, use
  `InstallerType: zip` with `NestedInstallerType: portable` pinned by
  `InstallerSha256` to the `x86_64-pc-windows-msvc.zip` release archive
  (`OS1.13`), and expose portable command aliases `openemr-server`,
  `openemr-first-user`, `openemr-migrate`, and `openemr-schema`. The generator
  MUST reject an invalid calendar date for `ReleaseDate` (`YYYY-MM-DD`)
  before writing either package format. Differs
  from OpenEMR: PHP OpenEMR distributes XAMPP/PHP bundles rather than native
  Winget portable executables.

## Evidence

| Id | Test |
| --- | --- |
| OS1.1 | `openemr-db` unit tests `postgresql_19_0_and_later_are_accepted`, `postgresql_18_is_refused_naming_the_version`; live `the_server_is_postgresql_19_or_later` |
| OS1.2 | `openemr-server/tests/health.rs` |
| OS1.12 | `openemr-server/tests/health.rs` `the_binary_probes_liveness_and_readiness_without_curl`, `the_probe_reaches_an_ipv6_only_listener`; `openemr-server` unit tests for `parse_command` |
| OS1.3 | `openemr-server/tests/settings.rs` `production_does_not_start_on_an_invalid_setting`: the service itself, run with no `DB_URL`, with `DATABASE_URL`, and with a bad `PORT` or `HTTP_HSTS`, stops and names the setting, never the password |
| OS1.4 | `openemr-db` unit tests `production_accepts_only_one_verify_full`, `a_transport_refusal_never_quotes_the_password` |
| OS1.10 | live `openemr-server/tests/tls.rs` `only_a_verified_server_is_reached`: the trusted name connects with `pg_stat_ssl.ssl` true; refused with "certificate not valid for name" for `127.0.0.1`, "UnknownIssuer" for the other CA, "server does not support TLS" for the plain server (2026-12-06); in CI after `scripts/tls-postgres.sh` |
| OS1.7 | `cargo deny check bans` refuses a build with `ring`; live `openemr-server/tests/tls.rs`: the server from `scripts/tls-postgres.sh` takes only `X25519MLKEM768` |
| OS1.5 | live `migrations_apply_and_apply_again`; `openemr-server` live `an_empty_database_is_migrated_only_when_allowed` (the service itself: refused with `DB_AUTO_MIGRATE=false` and nothing made, ready once migrated, a clean stop on SIGTERM) |
| OS1.6 | `Cargo.lock` holds one `sqlx` |
| OS1.8 | `openemr-server/tests/web.rs`; `openemr-server` unit tests for `web_dir_from` |
| OS1.11 | `openemr-server/tests/web.rs` |
| OS1.13 | `.github/workflows/release.yml`; `openemr-schema/tests/packaging.rs`; `scripts/test-package-manifests.py` |
| OS1.14 | `packaging/homebrew/Formula/openemr-rust.rb`; `openemr-schema/tests/packaging.rs`; `brew install` and `brew test` |
| OS1.15 | `packaging/winget/manifests/o/openemr-rust/openemr-rust/`; `openemr-schema/tests/packaging.rs`; `scripts/test-package-manifests.py` |
