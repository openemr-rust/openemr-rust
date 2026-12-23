//! A newly migrated target.

use sqlx::Connection as _;

/// A database newly made by this project's migrations: the server's admin
/// connection, the database's name and URL, and a connection to it.
pub async fn fresh_target(
    pg_url: &str,
) -> (sqlx::PgConnection, String, String, sqlx::PgConnection) {
    let target = format!("mg3_run_{}", std::process::id());
    let mut admin = sqlx::PgConnection::connect(pg_url).await.expect("postgres");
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
    (admin, target, target_url, pg)
}
