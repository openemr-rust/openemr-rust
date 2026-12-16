# openemr-schema

Generates PostgreSQL 19 DDL from OpenEMR 8.6.0's MySQL `database.sql`,
which it carries (`openemr_schema::DATABASE_SQL`). The translator is
strict: a type, attribute, key form or table option it does not map is an
error naming the table and column, never a silent skip. The rules are
[`spec/schema`](https://github.com/openemr-rust/openemr-rust/blob/main/spec/schema/index.md).

```sh
openemr-schema <database.sql> [table…]          # CREATE TABLE statements
openemr-schema --rows <database.sql> [table…]   # the rows database.sql inserts
openemr-schema --acl <database.sql> <Installer.class.php>   # default access lists
```

The migrations of `openemr-db` are this command's output, and a test checks
that they still are.

[API documentation](https://docs.rs/openemr-schema).

## Status

Part of [openemr-rust](https://github.com/openemr-rust/openemr-rust), a
rewrite of OpenEMR in Rust. Research work in progress: **not certified, not
in production use, and not for real patient data**. Not affiliated with or
endorsed by the OpenEMR project.

The workspace's crates are released together, at one version
([`CHANGELOG.md`](https://github.com/openemr-rust/openemr-rust/blob/main/CHANGELOG.md)). Their interfaces change with the
application, so depend on `openemr-schema` only at an exact version.

## License

GPL-3.0-or-later, the same license as OpenEMR.
