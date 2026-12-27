# OpenEMR Rust

A rewrite of OpenEMR in Rust. This is research work in progress.

**Not certified, not in production use, and not for real patient data**
(`W0.13`). Passing a test tool is not ONC certification.

**Independent.** This project is not affiliated with, endorsed by, or
supported by the OpenEMR project or the OpenEMR Foundation. "OpenEMR" names
the software it reimplements; the naming decision is open (`plan.md`,
decision 2).

- [`plan.md`](plan.md) — goal, decisions, architecture, phases, comparison
  with openehr-rust
- [`tasks.md`](tasks.md) — the work, triaged
- [`spec/index.md`](spec/index.md) — the normative specification root
- [`openemr-rust.github.io/`](openemr-rust.github.io/README.md) — the
  website, which renders the specification and these documents

## Install

Prebuilt release binaries with SHA-256 checksums are published on
[GitHub Releases](https://github.com/openemr-rust/openemr-rust/releases)
(`OS1.13`). Each bundle contains `openemr-server`, `openemr-first-user`,
`openemr-migrate`, `openemr-schema`, and the static `openemr-web` UI under
`share/web/`.

- **Homebrew (macOS and Linux, `OS1.14`):**

  ```sh
  brew install openemr-rust/tap/openemr-rust
  ```

- **Winget (Windows x64, `OS1.15`):**

  ```powershell
  winget install --manifest packaging\winget\manifests\o\openemr-rust\openemr-rust\0.5.1\
  ```

  Submission of `openemr-rust.openemr-rust` to `microsoft/winget-pkgs` is
  tracked in [`tasks.md`](tasks.md) pending the public name and trademark
  decision (`TRADEMARKS.md`).

- **Cargo (crates.io):**

  ```sh
  SQLX_OFFLINE=true cargo install openemr-server openemr-migrate openemr-schema --locked
  ```

## Develop

```sh
podman compose up -d                      # PostgreSQL 19 on 127.0.0.1:55419
export DB_URL=postgres://openemr:openemr@127.0.0.1:55419/openemr
# Use a separate disposable database and a test role with CREATEDB.
createdb --maintenance-db="$DB_URL" openemr_test
export OPENEMR_TEST_DATABASE_URL=postgres://openemr:openemr@127.0.0.1:55419/openemr_test
# Private MariaDB for importer tests. The admin account creates the fixtures.
scripts/container-build.sh --target mariadb --block-docker-google
podman run --rm -d --name openemr-test-maria -p 127.0.0.1:55421:3306 -e MYSQL_ROOT_PASSWORD=synthetic localhost/openemr-mariadb:45
export OPENEMR_TEST_MYSQL_URL=mysql://root:synthetic@127.0.0.1:55421/mysql
scripts/tls-postgres.sh target/tls-postgres 55420
export OPENEMR_TEST_TLS_DIR="$PWD/target/tls-postgres" OPENEMR_TEST_TLS_PORT=55420
RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets
cargo test --workspace -- --include-ignored --skip golden_record --skip write_a_pair_for_php   # the ignored tests need the database
cargo run -p openemr-server               # then: curl http://localhost:1241/_health/ready
cargo deny check
```

On a new database, make the first (administrator) user. The password is
read only from the environment, never from the command line:

```sh
OPENEMR_FIRST_USER_PASSWORD='…' cargo run -p openemr-server --bin openemr-first-user -- --username admin
```

Add `--totp` to register an authenticator app for the user, as the
installer's "enable 2FA" option does; the secret and its `otpauth://` URI
are printed once.

The web app (SvelteKit 3, Svelte 5, Lily Design System):

```sh
cd openemr-web && pnpm install
pnpm run dev                              # proxies /_health and /apis to openemr-server
pnpm run check && pnpm run test && pnpm run build
OPENEMR_WEB_DIR="$PWD/build" cargo run -p openemr-server   # serves the build
pnpm run test:e2e   # browser tests (needs OPENEMR_TEST_DATABASE_URL); starts the server itself
```

What the browser app does so far (`spec/ui/index.md`): sign in (with a second
factor if the user has one), find patients (`/patients`), open one
(`/patient?id=…`) to see demographics, employers, insurance, prescriptions,
immunizations, laboratory results, transactions, appointments and encounters, enter and edit a patient
(`/new-patient`), keep the patient's medical problems, medications,
surgeries, dental issues (add, change, delete) and allergies (add, delete),
open a new encounter, add and change a referral and the other transaction
types, stop a prescription, delete an appointment, see the most recent
vitals and every reading over time, as a table or a graph of one
measurement (`/vitals?id=…`), see a day's, a week's or a month's
appointments (`/calendar?date=…`, `&view=week`, `&view=month`), a day's
side by side by provider (`&by=provider`), read the version (`/about`), and open an
encounter (`/encounter?…`) to change its date, category, class and
reason, and to read and write vitals and SOAP notes. An administrator can
also check the audit log for tampering. It calls the standard API with the signed-in session (`AP6.124`), so
the site's `rest_api` global must be `1`; allergies, immunizations and laboratory
results are read from FHIR, so `rest_fhir_api` must be `1` as well:

```sql
INSERT INTO globals (gl_name, gl_index, gl_value)
VALUES ('rest_api', 0, '1'), ('rest_fhir_api', 0, '1');
```

The browser tests need `psql` on the `PATH` (they make and remove their own
synthetic users and patients) and the Chromium that
`pnpm exec playwright install chromium` fetches.

[`examples/session-api.sh`](examples/session-api.sh) calls the APIs as the
browser app does: it signs in for a session and form token, reads the
version, the standard API and FHIR, and signs out (`curl` and `jq`; the
password is read from `OPENEMR_PASSWORD`).

[`examples/fhir-patient.sh`](examples/fhir-patient.sh) reads FHIR: the
capability statement and SMART configuration, then a patient search and
that patient's problems, allergies, medications, immunizations, encounters,
vitals and laboratory results, as counts (`curl` and `jq`).

[`examples/standard-api-write.sh`](examples/standard-api-write.sh) writes
through the standard API with the session's form token: a synthetic
patient, a medical problem added and deleted, an encounter and its vitals.
It changes the database; run it against a test site only.

[`examples/oauth-public-client.sh`](examples/oauth-public-client.sh) signs
in as a SMART app does: it registers a public client, prints the address
to sign in at (with PKCE), then exchanges the code for tokens, reads FHIR
for the patient chosen, and refreshes the token (`curl`, `jq` and
`openssl`).

[`scripts/try-examples.sh`](scripts/try-examples.sh) runs all four (the
OAuth one to its printed address) against a server it starts on a test
database, with an administrator of its own; CI runs it on every push.

## Containers (Podman)

OCI images are built and run with rootless Podman from [`Containerfile`](Containerfile)
and [`containers/`](containers/compose.yaml), independent of Docker and Google
services ([`spec/containerization-with-podman/index.md`](spec/containerization-with-podman/index.md)):

```sh
scripts/container-build.sh --target all --block-docker-google
scripts/container-verify.sh --target full
scripts/container-test-independence.sh
```

Standalone OCI archives omit Containerfile health checks. Configure a
runtime probe explicitly when running outside Compose, for example
`--health-cmd="/usr/local/bin/openemr-server health --ready"` for the
application or `--health-cmd="pg_isready -h 127.0.0.1 -U openemr"` for PostgreSQL.

For deployment with read-only root filesystems, dropped capabilities,
`no-new-privileges`, loopback port binding, and mounted secret files
(`<NAME>_FILE`), see [`containers/compose.yaml`](containers/compose.yaml).

To start that stack, provision seven single-line secrets or PEM files in a
private `containers/secrets/` directory (or set `OPENEMR_SECRETS_DIR` to an
absolute path outside the checkout). The non-root services must be able to
read their respective mounts. For file-backed Compose secrets, protect the
host directory with mode 0700 and make the files readable to the mapped
container users.

| File | Contents |
| --- | --- |
| `pg_password` | A new database password, for example the output of `openssl rand -hex 32` |
| `pg_cert`, `pg_key` | PostgreSQL server certificate chain with DNS SAN `postgres` and its matching private key in PEM format |
| `pg_ca` | Trusted issuing CA certificate in PEM format |
| `db_url` | `postgres://openemr:PASSWORD@postgres:5432/openemr?sslmode=verify-full&sslrootcert=/run/secrets/pg_ca` with the URL-encoded password above |
| `session_signing_key`, `session_database_key` | Two independent outputs of `openssl rand -base64 64`, each on one line |

Run `podman compose -f containers/compose.yaml up -d`. On startup the
application verifies TLS and applies pending embedded migrations, including
on empty volumes. Back up an existing database before upgrading. Set
`OPENEMR_AUTO_MIGRATE=false` for an already migrated schema if upgrades are
managed separately. Check `http://127.0.0.1:1241/_health/ready`.
`scripts/container-test-compose.sh` exercises a fresh stack and restart
with disposable secrets and volumes.

Retain each signed release bundle outside the build directory. Attach the
`openemr-<target>-<arch>.oci.tar` assets to the corresponding versioned
GitHub Release for scheduled rescans with that tag's lockfiles. The rescanner
reports when no such archives exist. Release signing and verification use
OpenSSH Ed25519 keys via
`scripts/container-release.sh` and `scripts/container-verify-release.sh`.

Queries are checked at compile time against the committed `openemr-db/.sqlx/`
cache. After changing a query, run
`cd openemr-db && DATABASE_URL=$DB_URL cargo sqlx prepare -- --all-targets`
(without `--all-targets` the tests' queries are dropped from the cache).

## Project

[`CHANGELOG.md`](CHANGELOG.md) · [`CONTRIBUTING.md`](CONTRIBUTING.md) · [`SECURITY.md`](SECURITY.md) ·
[`GOVERNANCE.md`](GOVERNANCE.md) · [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) ·
[`AI_STATEMENT.md`](AI_STATEMENT.md) · [`AGENTS.md`](AGENTS.md) ·
[`CLAUDE.md`](CLAUDE.md)

## License

GPL-3.0-or-later, the same license as OpenEMR. See [`LICENSE`](LICENSE).
