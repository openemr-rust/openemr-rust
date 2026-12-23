# openemr-core

OpenEMR's domain types and rules, with no input or output: no database, no
HTTP, no async runtime, and no dependencies at all
([`W0.15`](https://github.com/openemr-rust/openemr-rust/blob/main/spec/index.md)). A rule written here applies equally to the
API, the web interface, the importer and background jobs.

What it holds now:

- `access`: the access decision of OpenEMR's `AclMain::aclCheckCore`,
  made from the access control lists the database finds.
- `scope`: the SMART scope grammar, as OpenEMR's `ScopeEntity` reads scopes.
- `oauth`: the OAuth 2 server's scopes, in the order OpenEMR lists them.
- `consent`: the consent page's choices and what an answer grants.
- `parity`: the OpenEMR release this project reproduces (8.6.0).

[API documentation](https://docs.rs/openemr-core).

## Status

Part of [openemr-rust](https://github.com/openemr-rust/openemr-rust), a
rewrite of OpenEMR in Rust. Research work in progress: **not certified, not
in production use, and not for real patient data**. Not affiliated with or
endorsed by the OpenEMR project.

The workspace's crates are released together, at one version
([`CHANGELOG.md`](https://github.com/openemr-rust/openemr-rust/blob/main/CHANGELOG.md)). Their interfaces change with the
application, so depend on `openemr-core` only at an exact version.

## License

GPL-3.0-or-later, the same license as OpenEMR.
