//! What the live import tests share: a source made of some of OpenEMR's own
//! tables.

use std::collections::BTreeSet;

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
