//! The PostgreSQL side (`MG3.4`–`MG3.6`): rows written in the run's
//! transaction, and identities moved past the copied values.
//!
//! Rows go in batches as one JSON array, which `jsonb_populate_recordset`
//! turns into the table's own row type: each value passes through its
//! column type's input function, so PostgreSQL, not this code, decides that
//! a value fits (and refuses one that does not, which stops the run).

use std::fmt::Write as _;

use openemr_schema::Table;
use serde_json::{Map, Value, json};
use sqlx::{AssertSqlSafe, PgConnection};

use crate::convert::{Date, Target, Time};

/// Rows per statement.
pub const BATCH: usize = 1000;

/// A name as the schema writes it (`SC2.4`): lower case, quoted.
#[must_use]
pub fn ident(name: &str) -> String {
    format!("\"{}\"", name.to_ascii_lowercase().replace('"', "\"\""))
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

fn date(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

fn time(t: Time) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:06}",
        t.hour, t.minute, t.second, t.micro
    )
}

/// A value as the text PostgreSQL's input function for its column reads,
/// inside JSON.
#[must_use]
pub fn json_value(value: &Target) -> Value {
    match value {
        Target::Null => Value::Null,
        Target::Int(n) => json!(n),
        Target::Text(s) | Target::Numeric(s) | Target::Float(s) => json!(s),
        Target::Bytes(b) => json!(format!("\\x{}", hex(b))),
        Target::Uuid(u) => {
            let h = hex(u);
            json!(format!(
                "{}-{}-{}-{}-{}",
                &h[0..8],
                &h[8..12],
                &h[12..16],
                &h[16..20],
                &h[20..32]
            ))
        }
        Target::Date(d) => json!(date(*d)),
        Target::Timestamp(d, t) => json!(format!("{} {}", date(*d), time(*t))),
        Target::TimestampUtc(d, t) => json!(format!("{} {}+00", date(*d), time(*t))),
        Target::Time(t) => json!(time(*t)),
    }
}

/// The `INSERT` for `table`: every source column by name, from the JSON
/// array bound as `$1`.
#[must_use]
pub fn insert_sql(table: &Table) -> String {
    let columns: Vec<String> = table.columns.iter().map(|c| ident(&c.name)).collect();
    let list = columns.join(", ");
    let name = ident(&table.name);
    format!(
        "INSERT INTO {name} ({list}) SELECT {list} FROM jsonb_populate_recordset(NULL::{name}, $1)"
    )
}

/// Write `rows` of `table` in batches of [`BATCH`].
///
/// # Errors
///
/// The database's error when PostgreSQL refuses a batch; the caller's
/// transaction then stops the run (`MG3.4`).
pub async fn insert(
    conn: &mut PgConnection,
    table: &Table,
    rows: &[Vec<Target>],
) -> Result<u64, sqlx::Error> {
    let sql = insert_sql(table);
    let names: Vec<String> = table
        .columns
        .iter()
        .map(|c| c.name.to_ascii_lowercase())
        .collect();
    let mut written = 0;
    for batch in rows.chunks(BATCH) {
        let array: Vec<Value> = batch
            .iter()
            .map(|row| {
                let object: Map<String, Value> = names
                    .iter()
                    .cloned()
                    .zip(row.iter().map(json_value))
                    .collect();
                Value::Object(object)
            })
            .collect();
        written += sqlx::query(AssertSqlSafe(sql.clone()))
            .bind(Value::Array(array))
            .execute(&mut *conn)
            .await?
            .rows_affected();
    }
    Ok(written)
}

/// `MG3.5`: empty `table` in the run's transaction before its rows are
/// copied, so the seeded rows give way to the site's.
///
/// # Errors
///
/// The database's error.
pub async fn empty(conn: &mut PgConnection, table: &Table) -> Result<(), sqlx::Error> {
    sqlx::query(AssertSqlSafe(format!("DELETE FROM {}", ident(&table.name))))
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// `MG3.6`: each identity column of `table` set past the highest value in
/// it (`SC2.9`).
///
/// # Errors
///
/// The database's error.
pub async fn move_identities(conn: &mut PgConnection, table: &Table) -> Result<(), sqlx::Error> {
    for column in table
        .columns
        .iter()
        .filter(|c| c.auto_increment || c.ty.name == "serial")
    {
        let (t, c) = (ident(&table.name), ident(&column.name));
        let sql = format!(
            "SELECT setval(pg_get_serial_sequence($1, $2), max({c})) FROM {t} HAVING max({c}) IS NOT NULL"
        );
        sqlx::query(AssertSqlSafe(sql))
            .bind(t.clone())
            .bind(column.name.to_ascii_lowercase())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_written_as_postgresql_reads_them() {
        let d = Date {
            year: 2026,
            month: 12,
            day: 6,
        };
        let t = Time {
            hour: 1,
            minute: 2,
            second: 3,
            micro: 4,
        };
        assert_eq!(json_value(&Target::Bytes(vec![0, 0xab])), json!("\\x00ab"));
        let mut u = [0u8; 16];
        u[0] = 0x12;
        u[15] = 0xef;
        assert_eq!(
            json_value(&Target::Uuid(u)),
            json!("12000000-0000-0000-0000-0000000000ef")
        );
        assert_eq!(
            json_value(&Target::Timestamp(d, t)),
            json!("2026-12-06 01:02:03.000004")
        );
        assert_eq!(
            json_value(&Target::TimestampUtc(d, t)),
            json!("2026-12-06 01:02:03.000004+00")
        );
        assert_eq!(json_value(&Target::Int(i64::MIN)), json!(i64::MIN));
        assert_eq!(json_value(&Target::Null), Value::Null);
    }

    #[test]
    fn the_insert_names_every_column_in_lower_case() {
        let t = &openemr_schema::parse_tables("CREATE TABLE Pat (ID int, fName varchar(3));")
            .expect("parse")[0];
        assert_eq!(
            insert_sql(t),
            "INSERT INTO \"pat\" (\"id\", \"fname\") SELECT \"id\", \"fname\" FROM jsonb_populate_recordset(NULL::\"pat\", $1)"
        );
    }
}
