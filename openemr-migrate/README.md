# openemr-migrate

Copies one OpenEMR 8.6.0 MySQL database into a newly migrated PostgreSQL
database, and verifies the copy. Every value is judged by a written rule,
and a value the rules refuse stops the import with the table and column
named; the values a rule changes (such as MySQL's zero dates) are counted
in the report. The rules are [`spec/migration`](https://github.com/openemr-rust/openemr-rust/blob/main/spec/migration/index.md).

```sh
export OPENEMR_MIGRATE_SOURCE_URL='mysql://…'      # the OpenEMR database
export OPENEMR_MIGRATE_TARGET_URL='postgres://…'   # migrated, not yet used
openemr-migrate            # import; the report goes to standard output
openemr-migrate verify     # compare the two, row by row
```

The target must be as the migrations left it: any row added, changed or taken
away since stops the import, which would otherwise replace it. Connect as the
role that ran the migrations.

The connection strings come only from the environment, so passwords stay out
of the process list. A database on another machine needs verified TLS: add
`?ssl-mode=VERIFY_IDENTITY` to the source, `?sslmode=verify-full` to the
target, and `&ssl-ca=…` or `&sslrootcert=…` for a CA of your own. MySQL 8
wants TLS for an account's first sign-in, also on this machine; it offers TLS
unless that was turned off.

Nothing in the source is left behind unseen. A table or column this schema
does not have, such as a custom field's, stops both commands and is named. A
table of this schema that the source lacks, or its account may not read,
stops the import and fails `verify`, unless you name it:

```sh
openemr-migrate --allow-missing erx_ttl_touch
openemr-migrate verify --allow-missing erx_ttl_touch
```

After the move, users authorize their connected apps again: the refresh tokens
OpenEMR issued are not accepted (`AC4.147`).

[API documentation](https://docs.rs/openemr-migrate).

## Status

Part of [openemr-rust](https://github.com/openemr-rust/openemr-rust), a
rewrite of OpenEMR in Rust. Research work in progress: **not certified, not
in production use, and not for real patient data**. Not affiliated with or
endorsed by the OpenEMR project.

The workspace's crates are released together, at one version
([`CHANGELOG.md`](https://github.com/openemr-rust/openemr-rust/blob/main/CHANGELOG.md)). Their interfaces change with the
application, so depend on `openemr-migrate` only at an exact version.

## License

GPL-3.0-or-later, the same license as OpenEMR.
