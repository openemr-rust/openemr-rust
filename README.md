# OpenEMR Rust

OpenEMR implementation using Rust. This is reasearch work in progress. Not for production use.

- [`plan.md`](plan.md) — goal, decisions, architecture, phases, comparison
  with openehr-rust
- [`tasks.md`](tasks.md) — the work, triaged
- [`spec/index.md`](spec/index.md) — the normative specification root

## Develop

```sh
podman compose up -d                      # PostgreSQL 19 on 127.0.0.1:55419
export DB_URL=postgres://openemr:openemr@127.0.0.1:55419/openemr
export OPENEMR_TEST_DATABASE_URL=$DB_URL
RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets
cargo test --workspace -- --include-ignored   # the ignored tests need the database
scripts/tls-postgres.sh   # optional: a TLS PostgreSQL for the TLS test; prints the env to export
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
OPENEMR_WEB_DIR=openemr-web/build cargo run -p openemr-server   # serves the build
pnpm run test:e2e   # browser tests (needs OPENEMR_TEST_DATABASE_URL); starts the server itself
```

Queries are checked at compile time against the committed `.sqlx/` cache. After
changing a query, run `DATABASE_URL=$DB_URL cargo sqlx prepare --workspace`.

## License

GPL-3.0-or-later, the same license as OpenEMR. See [`LICENSE`](LICENSE).
