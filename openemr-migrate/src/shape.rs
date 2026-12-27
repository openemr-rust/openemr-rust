//! What the source holds beside what the schema expects (`MG3.5`), read
//! before any table is copied or compared: a table or column that would be
//! left behind stops the run instead of passing unseen.

use std::collections::{BTreeMap, BTreeSet};

use openemr_schema::Table;
use sqlx::mysql::MySqlConnection;
use sqlx::{AssertSqlSafe, Row as _};

use crate::mysql;
use crate::run::Error;

/// The source's tables, sorted by what is done with them.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Shape {
    /// The source's base tables, lower case; each is a schema table.
    pub present: BTreeSet<String>,
    /// Schema tables the source does not show and the operator allowed to
    /// be missing.
    pub allowed: Vec<String>,
    /// The other schema tables the source does not show.
    pub missing: Vec<String>,
}

/// The source's base tables, lower case.
async fn source_tables(conn: &mut MySqlConnection) -> Result<BTreeSet<String>, Error> {
    let rows = sqlx::query(
        "SELECT CAST(table_name AS BINARY) FROM information_schema.tables
          WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE'",
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(mysql::Error::from)?;
    let mut names = BTreeMap::new();
    for row in rows {
        let name =
            String::from_utf8_lossy(&row.try_get::<Vec<u8>, _>(0).map_err(mysql::Error::from)?)
                .into_owned();
        if let Some(first) = names.insert(name.to_ascii_lowercase(), name.clone()) {
            return Err(Error::Schema(format!(
                "source tables {first} and {name} have the same normalized name (MG3.5)"
            )));
        }
    }
    Ok(names.into_keys().collect())
}

/// Shared source prerequisites for import and comparison (MG3.2, MG3.8, MG3.16).
pub(crate) async fn checked(
    source: &mut MySqlConnection,
    tables: &[Table],
    allow: &BTreeSet<String>,
) -> Result<((i64, i64), Shape), Error> {
    mysql::snapshot(source).await?;
    let version = mysql::version(source).await?;
    crate::version::check(version.0, version.1)?;
    let shape = read(source, tables, allow).await?;
    mysql::check_charsets(source, tables).await?;
    Ok((version, shape))
}

/// Every column of the source's database, as (table, column), in order.
async fn source_columns(conn: &mut MySqlConnection) -> Result<Vec<(String, String)>, mysql::Error> {
    let rows = sqlx::query(
        "SELECT CAST(table_name AS BINARY), CAST(column_name AS BINARY)
           FROM information_schema.columns
          WHERE table_schema = DATABASE() ORDER BY table_name, ordinal_position",
    )
    .fetch_all(&mut *conn)
    .await?;
    let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
    rows.into_iter()
        .map(|r| Ok((text(r.try_get(0)?), text(r.try_get(1)?))))
        .collect()
}

/// The columns of `source` its schema table does not have, each as
/// `table.column`. MySQL compares column names without regard to case.
fn extra_columns(
    source: &[(String, String)],
    present: &BTreeSet<String>,
    tables: &[Table],
) -> Vec<String> {
    let known: BTreeMap<String, BTreeSet<String>> = tables
        .iter()
        .map(|t| {
            let columns = t.columns.iter().map(|c| c.name.to_ascii_lowercase());
            (t.name.to_ascii_lowercase(), columns.collect())
        })
        .collect();
    source
        .iter()
        .filter(|(table, column)| {
            let table = table.to_ascii_lowercase();
            present.contains(&table)
                && known
                    .get(&table)
                    .is_some_and(|columns| !columns.contains(&column.to_ascii_lowercase()))
        })
        .map(|(table, column)| format!("{table}.{column}"))
        .collect()
}

/// Sort the schema's tables by whether the source has them.
fn sort(present: BTreeSet<String>, tables: &[Table], allow: &BTreeSet<String>) -> Shape {
    let (allowed, missing) = tables
        .iter()
        .map(|t| t.name.to_ascii_lowercase())
        .filter(|name| !present.contains(name))
        .partition(|name| allow.contains(name));
    Shape {
        present,
        allowed,
        missing,
    }
}

/// Read the source's shape. `allow` holds the tables (lower case) the
/// operator allowed to be missing.
///
/// `information_schema` does not show a column the account may not read, so
/// each table is also asked for all its columns, without a row: the server
/// then refuses, naming the table.
///
/// # Errors
///
/// [`Error::UnknownSourceTable`] or [`Error::ExtraColumns`] for what the
/// schema does not have; [`Error::SourceTable`] for a table with a column the
/// account may not read.
pub(crate) async fn read(
    conn: &mut MySqlConnection,
    tables: &[Table],
    allow: &BTreeSet<String>,
) -> Result<Shape, Error> {
    let present = source_tables(conn).await?;
    let known: BTreeSet<String> = tables.iter().map(|t| t.name.to_ascii_lowercase()).collect();
    if let Some(unknown) = present.iter().find(|t| !known.contains(*t)) {
        return Err(Error::UnknownSourceTable(unknown.clone()));
    }
    let extra = extra_columns(&source_columns(conn).await?, &present, tables);
    if !extra.is_empty() {
        return Err(Error::ExtraColumns(extra));
    }
    for table in tables {
        let name = table.name.to_ascii_lowercase();
        if present.contains(&name) {
            let sql = format!("SELECT * FROM {} LIMIT 0", mysql::quote(&table.name));
            sqlx::raw_sql(AssertSqlSafe(sql))
                .execute(&mut *conn)
                .await
                .map_err(|e| Error::SourceTable(name, e.into()))?;
        }
    }
    Ok(sort(present, tables, allow))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema() -> Vec<Table> {
        openemr_schema::parse_tables(
            "CREATE TABLE one (id int, fName varchar(3)); CREATE TABLE two (id int);",
        )
        .expect("parse")
    }

    fn names(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|&n| n.to_owned()).collect()
    }

    #[test]
    fn every_extra_column_is_named_with_its_table() {
        let source = [
            ("one", "ID"),
            ("one", "fname"),
            ("one", "tribal_id"),
            ("two", "id"),
            ("two", "fName"),
            ("a_view", "x"),
        ]
        .map(|(t, c)| (t.to_owned(), c.to_owned()));
        assert_eq!(
            extra_columns(&source, &names(&["one", "two"]), &schema()),
            ["one.tribal_id", "two.fName"]
        );
    }

    #[test]
    fn a_missing_table_is_allowed_only_by_name() {
        let shape = sort(names(&["one"]), &schema(), &names(&[]));
        assert_eq!((shape.missing, shape.allowed), (vec!["two".into()], vec![]));
        let shape = sort(names(&["one"]), &schema(), &names(&["one", "two"]));
        assert_eq!((shape.missing, shape.allowed), (vec![], vec!["two".into()]));
    }
}
