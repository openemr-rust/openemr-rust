//! What the command does with a source that holds more or less than the
//! schema (`MG3.5`, `MG3.16`, `MG3.17`), and with rows too large to go a
//! thousand at a time (`MG3.18`): the command itself, by its exit status and
//! what it prints.

use std::path::Path;
use std::process::Command;

use sqlx::mysql::MySqlConnection;

mod common;
use common::{all_but, ddl};
mod fresh_target;
use fresh_target::fresh_target;
mod own_source;
use own_source::OwnSource;

/// The source's tables, but for `prescriptions`, which comes and goes.
const KEPT: [&str; 4] = ["version", "patient_data", "documents", "api_log"];
/// A custom field's value, which must never be printed.
const VALUE: &str = "synthetic-custom-value";

struct Ends {
    source: String,
    target: String,
}

impl Ends {
    /// Run the command, with every table allowed missing but `present`: its
    /// exit status, standard output and standard error.
    fn run(&self, verb: &[&str], present: &[&str], site: &Path) -> (i32, String, String) {
        let allowed = all_but(present);
        let output = Command::new(env!("CARGO_BIN_EXE_openemr-migrate"))
            .args(verb)
            .args(allowed.iter().flat_map(|t| ["--allow-missing", t.as_str()]))
            .env("OPENEMR_MIGRATE_SOURCE_URL", &self.source)
            .env("OPENEMR_MIGRATE_TARGET_URL", &self.target)
            .env("OPENEMR_MIGRATE_SITE_DIR", site)
            .output()
            .expect("openemr-migrate");
        (
            output.status.code().expect("exit status"),
            String::from_utf8(output.stdout).expect("stdout"),
            String::from_utf8(output.stderr).expect("stderr"),
        )
    }
}

async fn execute(my: &mut MySqlConnection, sql: String) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(my)
        .await
        .expect("source");
}

/// One synthetic patient, and 1000 `api_log` rows of 280,000 characters:
/// 280 MB, more than PostgreSQL holds in one `jsonb` array.
async fn make_source(url: &str) -> MySqlConnection {
    let mut my = openemr_migrate::mysql::connect(url).await.expect("mysql");
    execute(&mut my, "SET SESSION sql_mode = ''".into()).await;
    for name in KEPT.iter().chain(&["prescriptions"]) {
        execute(&mut my, ddl(name).into()).await;
    }
    execute(
        &mut my,
        "INSERT INTO version (v_major, v_minor, v_database, v_acl) VALUES (8, 6, 589, 15);
         INSERT INTO patient_data (id, pid, fname, lname) VALUES (41, 7, 'Ada', 'Lovelace');
         INSERT INTO api_log (log_id, user_id, patient_id, ip_address, method, request, response)
           WITH RECURSIVE n AS (SELECT 1 AS i UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
           SELECT i, 1, 7, '192.0.2.1', 'GET', '/', REPEAT('x', 280000) FROM n;"
            .into(),
    )
    .await;
    my
}

/// MG3.5: columns the schema does not have stop both commands, all of them
/// named, no value printed, nothing written.
async fn extra_columns_stop_both(my: &mut MySqlConnection, ends: &Ends, site: &Path) {
    // As OpenEMR's Layout Editor adds a custom field.
    execute(
        my,
        format!(
            "ALTER TABLE patient_data ADD `tribal_id` TEXT;
             UPDATE patient_data SET tribal_id = '{VALUE}';
             ALTER TABLE prescriptions ADD `Custom_Note` TEXT;"
        ),
    )
    .await;
    let present = [&KEPT[..], &["prescriptions"]].concat();
    for verb in [&[][..], &["verify"]] {
        let (status, out, err) = ends.run(verb, &present, site);
        assert_eq!((status, out.as_str()), (1, ""), "{err}");
        assert!(
            err.contains("patient_data.tribal_id, prescriptions.Custom_Note (MG3.5)"),
            "{err}"
        );
        assert!(!err.contains(VALUE), "{err}");
    }
    execute(
        my,
        "ALTER TABLE patient_data DROP tribal_id; ALTER TABLE prescriptions DROP Custom_Note;"
            .into(),
    )
    .await;
}

/// MG3.5, MG3.16: a missing table stops the import and fails `verify`,
/// named, unless the operator names it. (A table the account may not read
/// looks the same.)
async fn a_missing_table_needs_the_operators_word(
    my: &mut MySqlConnection,
    pg: &mut sqlx::PgConnection,
    ends: &Ends,
    site: &Path,
) {
    execute(my, "DROP TABLE prescriptions".into()).await;
    let with_it = [&KEPT[..], &["prescriptions"]].concat();
    let (status, out, err) = ends.run(&[], &with_it, site);
    assert_eq!((status, out.as_str()), (1, ""), "{err}");
    assert!(
        err.contains("may not read them: prescriptions; grant"),
        "{err}"
    );
    let patients: i64 = sqlx::query_scalar("SELECT count(*) FROM patient_data")
        .fetch_one(pg)
        .await
        .expect("patients");
    assert_eq!(patients, 0, "nothing is written");

    // MG3.18: this import also copies the large rows.
    let (status, out, err) = ends.run(&[], &KEPT, site);
    assert_eq!((status, err.as_str()), (0, ""), "{out}");
    assert!(out.contains("prescriptions: not in the source; left as migrated"));
    assert!(out.contains("api_log: 1000 rows"), "{out}");

    let (status, out, _) = ends.run(&["verify"], &KEPT, site);
    assert_eq!(status, 0, "{out}");
    assert!(out.contains("prescriptions: not in the source, as allowed"));
    assert!(out.ends_with("4 tables compared, 0 differ; 293 not in the source; verified\n"));
    let (status, out, _) = ends.run(&["verify"], &with_it, site);
    assert_eq!(status, 1, "{out}");
    assert!(out.contains("prescriptions: not in the source, or its account may not read it"));
    assert!(out.ends_with("; NOT verified\n"), "{out}");
}

/// MG3.2, MG3.5, MG3.8, MG3.16: check the same prerequisites for both commands.
async fn prerequisites(my: &mut MySqlConnection, ends: &Ends, site: &Path) {
    let present = [&KEPT[..], &["prescriptions"]].concat();
    for (change, reason, undo) in [
        (
            "UPDATE version SET v_acl = 14",
            "v_acl",
            "UPDATE version SET v_acl = 15",
        ),
        (
            "ALTER TABLE patient_data MODIFY fname varchar(255) CHARACTER SET latin1",
            "latin1",
            "ALTER TABLE patient_data MODIFY fname varchar(255) CHARACTER SET utf8mb4",
        ),
    ] {
        execute(my, change.into()).await;
        for verb in [&[][..], &["verify"]] {
            let (status, _, err) = ends.run(verb, &present, site);
            assert_eq!(status, 1);
            assert!(err.contains(reason), "{err}");
        }
        execute(my, undo.into()).await;
    }
    let folding: i64 = sqlx::query_scalar("SELECT CAST(@@lower_case_table_names AS SIGNED)")
        .fetch_one(&mut *my)
        .await
        .expect("table case rules");
    if folding == 0 {
        execute(my, "CREATE TABLE Patient_Data LIKE patient_data".into()).await;
        for verb in [&[][..], &["verify"]] {
            let (status, _, err) = ends.run(verb, &present, site);
            assert_eq!(status, 1);
            assert!(
                err.contains("Patient_Data") && err.contains("patient_data"),
                "{err}"
            );
        }
        execute(my, "DROP TABLE Patient_Data".into()).await;
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_MYSQL_URL and OPENEMR_TEST_DATABASE_URL"]
async fn nothing_is_left_behind_unseen() {
    let own = OwnSource::make().await;
    let my_url = own.url.clone();
    let pg_url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let (mut admin, target, target_url, mut pg) = fresh_target(&pg_url).await;
    let site = tempfile::tempdir().expect("site");
    let ends = Ends {
        source: my_url.clone(),
        target: target_url,
    };
    let mut my = make_source(&my_url).await;

    prerequisites(&mut my, &ends, site.path()).await;
    extra_columns_stop_both(&mut my, &ends, site.path()).await;
    a_missing_table_needs_the_operators_word(&mut my, &mut pg, &ends, site.path()).await;

    drop(pg);
    drop(my);
    own.gone().await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE {target} WITH (FORCE)"
    )))
    .execute(&mut admin)
    .await
    .expect("drop database");
}
