//! OpenEMR 8.6.0's own database, imported and verified (`MG3`): every
//! table of `database.sql` with its seed rows, plus
//! `example_patient_data.sql`, loaded into MySQL or MariaDB as OpenEMR's
//! installer loads them, then copied into a newly migrated PostgreSQL
//! database by the command's import, then verified.

use std::collections::BTreeSet;

use sqlx::Connection as _;

const DATABASE_SQL: &str = include_str!("../../openemr-schema/upstream/database.sql");
const EXAMPLE_PATIENTS: &str =
    include_str!("../../openemr-schema/upstream/example_patient_data.sql");

/// Drop every table of the source database.
async fn drop_all(my: &mut sqlx::mysql::MySqlConnection) {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT CAST(table_name AS CHAR) FROM information_schema.tables WHERE table_schema = DATABASE()",
    )
    .fetch_all(&mut *my)
    .await
    .expect("tables");
    for table in tables {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("DROP TABLE `{table}`")))
            .execute(&mut *my)
            .await
            .expect("drop");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_MYSQL_URL and OPENEMR_TEST_DATABASE_URL"]
async fn openemr_s_own_database_imports_and_verifies() {
    let my_url = std::env::var("OPENEMR_TEST_MYSQL_URL").expect("OPENEMR_TEST_MYSQL_URL");
    let pg_url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");

    let mut my = openemr_migrate::mysql::connect(&my_url)
        .await
        .expect("mysql");
    sqlx::raw_sql("SET SESSION sql_mode = ''")
        .execute(&mut my)
        .await
        .expect("mode");
    drop_all(&mut my).await;
    sqlx::raw_sql(DATABASE_SQL)
        .execute(&mut my)
        .await
        .expect("database.sql");
    sqlx::raw_sql(EXAMPLE_PATIENTS)
        .execute(&mut my)
        .await
        .expect("example patients");
    // As Installer::add_version_info does (SC2.22).
    sqlx::raw_sql(
        "UPDATE version SET v_major = 8, v_minor = 6, v_patch = 0, v_database = 589, v_acl = 15",
    )
    .execute(&mut my)
    .await
    .expect("version");

    let target = format!("mg3_fixture_{}", std::process::id());
    let mut admin = sqlx::PgConnection::connect(&pg_url)
        .await
        .expect("postgres");
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE {target}")))
        .execute(&mut admin)
        .await
        .expect("create database");
    let (base, _) = pg_url.rsplit_once('/').expect("database in url");
    let target_url = format!("{base}/{target}");
    let mut pg = sqlx::PgConnection::connect(&target_url)
        .await
        .expect("target");
    openemr_db::MIGRATOR.run(&mut pg).await.expect("migrate");

    // MG3.5: a whole OpenEMR database needs no table allowed missing.
    let none_missing = BTreeSet::new();
    let report = openemr_migrate::cli::import(&my_url, &target_url, &none_missing)
        .await
        .expect("import");
    assert_eq!(report.tables["patient_data"].rows, 14);
    assert!(
        report.tables.len() > 250,
        "{} tables copied",
        report.tables.len()
    );
    assert!(report.tables["list_options"].rows > 1000);
    let patients: i64 = sqlx::query_scalar("SELECT count(*) FROM patient_data")
        .fetch_one(&mut pg)
        .await
        .expect("patients");
    assert_eq!(patients, 14);

    let site = std::env::temp_dir().join(format!("mg3_fixture_site_{}", std::process::id()));
    std::fs::create_dir_all(&site).expect("site");
    let verified = openemr_migrate::cli::verify(&my_url, &target_url, &none_missing, &site)
        .await
        .expect("verify");
    assert!(verified.passed(), "{verified}");
    assert_eq!(verified.tables.len(), report.tables.len());

    drop(pg);
    drop_all(&mut my).await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE {target} WITH (FORCE)"
    )))
    .execute(&mut admin)
    .await
    .expect("drop database");
    std::fs::remove_dir_all(site).expect("remove site");
}
