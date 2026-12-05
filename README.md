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
cargo run -p openemr-server               # then: curl http://localhost:1241/_health/ready
cargo deny check
```

The web app (SvelteKit 3, Svelte 5, Lily Design System):

```sh
cd openemr-web && pnpm install
pnpm run dev                              # proxies /_health and /apis to openemr-server
pnpm run check && pnpm run test && pnpm run build
OPENEMR_WEB_DIR=openemr-web/build cargo run -p openemr-server   # serves the build
```

Queries are checked at compile time against the committed `.sqlx/` cache. After
changing a query, run `DATABASE_URL=$DB_URL cargo sqlx prepare --workspace`.

## License

GPL-3.0-or-later, the same license as OpenEMR. See [`LICENSE`](LICENSE).
