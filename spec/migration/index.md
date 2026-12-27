# Data migration

Normative. Prefix `MG3` (registered in [`../index.md`](../index.md)).
How `openemr-migrate` copies a site's OpenEMR 8.6.0 MySQL database into
the PostgreSQL schema of [`../schema/index.md`](../schema/index.md)
(`SC2`), and how its verifier proves the copy complete. The table and
column mapping is `SC2`'s; this document covers the values and the run.

## The run

- **MG3.1** The importer reads one MySQL 8 (or MariaDB) database and writes
  one PostgreSQL 19 database whose schema is this project's migrations at
  their latest version, and which holds no OpenEMR rows beyond those the
  migrations seed. It MUST refuse a target that holds anything else,
  naming the first table that does. A table the migrations seed holds
  anything else when a row was added to it, changed in it or taken from it
  since: its rows are compared with a digest, kept in the importer, of
  those the migrations make. Nine columns that hold the time the migrations
  ran (`seeds::MIGRATED_AT`) are left out, as they differ in every
  database. Before checking any rows the importer MUST exclude competing
  writes to all target tables through commit.
- **MG3.2** The source's `version` row MUST say `v_database` 589 and
  `v_acl` 15 (`W0.9`). Any other version is refused, naming the value
  found and the one expected; the importer never upgrades a database. Run
  OpenEMR's own upgrade to 8.6.0 first.
- **MG3.3** The importer reads with `time_zone = '+00:00'` and the
  connection character set `utf8mb4`, in one consistent snapshot
  (`START TRANSACTION WITH CONSISTENT SNAPSHOT`, repeatable read), so a
  site that is still running yields a copy of one moment. A `float` is read
  through `DOUBLE`, with every digit it has: MySQL alone writes six.
- **MG3.4** Fail closed (`W0.23`): a value the rules below do not convert
  stops the run with the table, the column, the row's primary key (for a
  table without one, such as OpenEMR's `patient_data`, its identity
  column; failing that, its position), and the reason. The run writes in one
  PostgreSQL transaction, so a stopped run leaves the target as it was, the
  next id of each identity column included.
- **MG3.5** Seeded rows: a table the migrations seed (`SC2.18`) is
  emptied, in the run's transaction, before its source rows are copied, so
  the target holds the site's rows, not `database.sql`'s. Each source
  table's rows are copied in full. Before any table is copied or compared,
  the importer and the verifier read the source's tables and columns from
  `information_schema`, and nothing that would be left behind passes
  unseen:
  - two source names equal after ASCII case folding stop the run, naming both;
  - a source table this schema does not have stops the run, naming it;
  - source columns this schema does not have stop the run, naming every one
    as `table.column`, never a value. A site can have them: OpenEMR's
    Layout Editor adds a `TEXT` column to `patient_data`, `history_data`
    or a `lists_ippf_*` table for each field added to their layouts
    (`interface/super/edit_layout.php`, `addOrDeleteColumn`);
  - `information_schema` leaves out a column the source's account may not
    read, so each table is also asked for all its columns, and one the
    account may not read stops the run, naming the table;
  - a schema table the source does not have, or that its account may not
    read, which looks the same, stops the import and fails the verifier
    (`MG3.16`), naming every one, unless the operator names it with
    `--allow-missing` (`MG3.17`). An allowed one is left as the migrations
    made it and named in the report (`MG3.15`); one that is in the source
    after all is copied and compared as any other.
- **MG3.6** After the copy, each identity column is set past the highest
  value copied into it (`SC2.9`), but to no value its type does not hold.
  The next `log` id is also past every `log_id` in `log_comment_encrypt`
  and `api_log`: a row deleted from the end of `log` is known by its
  checksum (`AU5.8`), and a new row given its id would hide that. It
  is set in the run's transaction (`MG3.4`), by `ALTER TABLE … RESTART`,
  which only the tables' owner may do: the importer connects as the role
  that ran the migrations. The sequence tables OpenEMR keeps
  itself (`sequences`, `gacl_*_seq`, `categories_seq`, `edi_sequences`)
  are copied as rows and kept as tables: OpenEMR's code advances them.
- **MG3.18** Rows are written in statements of at most 1000 rows and at
  most about 32 MiB of values, a binary value counted at the two
  characters a byte its hex form takes; a row larger than that goes in a
  statement of its own. Each statement carries its rows as one `jsonb`
  array, whose elements PostgreSQL limits to 268435455 bytes together. A
  single row above PostgreSQL's limit still stops the run (`MG3.4`).

## Values

- **MG3.7** Integers are copied as they are. A `bigint unsigned` value
  above 9223372036854775807 stops the run (`SC2.6`).
- **MG3.8** Text MUST be valid UTF-8; bytes that are not stop the run,
  naming the column, and are never replaced. A `varchar(n)` value longer
  than `n` characters stops the run (MySQL counts characters, as
  PostgreSQL does). The byte `0x00`, which PostgreSQL text cannot hold,
  stops the run. A text column whose MySQL character set is not `utf8mb4`
  or `utf8mb3` stops the run before any row is read, naming it; such
  columns are converted with OpenEMR's own upgrade first.
- **MG3.9** An `enum` value outside its list, which MySQL stores as `''`
  when not in strict mode, stops the run.
- **MG3.10** A zero or part-zero date or datetime (`0000-00-00`, a zero
  month or day) in a nullable column becomes `NULL`, and the report
  counts them per column (`MG3.15`); in a `NOT NULL` column it stops the
  run. It is never turned into another date. **Differs from OpenEMR:**
  OpenEMR's code compares with `'0000-00-00'`; code here reads `NULL`.
- **MG3.11** A `timestamp` value is read in UTC (`MG3.3`) and written as
  that instant (`timestamptz`, `SC2.6`); a `datetime` is copied as the
  same wall-clock value.
- **MG3.12** A `binary(16)` UUID column (`SC2.6`) holding 16 zero bytes,
  or `''`, becomes `NULL`; the report counts them. Every other value is
  copied as the same 16 bytes. `uuid_registry` and `uuid_mapping` are
  copied unchanged (`W0.25`), and the verifier checks them row by row.
- **MG3.13** Values are copied as stored, byte for byte for text and
  binary columns: PHP-serialized or JSON text is not parsed; CryptoGen
  values (`AC4.56`) and password hashes (`AC4.20`) are not decrypted or
  rehashed. The site's key files (`sites/<site>/documents/logs_and_misc/methods`)
  are not in the database; they move with the site directory (`MG3.14`).

## Files

- **MG3.14** The importer does not move the site directory. The operator
  copies `sites/<site>/` (documents, key files) beside the target and names
  it to the verifier (`OPENEMR_MIGRATE_SITE_DIR`; missing, `verify` exits
  2). The verifier then checks each `documents` row of type `file_url`
  where OpenEMR would look for its file (`Document::get_filesystem_filepath`):
  the stored `url` without its scheme (up to the last `://`), then the site
  directory's `documents/`, the URL's last `path_depth` directories, and
  its file name. A null depth means one, an explicit zero means no directories. A URL with no file name or a `.` or `..` part fails. The
  file MUST exist. Where the row is not encrypted (`encrypted` 0) and has a
  `hash`, the file's digest MUST equal it, compared without regard to
  case: SHA-1 hex when the stored hash is shorter than 50 characters,
  otherwise SHA3-512 hex, as `Document::get_hash_algo_title` reads it. An
  encrypted file's hash is of its plain text (`Document::createDocument`),
  so until the verifier decrypts them (`AP6.96`) the report counts
  encrypted files found but not digested. Deleted documents (`deleted` not
  0) and expired ones (`date_expires` passed), which OpenEMR refuses to
  serve, are counted and not looked for. A missing or mismatched file
  fails verification, and so, fail closed (`W0.23`), does any document kept
  in CouchDB (`storagemethod` 1), which the verifier cannot yet check; the
  first five failures are listed by document id.

## Report and verifier

- **MG3.15** The importer writes a report: source and target, versions,
  start and end, rows per table, and each conversion counted by
  `MG3.10` and `MG3.12`, per column.
- **MG3.16** The verifier (`openemr-migrate verify`) reads the source (as
  `MG3.3`) and the target, after the checks of `MG3.2`, `MG3.8` and `MG3.17`, and compares
  every source table value by value in one canonical text form: the
  source's values converted as the importer converts them
  (`MG3.7`–`MG3.12`), the target's formatted by PostgreSQL to the same
  text. Integers, text, enums, UUIDs (hyphenated, lower case) and decimals
  as PostgreSQL prints them; bytes as `\x` and lower-case hex; dates
  `YYYY-MM-DD`; `datetime` and `time` with six fractional digits; a
  `timestamp` as its UTC value with `+00`; floats by numeric value, so
  differently written equal numbers agree; `NULL` distinct from every
  text. Rows are compared as multisets of their values, so a changed row
  is reported once on each side, named by its key (`MG3.4`); the first
  five keys of each side are listed and the rest counted. Both sides are
  streamed: a first pass keeps, per side, the row count and the 256-bit
  wrapping sum of each row's SHA-256 (over its values, each tagged `NULL`
  or text with its length), which does not depend on reading order; only a
  table whose sums or counts differ is read again, holding one hash and
  key per row, to name the rows that differ. Zero
  differences, with no table missing, is the only pass; anything else
  exits 1. Extra tables and columns in the source stop the verifier as they
  stop the import (`MG3.5`). A schema table missing from the source is
  named and not compared: it fails the verification, unless the operator
  allowed it with `--allow-missing`.

## The command

- **MG3.17** `openemr-migrate` reads the source's connection string from
  `OPENEMR_MIGRATE_SOURCE_URL` and the target's from
  `OPENEMR_MIGRATE_TARGET_URL`, or each from `<NAME>_FILE` naming a mounted
  secret file (setting both `<NAME>` and `<NAME>_FILE`, or an unreadable or
  empty file, exits `2` naming the variable, never its value or path;
  `CP14.15`), never from its arguments, so passwords stay
  out of the process list. Its arguments are `[verify]` and
  `--allow-missing <table>`, repeatable, each naming a table the source may
  lack (`MG3.5`); a name that is not a schema table, or any other
  argument, is refused. Before it reads a row it MUST refuse: a source
  on another machine without exactly one `ssl-mode=VERIFY_IDENTITY`; a
  target on another machine without exactly one `sslmode=verify-full`
  (`OS1.4`); a target server older than PostgreSQL 19 (`OS1.1`); and a
  target whose applied migrations are not exactly this build's, by version
  and checksum (`MG3.1`). A local connection (loopback, `localhost`, or a
  Unix socket) is exempt from the transport rules. The rules are checked on
  the options the database driver makes of each string, with the
  parameters and `PG*` environment variables it also reads (`host`,
  `hostaddr`, `socket`, either spelling of the TLS mode), and the same
  options open the connection. A string the driver cannot read is refused
  without being quoted. The importer MUST be able to use TLS however it is
  built, alone or with the server. A source that takes the account's
  password only under encryption (MySQL 8's `caching_sha2_password`) and
  offers no TLS is refused, also on this machine, saying so. The report
  (`MG3.15`) goes to standard output,
  times in UTC by the target's clock, and names each connection by its
  user, place and database only, with `***` for the password; a refusal
  goes to standard error. Exit status: 0 for a completed run, 1 for a
  refused or failed one, 2 when a variable is missing or an argument is
  refused.

## Not yet specified

Carrying a site's custom columns (`MG3.5`) across; documents in CouchDB;
MariaDB-specific types; the import of a database being written to while
the verifier runs.

## Evidence

| Id | Test |
| --- | --- |
| MG3.2 | `openemr-migrate` `version::tests::only_589_and_15_are_read` |
| MG3.7–MG3.10, MG3.12 | `openemr-migrate` `convert::tests`: integers to `i64::MAX` and one above refused; UTF-8, `0x00`, and character length; enum values; zero and part-zero dates to `NULL` with a count, refused when `NOT NULL`; leap days and impossible dates and times; empty and all-zero UUIDs |
| MG3.13 | live `openemr-migrate` `tests/copy_table.rs` `serialized_and_encrypted_values_are_copied_as_stored`: PHP-serialized text, whole and cut short, JSON as it was spaced, an encrypted value, a password hash, and white space, as text and as bytes |
| MG3.11 | `convert::tests::datetimes_keep_the_clock_and_timestamps_the_instant` |
| MG3.2, MG3.3, MG3.7–MG3.12 | `openemr-migrate` live `tests/mysql_reader.rs` `rows_are_read_as_stored_and_judged_by_the_rules` (MariaDB 13.1 and MySQL 8.4 locally, MariaDB 11 and MySQL 8.4 in CI, non-strict `sql_mode`): the version row; a `timestamp` inserted at +02:00 read in UTC and a `datetime` keeping its clock; an unsigned maximum refused; five accented characters in `varchar(5)`; a bad enum stored as `''` refused; zero and part-zero dates and an all-zero UUID to `NULL` with counts; `838:59:59` refused; a `latin1` column refused before any row |
| (schema bridge) | `openemr-migrate` `schema::tests::every_column_of_database_sql_has_rules`: every column of OpenEMR 8.6.0's 297 tables gets its rules from `openemr-schema`'s own mapping |
| MG3.4–MG3.6, MG3.11 | `openemr-migrate` live `tests/copy_table.rs` `a_table_is_copied_value_for_value`: a MariaDB table read, converted, and written into the PostgreSQL table `openemr-schema` generates for it (session zone New York), then read back: text, bytes with `0x00`, UUID, leap day, a `timestamp` as the same instant, decimal, double, time, `NULL`s and counted conversions; the identity moved past the copied ids (next id 10); fails when the writer drops the `timestamptz` zone |
| MG3.1 | `openemr-migrate` live `tests/seeds.rs` `the_seeded_rows_are_the_migrations`: every schema table of a newly migrated database, digested, is the importer's list (`seeds::SEEDED`, 60 tables). Live in `tests/import_run.rs` `a_changed_target_is_refused`: a language added, the facility renamed, and the custom lists deleted each stop the import, naming the table, and stay as they were; undone, the target is imported into |
| MG3.4, MG3.6 (identities) | live `tests/import_run.rs`: after the refused run every sequence of the target stands where it did; fails with `setval`. Live `tests/copy_table.rs` `an_identity_stays_within_its_type`: the next id after no row, id 0, 41, and the type's highest; `a_deleted_log_id_is_not_given_again` |
| (tests) | The live tests make their source tables in a database of their own; `tests/fixture_import.rs` checks that a table in the database `OPENEMR_TEST_MYSQL_URL` names is still there |
| MG3.4 | `run::tests::a_row_is_named_by_its_primary_key_or_position` |
| MG3.1, MG3.4–MG3.6, MG3.10, MG3.15 | `openemr-migrate` live `tests/import_run.rs` `an_import_copies_the_site_or_nothing`: a MariaDB source made from `database.sql`'s own `version`, `list_options` and `patient_data` definitions, into a PostgreSQL database newly made by `openemr_db::MIGRATOR`. A `0x00` in `fname` stops the run naming `patient_data`, `fname`, row 41, and leaves the target as migrated (the seeded `list_options` rows still there); the fixed source copies: two `list_options` rows replace the seeded ones, the version row, the patient with its UUID and its zero `DOB` made `NULL` and counted in the report, the next patient id 42, `form_encounter`, allowed to be missing, named as not in the source; a second run is refused as the target is no longer empty |
| MG3.5, MG3.16 (source shape) | `openemr-migrate` `shape::tests`: extra columns named with their table, compared without regard to case; a missing table allowed only by name. `verify::tests::a_missing_table_fails_unless_allowed_and_is_named`. Live `tests/source_shape.rs` `nothing_is_left_behind_unseen`, running the command: a custom column on `patient_data` and one on `prescriptions` stop the import and `verify` with status 1, both named, the stored value not printed; with `prescriptions` dropped, the import stops naming it and writes nothing; with `--allow-missing` it completes and `verify` passes, naming it; `verify` without the option fails. By hand only (it needs an account that can grant): a table and a column hidden from the source's account, each refused (MariaDB 11, 2026-12-22) |
| MG3.18 | `openemr-migrate` `postgres::tests::a_batch_is_bounded_by_rows_and_by_bytes`. Live, in `tests/source_shape.rs`: 1000 `api_log` rows of 280,000 characters, more than one `jsonb` array holds, copied and verified |
| MG3.17 | `openemr-migrate` `cli::tests`: the arguments, and a name that is no schema table refused. `connection::tests`: passwords left out of the report, from the authority or a parameter; an unreadable string not quoted; only loopback, `localhost` and sockets are local, by the `host`, `hostaddr` or `socket` the driver uses; another machine refused without exactly one `ssl-mode=VERIFY_IDENTITY` or `sslmode=verify-full` (none, a weaker mode, a second mode in either spelling). `tests/command.rs`, running the command: exit 2 for a bad argument or a missing variable; a target named by `host`, `PGHOST` or `PGHOSTADDR` held to verified TLS. Live in `tests/import_run.rs`: the successful run is the command's `cli::import` (password redacted, UTC times); after one migration row is removed from the target, the import is refused for its schema |
| MG3.17 (TLS) | `openemr-migrate` live `tests/mysql_reader.rs` `a_new_account_signs_in_over_tls_only` (MySQL 8.4): an account never signed in before is read over TLS, and with `ssl-mode=DISABLED` is refused, saying why; without the crate's own TLS feature every live test fails on a MySQL server just started. CI's `mysql8` job builds the importer alone. By hand only (2026-12-24, MySQL 8.4.13 and PostgreSQL 19.0, a CA made for it): the command imports with `ssl-mode=VERIFY_IDENTITY` and `sslmode=verify-full`, and refuses an unknown CA and a wrong name on either side; a read-only account imports and verifies OpenEMR's own database; a table and a column hidden from it are each refused |
| MG3.16 | `openemr-migrate` `verify::tests`: one canonical form per value (a year 99 date, bytes, a UTC timestamp, `1e20` equal to `1e+20`); a changed row named by key on each side; a table without a key compared as a multiset. Live in `tests/import_run.rs`: the imported copy verifies; one name changed in the target fails it, `patient_data` row 41 listed on both sides, `list_options` still matching |
| MG3.14 | `openemr-migrate` `files::tests`: files found as OpenEMR finds them (`path_depth` 0, 1 and 2, a URL moved from another host, the last `://`, `..` and an empty name refused); SHA-1 or SHA3-512 by the stored length (digests of `hello`). Live in `tests/import_run.rs`: four `documents` rows copied, then verified against a site directory: two files digested (SHA-1, and SHA3-512 at `path_depth` 2), one encrypted counted, one deleted not looked for; a changed file and a removed one fail, listed as documents 1 and 2, while every table still matches |
| MG3.4, MG3.5 (streaming) | live `tests/import_run.rs`: 2502 `list_options` rows copied in statements of at most 1000 (`MG3.18`) as they are read, the last partial batch included; fails when the final batch is not written |
| MG3.16 (streaming) | `verify::tests::the_digest_ignores_order_but_not_multiplicity`: order ignored, a repeated row counted, `NULL` distinct from `''`, values not run together, the carry across limbs; live, the changed `patient_data` row is still named 41 on each side, by the second pass |
| MG3 (whole) | `openemr-migrate` live `tests/fixture_import.rs` `openemr_s_own_database_imports_and_verifies`: OpenEMR 8.6.0's `database.sql` (every table and seed row) and `example_patient_data.sql` (14 patients) loaded into MariaDB or MySQL 8.4 as the installer loads them, the version row set as `Installer::add_version_info` sets it, then imported by the command, with no table allowed to be missing, into a newly migrated database and verified: more than 250 tables copied, every one matching. It found that MySQL's `SERIAL` (`bigint unsigned`, not written so) was read as signed |

Not yet done: documents in CouchDB; a de-identified real database.
