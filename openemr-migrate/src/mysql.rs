//! The MySQL side (`MG3.2`, `MG3.3`): the session, the snapshot, the
//! version, and each table's rows as [`Source`] values.
//!
//! Every column is read in a form the conversion rules can judge: integers
//! as integers; text, enum, decimal, float, and time as their bytes (so
//! nothing is converted or replaced on the way); dates and datetimes as
//! text, so zero dates arrive as they are stored.

use openemr_schema::Table;
use sqlx::mysql::{MySqlConnectOptions, MySqlConnection, MySqlRow};
use sqlx::{AssertSqlSafe, Connection as _, Row as _};

use crate::convert::{Date, Kind, Source, Time};

/// Why reading failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The driver's error.
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    /// A text column in a character set this importer does not read
    /// (`MG3.8`).
    #[error(
        "{table}.{column} is in character set {charset}; the importer reads utf8mb4 and utf8mb3 only (MG3.8)"
    )]
    Charset {
        /// The source table.
        table: String,
        /// The column in it.
        column: String,
        /// The column's MySQL character set.
        charset: String,
    },
    /// A date the server returned in a form not expected.
    #[error("{0:?} is not a MySQL date or datetime")]
    DateForm(String),
    /// The source has no `version` row.
    #[error("the source has no version row")]
    NoVersion,
}

/// [`connect_with`] the options of `url`.
///
/// # Errors
///
/// [`Error::Sqlx`] when `url` cannot be read, and as [`connect_with`].
pub async fn connect(url: &str) -> Result<MySqlConnection, Error> {
    connect_with(&url.parse()?).await
}

/// Connect and set the session as `MG3.3` asks: UTC, `utf8mb4`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the connection or a setting fails.
pub async fn connect_with(options: &MySqlConnectOptions) -> Result<MySqlConnection, Error> {
    let mut conn = MySqlConnection::connect_with(options).await?;
    sqlx::raw_sql("SET time_zone = '+00:00'; SET NAMES utf8mb4; SET SESSION TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut conn)
        .await?;
    Ok(conn)
}

/// Start the one consistent snapshot every read is made in (`MG3.3`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the server refuses.
pub async fn snapshot(conn: &mut MySqlConnection) -> Result<(), Error> {
    sqlx::raw_sql("START TRANSACTION WITH CONSISTENT SNAPSHOT, READ ONLY")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The `version` row's `v_database` and `v_acl` (`MG3.2`).
///
/// # Errors
///
/// [`Error::NoVersion`] without a row; [`Error::Sqlx`] otherwise.
pub async fn version(conn: &mut MySqlConnection) -> Result<(i64, i64), Error> {
    let row = sqlx::query(
        "SELECT CAST(v_database AS SIGNED), CAST(v_acl AS SIGNED) FROM version LIMIT 1",
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(Error::NoVersion)?;
    Ok((row.try_get(0)?, row.try_get(1)?))
}

/// Refuse any text column of `tables` whose character set is not
/// `utf8mb4` or `utf8mb3` (`MG3.8`), before any row is read.
///
/// # Errors
///
/// [`Error::Charset`] for the first; [`Error::Sqlx`] when the query fails.
pub async fn check_charsets(conn: &mut MySqlConnection, tables: &[Table]) -> Result<(), Error> {
    let rows = sqlx::query(
        "SELECT CAST(table_name AS BINARY), CAST(column_name AS BINARY), CAST(character_set_name AS BINARY)
           FROM information_schema.columns
          WHERE table_schema = DATABASE() AND character_set_name IS NOT NULL
            AND character_set_name NOT IN ('utf8mb4', 'utf8mb3', 'utf8')
          ORDER BY table_name, ordinal_position",
    )
    .fetch_all(&mut *conn)
    .await?;
    let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
    for row in rows {
        let table = text(row.try_get(0)?);
        if tables.iter().any(|t| t.name.eq_ignore_ascii_case(&table)) {
            return Err(Error::Charset {
                table,
                column: text(row.try_get(1)?),
                charset: text(row.try_get(2)?),
            });
        }
    }
    Ok(())
}

pub(crate) fn quote(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

/// The `SELECT` that reads `table`, each column as the module comment
/// says, in primary-key order when there is one.
#[must_use]
pub fn select_sql(table: &Table, kinds: &[Kind]) -> String {
    let columns: Vec<String> = table
        .columns
        .iter()
        .zip(kinds)
        .map(|(c, kind)| {
            let q = quote(&c.name);
            match kind {
                Kind::Integer => q,
                // MySQL writes a `float` with six digits, though it holds
                // up to nine; as a `double` it is written in full.
                Kind::Float => format!("CAST(CAST({q} AS DOUBLE) AS BINARY)"),
                Kind::Date | Kind::DateTime | Kind::Timestamp => format!("CAST({q} AS CHAR)"),
                _ => format!("CAST({q} AS BINARY)"),
            }
        })
        .collect();
    let mut sql = format!("SELECT {} FROM {}", columns.join(", "), quote(&table.name));
    let primary: Vec<String> = table
        .keys
        .iter()
        .find(|k| k.kind == openemr_schema::KeyKind::Primary)
        .map(|k| k.parts.iter().map(|p| quote(&p.column)).collect())
        .or_else(|| {
            let inline: Vec<String> = table
                .columns
                .iter()
                .filter(|c| c.primary)
                .map(|c| quote(&c.name))
                .collect();
            (!inline.is_empty()).then_some(inline)
        })
        .unwrap_or_default();
    if !primary.is_empty() {
        sql.push_str(" ORDER BY ");
        sql.push_str(&primary.join(", "));
    }
    sql
}

/// MySQL's `YYYY-MM-DD` or `YYYY-MM-DD HH:MM:SS[.ffffff]`, zero parts kept.
///
/// # Errors
///
/// [`Error::DateForm`] for any other form.
pub fn parse_date_time(text: &str) -> Result<Source, Error> {
    let bad = || Error::DateForm(text.to_owned());
    let digits = |part: &str, len: usize| -> Result<u32, Error> {
        if part.len() == len && part.bytes().all(|b| b.is_ascii_digit()) {
            part.parse().map_err(|_| bad())
        } else {
            Err(bad())
        }
    };
    let small = |value: u32| u8::try_from(value).map_err(|_| bad());
    let (day_part, clock_part) = text
        .split_once(' ')
        .map_or((text, None), |(d, t)| (d, Some(t)));
    let fields: Vec<&str> = day_part.split('-').collect();
    let [year, month, day] = fields.as_slice() else {
        return Err(bad());
    };
    let date = Date {
        year: u16::try_from(digits(year, 4)?).map_err(|_| bad())?,
        month: small(digits(month, 2)?)?,
        day: small(digits(day, 2)?)?,
    };
    let Some(clock_part) = clock_part else {
        return Ok(Source::Date(date));
    };
    let (clock, fraction) = clock_part.split_once('.').unwrap_or((clock_part, ""));
    let fields: Vec<&str> = clock.split(':').collect();
    let [hour, minute, second] = fields.as_slice() else {
        return Err(bad());
    };
    let micro = if fraction.is_empty() {
        0
    } else if fraction.len() <= 6 && fraction.bytes().all(|b| b.is_ascii_digit()) {
        format!("{fraction:0<6}").parse().map_err(|_| bad())?
    } else {
        return Err(bad());
    };
    Ok(Source::DateTime(
        date,
        Time {
            hour: small(digits(hour, 2)?)?,
            minute: small(digits(minute, 2)?)?,
            second: small(digits(second, 2)?)?,
            micro,
        },
    ))
}

/// A `float` read as a `double`, in the shortest text that is the same
/// `float`, as PostgreSQL writes a `real`; anything else as it is.
fn single(text: Vec<u8>) -> Vec<u8> {
    let read = std::str::from_utf8(&text)
        .ok()
        .and_then(|t| t.trim().parse::<f64>().ok());
    match read {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the value was a `float` before MySQL widened it"
        )]
        Some(wide) if wide.is_finite() => (wide as f32).to_string().into_bytes(),
        _ => text,
    }
}

/// One fetched row as stored (`MG3.3`): integers as numbers, dates parsed
/// from their text, everything else as its bytes.
///
/// # Errors
///
/// The driver's error, or [`Error::DateForm`].
pub fn decode(row: &MySqlRow, table: &Table, kinds: &[Kind]) -> Result<Vec<Source>, Error> {
    let mut values = Vec::with_capacity(kinds.len());
    for (i, kind) in kinds.iter().enumerate() {
        let value = match kind {
            Kind::Integer => {
                // MySQL's `serial` is `bigint unsigned`, though not written so.
                let ty = &table.columns[i].ty;
                if ty.unsigned || ty.name.eq_ignore_ascii_case("serial") {
                    row.try_get::<Option<u64>, _>(i)?
                        .map_or(Source::Null, Source::Unsigned)
                } else {
                    row.try_get::<Option<i64>, _>(i)?
                        .map_or(Source::Null, Source::Signed)
                }
            }
            Kind::Date | Kind::DateTime | Kind::Timestamp => {
                match row.try_get_unchecked::<Option<Vec<u8>>, _>(i)? {
                    None => Source::Null,
                    Some(b) => parse_date_time(&String::from_utf8_lossy(&b))?,
                }
            }
            _ => row
                .try_get_unchecked::<Option<Vec<u8>>, _>(i)?
                .map(|b| {
                    if table.columns[i].ty.name.eq_ignore_ascii_case("float") {
                        single(b)
                    } else {
                        b
                    }
                })
                .map_or(Source::Null, Source::Bytes),
        };
        values.push(value);
    }
    Ok(values)
}

/// Every row of `table`, in primary key order, held in memory; the importer
/// streams instead ([`select_sql`] and [`decode`]).
///
/// # Errors
///
/// The driver's error, or [`Error::DateForm`].
pub async fn rows(
    conn: &mut MySqlConnection,
    table: &Table,
    kinds: &[Kind],
) -> Result<Vec<Vec<Source>>, Error> {
    let sql = select_sql(table, kinds);
    let fetched = sqlx::query(AssertSqlSafe(sql))
        .fetch_all(&mut *conn)
        .await?;
    fetched
        .iter()
        .map(|row| decode(row, table, kinds))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_parsed_with_their_zero_parts() {
        assert_eq!(
            parse_date_time("0000-00-00").ok(),
            Some(Source::Date(Date {
                year: 0,
                month: 0,
                day: 0
            }))
        );
        assert_eq!(
            parse_date_time("2026-12-06 01:02:03.5").ok(),
            Some(Source::DateTime(
                Date {
                    year: 2026,
                    month: 12,
                    day: 6
                },
                Time {
                    hour: 1,
                    minute: 2,
                    second: 3,
                    micro: 500_000
                }
            ))
        );
        for bad in ["2026-1-06", "2026-12-06T01:02:03", "x", "2026-12-06 01:02"] {
            assert!(parse_date_time(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_float_keeps_every_digit_it_has() {
        assert_eq!(single(b"123.45670318603516".to_vec()), b"123.4567");
        assert_eq!(single(b"0.10000000149011612".to_vec()), b"0.1");
        assert_eq!(single(b"16777216".to_vec()), b"16777216");
        assert_eq!(single(b"x".to_vec()), b"x");
    }

    #[test]
    fn the_select_reads_each_kind_as_it_must() {
        let t = &openemr_schema::parse_tables(
            "CREATE TABLE t (id int NOT NULL, d date, s varchar(4), PRIMARY KEY (id));",
        )
        .expect("parse")[0];
        let kinds = crate::schema::columns(t)
            .expect("columns")
            .into_iter()
            .map(|c| c.kind)
            .collect::<Vec<_>>();
        assert_eq!(
            select_sql(t, &kinds),
            "SELECT `id`, CAST(`d` AS CHAR), CAST(`s` AS BINARY) FROM `t` ORDER BY `id`"
        );
    }
}

/// Properties over random input (the `tasks.md` "Fuzzing" item): a date
/// read as text from someone else's database.
#[cfg(test)]
mod properties {
    use super::parse_date_time;
    use crate::convert::Source;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn any_date_text_is_read_without_a_panic(text in ".{0,32}|[0-9]{4}-[0-9]{2}-[0-9]{2}( [0-9]{2}:[0-9]{2}:[0-9]{2}(\\.[0-9]{0,7})?)?") {
            let _ = parse_date_time(&text);
        }

        #[test]
        fn a_date_reads_back_as_written(y in 0u16..10_000, m in 0u8..100, d in 0u8..100, clock in prop::option::of((0u8..100, 0u8..100, 0u8..100, 0u32..1_000_000))) {
            let date = format!("{y:04}-{m:02}-{d:02}");
            let text = match clock {
                Some((h, mi, s, micro)) => format!("{date} {h:02}:{mi:02}:{s:02}.{micro:06}"),
                None => date,
            };
            match (parse_date_time(&text).expect("the form MySQL writes"), clock) {
                (Source::Date(date), None) => prop_assert_eq!((date.year, date.month, date.day), (y, m, d)),
                (Source::DateTime(date, time), Some((h, mi, s, micro))) => {
                    prop_assert_eq!((date.year, date.month, date.day), (y, m, d));
                    prop_assert_eq!((time.hour, time.minute, time.second, time.micro), (h, mi, s, micro));
                }
                (other, _) => prop_assert!(false, "{other:?}"),
            }
        }
    }
}
