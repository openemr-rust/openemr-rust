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

/// Rows per statement, at most (`MG3.18`).
pub const BATCH: usize = 1000;

/// Bytes of values per statement, at most (`MG3.18`), counted by
/// [`row_size`]. PostgreSQL holds no `jsonb` array above 268435455 bytes;
/// this is far enough below that the count need not be exact.
pub const BATCH_BYTES: usize = 32 * 1024 * 1024;

/// About the bytes `row` takes in the statement: its values as text (a
/// binary value twice its length, as hex), and a few more for each value's
/// column name and punctuation.
#[must_use]
pub fn row_size(row: &[Target]) -> usize {
    row.iter()
        .map(|value| {
            32 + match value {
                Target::Text(s) | Target::Numeric(s) | Target::Float(s) => s.len(),
                Target::Bytes(b) => 2 * b.len(),
                _ => 0,
            }
        })
        .sum()
}

/// The rows of one statement: no more than [`BATCH`], and no more than
/// [`BATCH_BYTES`] unless one row alone is larger.
#[derive(Debug, Default)]
pub struct Batch {
    rows: Vec<Vec<Target>>,
    bytes: usize,
}

impl Batch {
    /// Add `row`. When the batch has no room for it, the batch's rows are
    /// first taken out and returned, to be written.
    #[must_use]
    pub fn push(&mut self, row: Vec<Target>) -> Option<Vec<Vec<Target>>> {
        let size = row_size(&row);
        let full = !self.rows.is_empty()
            && (self.rows.len() >= BATCH || self.bytes.saturating_add(size) > BATCH_BYTES);
        let taken = full.then(|| self.take());
        self.bytes = self.bytes.saturating_add(size);
        self.rows.push(row);
        taken
    }

    /// Take the rows out, leaving the batch empty.
    #[must_use]
    pub fn take(&mut self) -> Vec<Vec<Target>> {
        self.bytes = 0;
        std::mem::take(&mut self.rows)
    }
}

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

/// Write `rows` of `table` in one statement; [`Batch`] keeps them to a size
/// PostgreSQL takes.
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
    if rows.is_empty() {
        return Ok(0);
    }
    let names: Vec<String> = table
        .columns
        .iter()
        .map(|c| c.name.to_ascii_lowercase())
        .collect();
    let array: Vec<Value> = rows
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
    let done = sqlx::query(AssertSqlSafe(insert_sql(table)))
        .bind(Value::Array(array))
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected())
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
/// it (`SC2.9`), within the values its type holds. The new position is part
/// of the transaction, which `setval` would not be, so a run that stops
/// puts it back (`MG3.4`).
///
/// The next `log` id is also past every one the audit evidence names: a row
/// deleted from the end of `log` is known by its checksum, and a new row with
/// its id would pass for it, changed (`AU5.8`). The last of the three tables
/// copied settles it.
///
/// # Errors
///
/// The database's error; among them, that the role does not own the table.
pub async fn move_identities(conn: &mut PgConnection, table: &Table) -> Result<(), sqlx::Error> {
    for column in table
        .columns
        .iter()
        .filter(|c| c.auto_increment || c.ty.name == "serial")
    {
        let name = column.name.to_ascii_lowercase();
        move_past(conn, &table.name, &name, &[(&table.name, &name)]).await?;
    }
    if LOG_IDS
        .iter()
        .any(|(name, _)| table.name.eq_ignore_ascii_case(name))
    {
        move_past(conn, "log", "id", &LOG_IDS).await?;
    }
    Ok(())
}

/// Where a `log` row's id is written.
const LOG_IDS: [(&str, &str); 3] = [
    ("log", "id"),
    ("log_comment_encrypt", "log_id"),
    ("api_log", "log_id"),
];

/// Set the identity `column` of `table` past the highest value of the
/// columns `held`; left as it is when they have none.
async fn move_past(
    conn: &mut PgConnection,
    table: &str,
    column: &str,
    held: &[(&str, &str)],
) -> Result<(), sqlx::Error> {
    let (t, c) = (ident(table), ident(column));
    let values: Vec<String> = held
        .iter()
        .map(|(table, column)| {
            format!(
                "SELECT max({})::numeric AS id FROM {}",
                ident(column),
                ident(table)
            )
        })
        .collect();
    let sql = format!(
        "SELECT greatest(least(highest + 1, seqmax), seqmin)::int8
           FROM pg_sequence, (SELECT max(id) AS highest FROM ({}) held) h
          WHERE seqrelid = pg_get_serial_sequence($1, $2)::regclass AND highest IS NOT NULL",
        values.join(" UNION ALL ")
    );
    let next: Option<i64> = sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(t.clone())
        .bind(column)
        .fetch_optional(&mut *conn)
        .await?;
    if let Some(next) = next {
        let sql = format!("ALTER TABLE {t} ALTER COLUMN {c} RESTART WITH {next}");
        sqlx::query(AssertSqlSafe(sql)).execute(&mut *conn).await?;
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

    /// The number of rows in each statement when `rows` are written.
    fn statements(rows: impl Iterator<Item = Vec<Target>>) -> Vec<usize> {
        let mut batch = Batch::default();
        let mut sizes: Vec<usize> = rows
            .filter_map(|row| batch.push(row))
            .map(|taken| taken.len())
            .collect();
        sizes.push(batch.take().len());
        sizes
    }

    #[test]
    fn a_batch_is_bounded_by_rows_and_by_bytes() {
        let small = |n| std::iter::repeat_n(vec![Target::Int(1)], n);
        assert_eq!(statements(small(2 * BATCH + 1)), [BATCH, BATCH, 1]);
        // 10 MiB of text: three fit in 32 MiB, four do not.
        let text = vec![Target::Text("x".repeat(10 << 20))];
        assert_eq!(statements(std::iter::repeat_n(text.clone(), 7)), [3, 3, 1]);
        // The same bytes in a binary column are twice as long in hex.
        let bytes = vec![Target::Bytes(vec![0; 10 << 20])];
        assert_eq!(statements(std::iter::repeat_n(bytes, 3)), [1, 1, 1]);
        // A row larger than the bound goes alone.
        let huge = vec![Target::Text("x".repeat(BATCH_BYTES))];
        assert_eq!(
            statements([text.clone(), huge, text].into_iter()),
            [1, 1, 1]
        );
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
