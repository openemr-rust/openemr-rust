# openemr-server

The openemr-rust HTTP service, an [Axa](https://crates.io/crates/axa)
application on [Axum](https://crates.io/crates/axum):

- sign-in with OpenEMR's passwords and second factors, and sessions;
- OAuth 2 and SMART App Launch;
- OpenEMR's standard REST API and its FHIR R4 API (read and search), each
  compared against recordings of PHP OpenEMR answering the same requests;
- the build of the web interface, `openemr-web`, when given its directory.

```sh
export DB_URL=postgres://…   # PostgreSQL 19
openemr-server               # then: curl http://localhost:1241/_health/ready
OPENEMR_FIRST_USER_PASSWORD='…' openemr-first-user --username admin
```

See the [repository README](https://github.com/openemr-rust/openemr-rust#develop)
for the full setup, and [`spec/`](https://github.com/openemr-rust/openemr-rust/blob/main/spec/index.md) for what it does.

[API documentation](https://docs.rs/openemr-server).

## Status

Part of [openemr-rust](https://github.com/openemr-rust/openemr-rust), a
rewrite of OpenEMR in Rust. Research work in progress: **not certified, not
in production use, and not for real patient data**. Not affiliated with or
endorsed by the OpenEMR project.

The workspace's crates are released together, at one version
([`CHANGELOG.md`](https://github.com/openemr-rust/openemr-rust/blob/main/CHANGELOG.md)). Their interfaces change with the
application, so depend on `openemr-server` only at an exact version.

## License

GPL-3.0-or-later, the same license as OpenEMR.
