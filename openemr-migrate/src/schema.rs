//! Each source column's conversion rules, from the schema's own mapping
//! (`SC2.6`, `SC2.8`), so the importer and the generated schema agree.

use openemr_schema::{Table, ValueKind, value_kind};

use crate::convert::{Column, Kind};

/// The columns of `table`, in order, each as [`crate::convert`] takes it.
///
/// # Errors
///
/// The schema's error for a type it does not map.
pub fn columns(table: &Table) -> Result<Vec<Column>, openemr_schema::Error> {
    table
        .columns
        .iter()
        .map(|c| {
            let (kind, nullable) = value_kind(table, c)?;
            let kind = match kind {
                ValueKind::Integer => Kind::Integer,
                ValueKind::Decimal => Kind::Decimal,
                ValueKind::Float => Kind::Float,
                ValueKind::Text(max) => Kind::Text(max),
                ValueKind::Enum(values) => Kind::Enum(values),
                ValueKind::Uuid => Kind::Uuid,
                ValueKind::Bytes => Kind::Binary,
                ValueKind::Date => Kind::Date,
                ValueKind::Time => Kind::Time,
                ValueKind::DateTime => Kind::DateTime,
                ValueKind::Timestamp => Kind::Timestamp,
            };
            Ok(Column { kind, nullable })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = include_str!("../../openemr-schema/upstream/database.sql");

    #[test]
    fn every_column_of_database_sql_has_rules() {
        let tables = openemr_schema::parse_tables(SOURCE).expect("parse");
        assert_eq!(tables.len(), 297);
        let mut count = 0;
        for table in &tables {
            count += columns(table).expect(&table.name).len();
        }
        assert!(count > 3000, "{count} columns");
    }

    #[test]
    fn kinds_and_nullability_follow_the_schema() {
        let t = &openemr_schema::parse_tables(
            "CREATE TABLE t (id int NOT NULL, `uuid` binary(16) DEFAULT NULL, d date, s varchar(4) NOT NULL, e enum('a','b'), z timestamp NULL, PRIMARY KEY (id));",
        )
        .expect("parse")[0];
        let cols = columns(t).expect("columns");
        assert_eq!(
            cols[0],
            Column {
                kind: Kind::Integer,
                nullable: false
            }
        );
        assert_eq!(
            cols[1],
            Column {
                kind: Kind::Uuid,
                nullable: true
            }
        );
        assert_eq!(
            cols[2],
            Column {
                kind: Kind::Date,
                nullable: true
            }
        );
        assert_eq!(
            cols[3],
            Column {
                kind: Kind::Text(Some(4)),
                nullable: false
            }
        );
        assert_eq!(cols[4].kind, Kind::Enum(vec!["a".into(), "b".into()]));
        assert_eq!(cols[5].kind, Kind::Timestamp);
    }
}
