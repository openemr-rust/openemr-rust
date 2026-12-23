//! One import (`MG3.1`–`MG3.6`, `MG3.15`): checks, then every table copied
//! in one PostgreSQL transaction, then the report.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use futures_util::TryStreamExt as _;
use openemr_schema::Table;
use sqlx::mysql::{MySqlConnectOptions, MySqlConnection};
use sqlx::{AssertSqlSafe, Connection as _, PgConnection, PgTransaction};

use crate::convert::{Counted, Refused, Source, convert};
use crate::version::WrongVersion;
use crate::{mysql, postgres, schema, shape};

/// What stops a run (`MG3.4`). The target is left as it was.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Reading the source failed.
    #[error(transparent)]
    Source(#[from] mysql::Error),
    /// Reading one table of the source failed.
    #[error("reading {0} from the source: {1}")]
    SourceTable(String, mysql::Error),
    /// Writing the target failed, or PostgreSQL refused a value.
    #[error("the target: {0}")]
    Target(#[from] sqlx::Error),
    /// `MG3.2`.
    #[error(transparent)]
    Version(#[from] WrongVersion),
    /// `MG3.17`: a connection without the transport security it needs.
    #[error("{0}")]
    Transport(String),
    /// `MG3.1`: the target is not this build's schema.
    #[error("{0} (MG3.1)")]
    TargetSchema(String),
    /// A schema table the importer has no rules for.
    #[error("the schema: {0}")]
    Schema(String),
    /// `MG3.1`: the target holds rows in a table the migrations do not seed.
    #[error(
        "the target already holds rows in {0}; import only into a newly migrated database (MG3.1)"
    )]
    TargetNotEmpty(String),
    /// `MG3.5`: a source table this schema does not have.
    #[error("the source has table {0}, which this schema does not have (MG3.5)")]
    UnknownSourceTable(String),
    /// `MG3.5`: source columns this schema does not have, each as
    /// `table.column`.
    #[error(
        "the source has columns which this schema does not have, and which would be lost: {} (MG3.5)",
        .0.join(", ")
    )]
    ExtraColumns(Vec<String>),
    /// `MG3.5`: schema tables the source does not show, not allowed to be
    /// missing.
    #[error(
        "the source does not have these tables, or its account may not read them: {}; grant SELECT on them, or name each with --allow-missing (MG3.5)",
        .0.join(", ")
    )]
    MissingSourceTables(Vec<String>),
    /// `MG3.4`: a value no rule converts.
    #[error("{table}.{column}, row {key}: {reason}")]
    Refused {
        /// The source table.
        table: String,
        /// The column whose value was refused.
        column: String,
        /// The row's primary key values, or its position in a table
        /// without one.
        key: String,
        /// Why the value was refused.
        reason: Refused,
    },
}

/// One table's part of the report (`MG3.15`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableReport {
    /// Rows copied.
    pub rows: u64,
    /// Per column, zero dates made `NULL` (`MG3.10`).
    pub zero_dates: BTreeMap<String, u64>,
    /// Per column, empty or all-zero UUIDs made `NULL` (`MG3.12`).
    pub zero_uuids: BTreeMap<String, u64>,
}

/// The report (`MG3.15`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// The source, its password left out.
    pub source: String,
    /// The target, its password left out.
    pub target: String,
    /// When the run started and finished, UTC, by the target's clock.
    pub started: String,
    /// When the run finished, as `started`.
    pub finished: String,
    /// `v_database` and `v_acl`.
    pub version: (i64, i64),
    /// Each copied table, by name.
    pub tables: BTreeMap<String, TableReport>,
    /// Schema tables the source does not have, which the operator allowed,
    /// left as the migrations made them (`MG3.5`).
    pub not_in_source: Vec<String>,
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "source: {}", self.source)?;
        writeln!(f, "target: {}", self.target)?;
        writeln!(f, "started: {}", self.started)?;
        writeln!(f, "finished: {}", self.finished)?;
        writeln!(
            f,
            "source version: v_database {}, v_acl {}",
            self.version.0, self.version.1
        )?;
        for (name, t) in &self.tables {
            writeln!(f, "{name}: {} rows", t.rows)?;
            for (column, n) in &t.zero_dates {
                writeln!(f, "  {column}: {n} zero dates made NULL (MG3.10)")?;
            }
            for (column, n) in &t.zero_uuids {
                writeln!(f, "  {column}: {n} empty UUIDs made NULL (MG3.12)")?;
            }
        }
        for name in &self.not_in_source {
            writeln!(f, "{name}: not in the source; left as migrated (MG3.5)")?;
        }
        Ok(())
    }
}

/// The tables the migrations seed (`MG3.1`): those `database.sql` inserts
/// rows into (`SC2.18`), the ACL tables (`AC4.8`), and `version`
/// (`SC2.22`).
///
/// # Errors
///
/// The schema's error when `database_sql` does not parse.
pub fn seeded_tables(database_sql: &str) -> Result<BTreeSet<String>, openemr_schema::Error> {
    let mut seeded: BTreeSet<String> = openemr_schema::parse_inserts(database_sql)?
        .into_iter()
        .map(|i| i.table.to_ascii_lowercase())
        .collect();
    for table in openemr_schema::parse_tables(database_sql)? {
        let name = table.name.to_ascii_lowercase();
        if name.starts_with("gacl_") || name == "version" {
            seeded.insert(name);
        }
    }
    Ok(seeded)
}

/// `MG3.1`: every schema table the migrations do not seed is empty.
async fn check_target(
    pg: &mut PgConnection,
    tables: &[Table],
    seeded: &BTreeSet<String>,
) -> Result<(), Error> {
    for table in tables {
        let name = table.name.to_ascii_lowercase();
        if seeded.contains(&name) {
            continue;
        }
        let sql = format!("SELECT EXISTS (SELECT 1 FROM {})", postgres::ident(&name));
        let any: bool = sqlx::query_scalar(AssertSqlSafe(sql))
            .fetch_one(&mut *pg)
            .await?;
        if any {
            return Err(Error::TargetNotEmpty(name));
        }
    }
    Ok(())
}

/// The columns that name a row (`MG3.4`): the primary key; for a table
/// without one, its identity column; otherwise none.
#[must_use]
pub fn key_columns(table: &Table) -> Vec<usize> {
    let position_of = |name: &str| {
        table
            .columns
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(name))
    };
    let mut key: Vec<usize> = table
        .keys
        .iter()
        .find(|k| k.kind == openemr_schema::KeyKind::Primary)
        .map_or_else(
            || {
                table
                    .columns
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.primary)
                    .map(|(i, _)| i)
                    .collect()
            },
            |k| {
                k.parts
                    .iter()
                    .filter_map(|p| position_of(&p.column))
                    .collect()
            },
        );
    if key.is_empty() {
        key.extend(table.columns.iter().position(|c| c.auto_increment));
    }
    key
}

/// The primary key's values of `row`; for a table without one (OpenEMR's
/// `patient_data`, among others), its identity column's; otherwise its
/// position (`MG3.4`).
fn row_key(table: &Table, row: &[Source], position: usize) -> String {
    let primary = key_columns(table);
    if primary.is_empty() {
        return format!("#{}", position + 1);
    }
    primary
        .iter()
        .map(|&i| match &row[i] {
            Source::Signed(n) => n.to_string(),
            Source::Unsigned(n) => n.to_string(),
            Source::Bytes(b) => String::from_utf8_lossy(b).into_owned(),
            other => format!("{other:?}"),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Copy `table` in the run's transaction: emptied, then streamed, one
/// [`postgres::Batch`] in memory at a time (`MG3.18`).
async fn copy_table(
    source: &mut MySqlConnection,
    tx: &mut PgTransaction<'_>,
    table: &Table,
    name: &str,
) -> Result<TableReport, Error> {
    let columns = schema::columns(table).map_err(|e| Error::Schema(e.to_string()))?;
    let kinds: Vec<_> = columns.iter().map(|c| c.kind.clone()).collect();
    let mut part = TableReport::default();
    postgres::empty(&mut *tx, table).await?;
    let sql = mysql::select_sql(table, &kinds);
    let mut stream = sqlx::query(AssertSqlSafe(sql)).fetch(source);
    let mut batch = postgres::Batch::default();
    let mut position = 0;
    let in_table = |e: mysql::Error| Error::SourceTable(name.to_owned(), e);
    while let Some(fetched) = stream.try_next().await.map_err(|e| in_table(e.into()))? {
        let row = mysql::decode(&fetched, table, &kinds).map_err(in_table)?;
        let mut converted = Vec::with_capacity(row.len());
        for ((value, column), definition) in row.iter().zip(&columns).zip(&table.columns) {
            let (target, counted) =
                convert(column, value.clone()).map_err(|reason| Error::Refused {
                    table: name.to_owned(),
                    column: definition.name.to_ascii_lowercase(),
                    key: row_key(table, &row, position),
                    reason,
                })?;
            let tally = match counted {
                Some(Counted::ZeroDate) => Some(&mut part.zero_dates),
                Some(Counted::ZeroUuid) => Some(&mut part.zero_uuids),
                None => None,
            };
            if let Some(tally) = tally {
                *tally
                    .entry(definition.name.to_ascii_lowercase())
                    .or_default() += 1;
            }
            converted.push(target);
        }
        position += 1;
        if let Some(full) = batch.push(converted) {
            part.rows += postgres::insert(&mut *tx, table, &full).await?;
        }
    }
    drop(stream);
    part.rows += postgres::insert(&mut *tx, table, &batch.take()).await?;
    postgres::move_identities(&mut *tx, table).await?;
    Ok(part)
}

/// Run one import: the source at `from` into `pg`, for the schema
/// `tables`, of which `seeded` are the tables the migrations seed and
/// `allow_missing` those (lower case) the source may lack (`MG3.5`).
///
/// # Errors
///
/// [`Error`] for anything that stops the run; nothing is then written.
pub async fn run(
    from: &MySqlConnectOptions,
    pg: &mut PgConnection,
    tables: &[Table],
    seeded: &BTreeSet<String>,
    allow_missing: &BTreeSet<String>,
) -> Result<Report, Error> {
    let mut source = mysql::connect_with(from).await?;
    mysql::snapshot(&mut source).await?;
    let version = mysql::version(&mut source).await?;
    crate::version::check(version.0, version.1)?;
    let shape = shape::read(&mut source, tables, allow_missing).await?;
    if !shape.missing.is_empty() {
        return Err(Error::MissingSourceTables(shape.missing));
    }
    mysql::check_charsets(&mut source, tables).await?;
    let mut report = Report {
        version,
        not_in_source: shape.allowed,
        ..Report::default()
    };
    let mut tx = pg.begin().await?;
    check_target(&mut tx, tables, seeded).await?;
    for table in tables {
        let name = table.name.to_ascii_lowercase();
        if shape.present.contains(&name) {
            let part = copy_table(&mut source, &mut tx, table, &name).await?;
            report.tables.insert(name, part);
        }
    }
    tx.commit().await?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seeded_tables_are_found_in_database_sql() {
        let seeded = seeded_tables(openemr_schema::DATABASE_SQL).expect("seeded");
        for name in [
            "list_options",
            "version",
            "gacl_aro_groups",
            "registry",
            "lang_languages",
        ] {
            assert!(seeded.contains(name), "{name}");
        }
        // `globals` is written by OpenEMR's installer, not `database.sql`.
        for name in ["patient_data", "log", "form_encounter", "globals"] {
            assert!(!seeded.contains(name), "{name}");
        }
    }

    #[test]
    fn a_row_is_named_by_its_primary_key_or_position() {
        let t = &openemr_schema::parse_tables(
            "CREATE TABLE t (a int, b varchar(3), PRIMARY KEY (a, b));",
        )
        .expect("parse")[0];
        assert_eq!(
            row_key(t, &[Source::Signed(7), Source::Bytes(b"x".to_vec())], 0),
            "7, x"
        );
        let i = &openemr_schema::parse_tables(
            "CREATE TABLE i (a int, id bigint NOT NULL auto_increment, KEY id (id));",
        )
        .expect("parse")[0];
        assert_eq!(
            row_key(i, &[Source::Signed(1), Source::Signed(41)], 0),
            "41"
        );
        let n = &openemr_schema::parse_tables("CREATE TABLE n (a int);").expect("parse")[0];
        assert_eq!(row_key(n, &[Source::Signed(7)], 4), "#5");
    }
}
