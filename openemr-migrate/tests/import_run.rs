//! A whole import (`MG3.1`, `MG3.4`–`MG3.6`, `MG3.15`): a MySQL or MariaDB
//! source made from OpenEMR's own table definitions, into a PostgreSQL
//! database newly made by this project's migrations.

use openemr_migrate::run::{self, Error};

mod common;
use common::{DATABASE_SQL, all_but, ddl};
mod fresh_target;
use fresh_target::fresh_target;
mod own_source;
use own_source::OwnSource;

const SOURCE_TABLES: [&str; 5] = [
    "version",
    "list_options",
    "patient_data",
    "documents",
    "lang_languages",
];
const HELLO_SHA1: &str = "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d";

async fn source(url: &str, bad_name: bool) -> sqlx::mysql::MySqlConnection {
    let mut my = openemr_migrate::mysql::connect(url).await.expect("mysql");
    sqlx::raw_sql(
        "SET SESSION sql_mode = ''; DROP TABLE IF EXISTS version, list_options, patient_data, documents, lang_languages;",
    )
    .execute(&mut my)
    .await
    .expect("session");
    for name in SOURCE_TABLES {
        sqlx::raw_sql(ddl(name)).execute(&mut my).await.expect(name);
    }
    let hi_sha3 = sha3_hex(b"hi");
    let fname = if bad_name {
        "CONCAT('Ad', CHAR(0))"
    } else {
        "'Ada'"
    };
    let rows = format!(
        "INSERT INTO version (v_major, v_minor, v_database, v_acl) VALUES (8, 6, 589, 15);
         INSERT INTO lang_languages (lang_id, lang_code, lang_description) VALUES (99, 'zz', 'Synthetic');
         INSERT INTO list_options (list_id, option_id, title, seq) VALUES ('sex', 'Female', 'Female', 1), ('sex', 'Male', 'Male', 2);
         INSERT INTO list_options (list_id, option_id, title, seq)
           SELECT 'mg3_many', CONCAT('o', n), 'Many', n FROM
             (SELECT a.d + 10 * b.d + 100 * c.d + 1000 * e.d AS n
                FROM (SELECT 0 d UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3 UNION ALL SELECT 4
                      UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9) a,
                     (SELECT 0 d UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3 UNION ALL SELECT 4
                      UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9) b,
                     (SELECT 0 d UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3 UNION ALL SELECT 4
                      UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9) c,
                     (SELECT 0 d UNION ALL SELECT 1 UNION ALL SELECT 2) e) digits
            WHERE n < 2500;
         INSERT INTO patient_data (id, uuid, pid, fname, lname, DOB) VALUES
           (41, UNHEX('0102030405060708090A0B0C0D0E0F10'), 7, {fname}, 'Lovelace', '0000-00-00');
         INSERT INTO documents (id, type, url, hash, storagemethod, path_depth, encrypted, deleted, revision) VALUES
           (1, 'file_url', 'file:///var/www/openemr/sites/default/documents/7/a.txt', '{HELLO_SHA1}', 0, NULL, 0, 0, NOW()),
           (2, 'file_url', 'file:///old/host/documents/encounters/7/b.txt', '{hi_sha3}', 0, 2, 0, 0, NOW()),
           (3, 'file_url', 'file:///x/documents/7/c.bin', '00', 0, 1, 1, 0, NOW()),
           (4, 'file_url', 'file:///x/documents/7/gone.txt', NULL, 0, 1, 0, 1, NOW());"
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(rows))
        .execute(&mut my)
        .await
        .expect("rows");
    my
}

fn sha3_hex(data: &[u8]) -> String {
    use sha3::Digest as _;
    sha3::Sha3_512::digest(data)
        .iter()
        .fold(String::new(), |mut s, b| {
            use std::fmt::Write as _;
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// The site directory beside the target (MG3.14): the files of documents 1
/// to 3; document 4 is deleted and has none.
fn make_site() -> std::path::PathBuf {
    let site = std::env::temp_dir().join(format!("mg3_site_{}", std::process::id()));
    std::fs::create_dir_all(site.join("documents/7")).expect("site");
    std::fs::create_dir_all(site.join("documents/encounters/7")).expect("site");
    // MG3.14: null depth uses one directory. The zero-depth file differs.
    std::fs::write(site.join("documents/a.txt"), "wrong").expect("decoy");
    std::fs::write(site.join("documents/7/a.txt"), "hello").expect("a");
    std::fs::write(site.join("documents/encounters/7/b.txt"), "hi").expect("b");
    std::fs::write(site.join("documents/7/c.bin"), "x").expect("c");
    site
}

/// MG3.14: the files verify; a changed file and a missing one fail it, each
/// named by document.
async fn documents_are_checked(my_url: &str, target_url: &str, site: &std::path::Path) {
    let verified = openemr_migrate::cli::verify(my_url, target_url, &all_but(&SOURCE_TABLES), site)
        .await
        .expect("verify");
    assert!(verified.passed(), "{verified}");
    let files = &verified.files;
    assert_eq!(
        (files.checked, files.encrypted_unchecked, files.deleted),
        (2, 1, 1)
    );
    std::fs::write(site.join("documents/7/a.txt"), "HELLO").expect("change");
    std::fs::remove_file(site.join("documents/encounters/7/b.txt")).expect("remove");
    let broken = openemr_migrate::cli::verify(my_url, target_url, &all_but(&SOURCE_TABLES), site)
        .await
        .expect("verify");
    assert!(!broken.passed());
    assert_eq!(
        broken.files.failures,
        vec![
            "document 1: its file's digest differs from the stored hash".to_owned(),
            "document 2: its file is missing".to_owned()
        ]
    );
    assert!(
        broken
            .tables
            .values()
            .all(openemr_migrate::verify::TableCheck::matches)
    );
    std::fs::write(site.join("documents/7/a.txt"), "hello").expect("restore");
    std::fs::write(site.join("documents/encounters/7/b.txt"), "hi").expect("restore");
}

/// MG3.1: a target whose applied migrations are not this build's is
/// refused.
async fn schema_is_checked(my_url: &str, target_url: &str, pg: &mut sqlx::PgConnection) {
    sqlx::raw_sql(
        "DELETE FROM _sqlx_migrations WHERE version = (SELECT max(version) FROM _sqlx_migrations)",
    )
    .execute(&mut *pg)
    .await
    .expect("unapply");
    match openemr_migrate::cli::import(my_url, target_url, &all_but(&SOURCE_TABLES)).await {
        Err(Error::TargetSchema(message)) => {
            assert!(message.contains("migrations applied"), "{message}");
        }
        other => panic!("expected the schema refused, got {other:?}"),
    }
}

/// Where each identity stands: its position, and whether that id is given.
/// Read from the sequences, as `pg_sequences` hides a position not yet used.
async fn positions(pg: &mut sqlx::PgConnection) -> Vec<(String, i64, bool)> {
    let each: String = sqlx::query_scalar(
        "SELECT string_agg(format('SELECT %L, last_value, is_called FROM %s', oid::regclass, oid::regclass), ' UNION ALL ')
           FROM pg_class WHERE relkind = 'S'",
    )
    .fetch_one(&mut *pg)
    .await
    .expect("sequences");
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{each} ORDER BY 1")))
        .fetch_all(pg)
        .await
        .expect("positions")
}

/// MG3.1: a row added to, changed in, or taken from a table the migrations
/// seed stops the import, naming the table, and is left as it is. Once
/// undone, the target is a newly migrated one again.
async fn a_changed_target_is_refused(my_url: &str, target_url: &str, pg: &mut sqlx::PgConnection) {
    for (table, change, still, undo) in [
        (
            "lang_languages",
            "INSERT INTO lang_languages (lang_id, lang_code, lang_description) VALUES (42, 'zz', 'Synthetic')",
            "SELECT count(*) FROM lang_languages WHERE lang_id = 42",
            "DELETE FROM lang_languages WHERE lang_id = 42",
        ),
        (
            "facility",
            "UPDATE facility SET name = name || ' changed'",
            "SELECT count(*) FROM facility WHERE name LIKE '% changed'",
            "UPDATE facility SET name = replace(name, ' changed', '')",
        ),
        (
            "customlists",
            "CREATE TABLE kept AS SELECT * FROM customlists; DELETE FROM customlists",
            "SELECT 1 - count(*) FROM customlists",
            "INSERT INTO customlists SELECT * FROM kept; DROP TABLE kept",
        ),
    ] {
        sqlx::raw_sql(change).execute(&mut *pg).await.expect(change);
        match openemr_migrate::cli::import(my_url, target_url, &all_but(&SOURCE_TABLES)).await {
            Err(Error::TargetChanged(named)) => assert_eq!(named, table),
            other => panic!("expected the changed target refused, got {other:?}"),
        }
        assert_eq!(count(pg, still).await, 1, "{table}");
        sqlx::raw_sql(undo).execute(&mut *pg).await.expect(undo);
    }
}

async fn count(pg: &mut sqlx::PgConnection, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pg).await.expect(sql)
}

/// MG3.16: the copy verifies; one changed value in the target fails it,
/// named by key on each side.
async fn verifier_sees_a_change(
    my_url: &str,
    target_url: &str,
    site: &std::path::Path,
    pg: &mut sqlx::PgConnection,
) {
    let verified = openemr_migrate::cli::verify(my_url, target_url, &all_but(&SOURCE_TABLES), site)
        .await
        .expect("verify");
    assert!(verified.passed(), "{verified}");
    assert_eq!(verified.tables["patient_data"].source_rows, 1);
    assert!(verified.to_string().ends_with("; verified\n"));
    sqlx::raw_sql("UPDATE patient_data SET fname = 'Eve' WHERE id = 41")
        .execute(&mut *pg)
        .await
        .expect("change");
    let changed = openemr_migrate::cli::verify(my_url, target_url, &all_but(&SOURCE_TABLES), site)
        .await
        .expect("verify");
    assert!(!changed.passed());
    let check = &changed.tables["patient_data"];
    assert_eq!((check.only_in_source, check.only_in_target), (1, 1));
    assert_eq!(
        (check.source_keys[0].as_str(), check.target_keys[0].as_str()),
        ("41", "41")
    );
    assert!(changed.to_string().contains("NOT verified"));
    assert!(changed.tables["list_options"].matches());
    // Not restored and verified again: the update also moved
    // `last_updated` (`ON UPDATE CURRENT_TIMESTAMP`), which the verifier
    // rightly counts as a difference.
}

async fn final_clock_failure_rolls_back(
    from: &sqlx::mysql::MySqlConnectOptions,
    pg: &mut sqlx::PgConnection,
    tables: &[openemr_schema::Table],
    allow_missing: &std::collections::BTreeSet<String>,
) {
    let seeded_options = count(pg, "SELECT count(*) FROM list_options").await;
    let next_ids = positions(pg).await;
    // MG3.1, MG3.4, MG3.15. Fail the final report query on this
    // connection only. The imported rows and writer exclusion must both
    // still be visible to it. The refusal must roll back the entire copy.
    sqlx::raw_sql(
        "CREATE FUNCTION public.clock_timestamp() RETURNS timestamptz LANGUAGE plpgsql AS $$
         BEGIN
           IF NOT EXISTS (SELECT 1 FROM patient_data WHERE pid = 7) THEN
             RAISE EXCEPTION 'copy incomplete';
           END IF;
           IF NOT EXISTS (SELECT 1 FROM pg_locks WHERE pid = pg_backend_pid()
             AND relation = 'patient_data'::regclass AND granted
             AND mode = 'ShareRowExclusiveLock') THEN
             RAISE EXCEPTION 'target not protected';
           END IF;
           RAISE EXCEPTION 'synthetic final clock failure';
         END $$;
         SET search_path = public, pg_catalog",
    )
    .execute(&mut *pg)
    .await
    .expect("install clock failure");
    let error = run::run(from, pg, tables, allow_missing)
        .await
        .expect_err("report failure");
    assert!(
        error.to_string().contains("synthetic final clock failure"),
        "{error}"
    );
    sqlx::raw_sql("RESET search_path; DROP FUNCTION public.clock_timestamp()")
        .execute(&mut *pg)
        .await
        .expect("restore clock");
    assert_eq!(count(pg, "SELECT count(*) FROM patient_data").await, 0);
    assert_eq!(
        count(pg, "SELECT count(*) FROM list_options").await,
        seeded_options
    );
    assert_eq!(positions(pg).await, next_ids);
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_MYSQL_URL and OPENEMR_TEST_DATABASE_URL"]
async fn an_import_copies_the_site_or_nothing() {
    let own = OwnSource::make().await;
    let my_url = own.url.clone();
    let pg_url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let (mut admin, target, target_url, mut pg) = fresh_target(&pg_url).await;

    let tables = openemr_schema::parse_tables(DATABASE_SQL).expect("tables");
    let from = my_url.parse().expect("source url");
    let allow_missing = all_but(&SOURCE_TABLES);
    let seeded_options = count(&mut pg, "SELECT count(*) FROM list_options").await;
    assert!(seeded_options > 100);

    let my = source(&my_url, true).await;
    a_changed_target_is_refused(&my_url, &target_url, &mut pg).await;

    // MG3.4: a refused value stops the run, naming the row; nothing is written,
    // though lang_languages and list_options were emptied and copied before
    // patient_data. The next ids are as they were too.
    let next_ids = positions(&mut pg).await;
    match run::run(&from, &mut pg, &tables, &allow_missing).await {
        Err(Error::Refused {
            table, column, key, ..
        }) => {
            assert_eq!(
                (table.as_str(), column.as_str(), key.as_str()),
                ("patient_data", "fname", "41")
            );
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert_eq!(
        count(&mut pg, "SELECT count(*) FROM list_options").await,
        seeded_options
    );
    assert_eq!(count(&mut pg, "SELECT count(*) FROM patient_data").await, 0);
    assert_eq!(positions(&mut pg).await, next_ids);
    drop(my);

    let my = source(&my_url, false).await;
    final_clock_failure_rolls_back(&from, &mut pg, &tables, &allow_missing).await;

    // The command's import (MG3.17): its checks, then the run.
    let report = openemr_migrate::cli::import(&my_url, &target_url, &allow_missing)
        .await
        .expect("import");
    assert!(report.source.contains(":***@"), "{}", report.source);
    assert!(report.started.ends_with('Z') && report.finished >= report.started);
    assert_eq!(report.version, (589, 15));
    assert_eq!(report.tables["list_options"].rows, 2502);
    assert_eq!(report.tables["patient_data"].rows, 1);
    assert_eq!(
        report.tables["patient_data"].zero_dates.get("dob"),
        Some(&1)
    );
    assert!(report.not_in_source.contains(&"form_encounter".to_owned()));
    assert!(
        report
            .to_string()
            .contains("dob: 1 zero dates made NULL (MG3.10)")
    );
    // MG3.5: the seeded rows gave way to the site's: 2502 rows, three
    // batches of BATCH (1000), so the streamed copy flushes mid-table.
    assert_eq!(
        count(&mut pg, "SELECT count(*) FROM list_options").await,
        2502
    );
    assert_eq!(
        count(
            &mut pg,
            "SELECT count(*) FROM version WHERE v_database = 589 AND v_major = 8"
        )
        .await,
        1
    );
    let (fname, dob_null, uuid): (String, bool, String) =
        sqlx::query_as("SELECT fname, dob IS NULL, uuid::text FROM patient_data WHERE id = 41")
            .fetch_one(&mut pg)
            .await
            .expect("patient");
    assert_eq!(
        (fname.as_str(), dob_null, uuid.as_str()),
        ("Ada", true, "01020304-0506-0708-090a-0b0c0d0e0f10")
    );
    let site = make_site();
    documents_are_checked(&my_url, &target_url, &site).await;
    verifier_sees_a_change(&my_url, &target_url, &site, &mut pg).await;
    // MG3.6: the next patient gets an id past the copied one.
    let next: i64 = sqlx::query_scalar("INSERT INTO patient_data (pid) VALUES (8) RETURNING id")
        .fetch_one(&mut pg)
        .await
        .expect("next");
    assert_eq!(next, 42);
    // MG3.1: the target now holds a site, so a second run is refused.
    match run::run(&from, &mut pg, &tables, &allow_missing).await {
        // The first non-empty table in schema order.
        Err(Error::TargetNotEmpty(table)) => assert_eq!(table, "documents"),
        other => panic!("expected the target refused, got {other:?}"),
    }

    schema_is_checked(&my_url, &target_url, &mut pg).await;

    drop(pg);
    drop(my);
    own.gone().await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE {target} WITH (FORCE)"
    )))
    .execute(&mut admin)
    .await
    .expect("drop database");
    std::fs::remove_dir_all(site).expect("remove site");
}
