//! What the live import tests share: a source made of some of OpenEMR's own
//! tables, and a newly migrated target.

use std::collections::BTreeSet;

use sqlx::Connection as _;

pub const DATABASE_SQL: &str = include_str!("../../../openemr-schema/upstream/database.sql");

/// One `CREATE TABLE` of `database.sql`, as OpenEMR's installer runs it.
pub fn ddl(name: &str) -> &'static str {
    let start = [
        format!("CREATE TABLE `{name}` ("),
        format!("CREATE TABLE {name} ("),
    ]
    .iter()
    .find_map(|head| DATABASE_SQL.find(head.as_str()))
    .expect("table in database.sql");
    let engine = start + DATABASE_SQL[start..].find("ENGINE").expect("ENGINE");
    let end = engine + DATABASE_SQL[engine..].find(';').expect(";");
    &DATABASE_SQL[start..=end]
}

/// Every schema table but `present`: what a source holding only `present`
/// must be allowed to lack (`MG3.5`).
pub fn all_but(present: &[&str]) -> BTreeSet<String> {
    openemr_schema::parse_tables(DATABASE_SQL)
        .expect("tables")
        .iter()
        .map(|t| t.name.to_ascii_lowercase())
        .filter(|name| !present.contains(&name.as_str()))
        .collect()
}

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
