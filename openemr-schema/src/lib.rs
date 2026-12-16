//! Generates PostgreSQL 19 DDL from OpenEMR's MySQL `database.sql`.
//!
//! The rules are `spec/schema/index.md` (`SC2`). The translator is strict:
//! a type, attribute, key form, or table option it does not map is an error
//! naming the table and column, never a silent skip (`SC2.2`).
//!
//! ```
//! use openemr_schema::{DATABASE_SQL, generate};
//!
//! let ddl = generate(DATABASE_SQL, &["globals"]).unwrap();
//! assert!(ddl.contains("CREATE TABLE"));
//! assert!(ddl.contains("globals"));
//!
//! // A table that is not in the source is an error, not an empty answer.
//! assert!(generate(DATABASE_SQL, &["no_such_table"]).is_err());
//! ```

mod gacl;
mod lex;
mod parse;
mod pg;

pub use gacl::default_acl;

/// OpenEMR 8.6.0's `sql/database.sql`, the source the translator reads
/// (`upstream/README.md` says where it came from).
pub const DATABASE_SQL: &str = include_str!("../upstream/database.sql");
pub use parse::{
    Column, DefaultValue, Insert, Key, KeyKind, KeyPart, SqlType, Table, TypeArg, Value,
    parse_inserts, parse_tables,
};
pub use pg::{HEADER, ValueKind, rows_to_postgresql, to_postgresql, value_kind};

/// Why the input could not be translated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    /// The 1-based line in the input where the problem is.
    pub line: usize,
    /// What is wrong, naming the table and column where there is one.
    pub message: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for Error {}

/// Parse `source` and translate the named tables, in source order.
///
/// # Errors
///
/// When `source` cannot be parsed, a named table is not in it, or a table
/// uses something `SC2` does not map.
pub fn generate(source: &str, tables: &[&str]) -> Result<String, Error> {
    let parsed = parse_tables(source)?;
    for name in tables {
        if !parsed
            .iter()
            .any(|table| table.name.eq_ignore_ascii_case(name))
        {
            return Err(Error {
                line: 0,
                message: format!("table {name} is not in the source"),
            });
        }
    }
    let chosen: Vec<Table> = parsed
        .into_iter()
        .filter(|table| {
            tables.is_empty()
                || tables
                    .iter()
                    .any(|name| table.name.eq_ignore_ascii_case(name))
        })
        .collect();
    to_postgresql(&chosen)
}

/// Translate the rows `source` inserts into the named tables, or into every
/// table when `tables` is empty, to PostgreSQL (`SC2.18`–`SC2.21`),
/// in source order.
///
/// # Errors
///
/// When `source` cannot be parsed, a named table is not in it, or a row
/// uses something `SC2` does not map.
pub fn generate_rows(source: &str, tables: &[&str]) -> Result<String, Error> {
    let parsed = parse_tables(source)?;
    for name in tables {
        if !parsed
            .iter()
            .any(|table| table.name.eq_ignore_ascii_case(name))
        {
            return Err(Error {
                line: 0,
                message: format!("table {name} is not in the source"),
            });
        }
    }
    let inserts: Vec<Insert> = parse_inserts(source)?
        .into_iter()
        .filter(|insert| {
            tables.is_empty()
                || tables
                    .iter()
                    .any(|name| insert.table.eq_ignore_ascii_case(name))
        })
        .collect();
    rows_to_postgresql(&parsed, &inserts)
}
