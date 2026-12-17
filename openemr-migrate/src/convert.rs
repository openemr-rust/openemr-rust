//! One value, from MySQL to PostgreSQL (`MG3.7`–`MG3.12`).
//!
//! A value either converts, perhaps to `NULL` with a count for the report
//! (`MG3.15`), or is refused with a reason, which stops the run (`MG3.4`).
//!
//! ```
//! use openemr_migrate::convert::{
//!     Column, Counted, Date, Kind, Refused, Source, Target, convert,
//! };
//!
//! let column = |kind, nullable| Column { kind, nullable };
//!
//! // An unsigned value that fits PostgreSQL's bigint is kept.
//! assert_eq!(
//!     convert(&column(Kind::Integer, false), Source::Unsigned(7)),
//!     Ok((Target::Int(7), None))
//! );
//! // One above i64::MAX is refused, and the run stops.
//! assert_eq!(
//!     convert(&column(Kind::Integer, false), Source::Unsigned(u64::MAX)),
//!     Err(Refused::TooLarge(u64::MAX))
//! );
//! // MySQL's zero date becomes NULL where NULL is allowed, and is counted.
//! let zero = Source::Date(Date { year: 0, month: 0, day: 0 });
//! assert_eq!(
//!     convert(&column(Kind::Date, true), zero.clone()),
//!     Ok((Target::Null, Some(Counted::ZeroDate)))
//! );
//! assert_eq!(
//!     convert(&column(Kind::Date, false), zero),
//!     Err(Refused::ZeroDateNotNull)
//! );
//! // Text longer than its varchar is refused, counted in characters.
//! assert_eq!(
//!     convert(&column(Kind::Text(Some(3)), false), Source::Bytes("café".into())),
//!     Err(Refused::TooLong(4, 3))
//! );
//! ```

use std::fmt;

/// What a target column holds, as far as conversion cares (`SC2.6`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// `smallint`, `integer`, or `bigint`, signed or not in MySQL.
    Integer,
    /// `varchar(n)` (`Some(n)`) or `text` (`None`).
    Text(Option<u32>),
    /// An `enum`: its values.
    Enum(Vec<String>),
    /// `bytea`.
    Binary,
    /// `binary(16)` named as a UUID (`SC2.6`).
    Uuid,
    /// `date`.
    Date,
    /// `datetime`: wall-clock time.
    DateTime,
    /// `timestamp`: an instant, read in UTC (`MG3.3`).
    Timestamp,
    /// `numeric(p,s)`, read as its decimal text.
    Decimal,
    /// `real` or `double precision`, read as text.
    Float,
    /// `time`, read as text.
    Time,
}

/// A target column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// What it holds.
    pub kind: Kind,
    /// Whether it may be `NULL`.
    pub nullable: bool,
}

/// A calendar date as MySQL returns it; any part may be zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    /// 0–9999.
    pub year: u16,
    /// 0–12.
    pub month: u8,
    /// 0–31.
    pub day: u8,
}

/// A time of day as MySQL returns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Time {
    /// 0–23.
    pub hour: u8,
    /// 0–59.
    pub minute: u8,
    /// 0–59.
    pub second: u8,
    /// Fractional seconds, in microseconds.
    pub micro: u32,
}

/// A value as read from MySQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// `NULL`.
    Null,
    /// A signed integer.
    Signed(i64),
    /// An unsigned integer.
    Unsigned(u64),
    /// Text or binary, as stored.
    Bytes(Vec<u8>),
    /// A `date`.
    Date(Date),
    /// A `datetime` or `timestamp` (the latter read in UTC).
    DateTime(Date, Time),
}

/// A value to write to PostgreSQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// `NULL`.
    Null,
    /// An integer.
    Int(i64),
    /// Text.
    Text(String),
    /// `bytea`.
    Bytes(Vec<u8>),
    /// A `uuid`.
    Uuid([u8; 16]),
    /// A `date`.
    Date(Date),
    /// A `timestamp`: the same wall-clock value.
    Timestamp(Date, Time),
    /// A `timestamptz`: this instant in UTC.
    TimestampUtc(Date, Time),
    /// A `numeric`, as decimal text.
    Numeric(String),
    /// A `real` or `double precision`, as text that parses to a finite
    /// number.
    Float(String),
    /// A `time`.
    Time(Time),
}

/// A conversion the report counts (`MG3.15`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counted {
    /// A zero or part-zero date made `NULL` (`MG3.10`).
    ZeroDate,
    /// An empty or all-zero UUID made `NULL` (`MG3.12`).
    ZeroUuid,
}

/// Why a value stops the run (`MG3.4`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// `MG3.7`: an unsigned value above `i64::MAX`.
    TooLarge(u64),
    /// `MG3.8`: bytes that are not UTF-8, at this offset.
    NotUtf8(usize),
    /// `MG3.8`: the byte `0x00`, at this offset.
    NulByte(usize),
    /// `MG3.8`: this many characters in a column of that many.
    TooLong(usize, u32),
    /// `MG3.9`: a value outside the `enum`'s list.
    NotInEnum(String),
    /// `MG3.10`: a zero date in a column that may not be `NULL`.
    ZeroDateNotNull,
    /// `MG3.12`: a UUID that is not 16 bytes.
    UuidLength(usize),
    /// A date that does not exist (`MG3.4`): no rule converts it.
    NoSuchDate(Date),
    /// A time out of range.
    NoSuchTime(Time),
    /// `NULL` in a column that may not be `NULL`.
    NullNotNull,
    /// A value of a kind this column does not take.
    Mismatch(&'static str),
    /// A number PostgreSQL would not read as the same number.
    NotANumber(String),
    /// A MySQL `time` outside a day (negative, or 24 hours or more), which
    /// PostgreSQL's `time` cannot hold.
    TimeOutOfRange(String),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge(n) => write!(f, "{n} is above 9223372036854775807 (MG3.7)"),
            Self::NotUtf8(at) => write!(f, "not UTF-8 at byte {at} (MG3.8)"),
            Self::NulByte(at) => write!(
                f,
                "a 0x00 byte at {at}, which PostgreSQL text cannot hold (MG3.8)"
            ),
            Self::TooLong(n, max) => write!(f, "{n} characters in a column of {max} (MG3.8)"),
            Self::NotInEnum(v) => write!(f, "{v:?} is not one of the enum's values (MG3.9)"),
            Self::ZeroDateNotNull => {
                write!(f, "a zero date in a column that may not be NULL (MG3.10)")
            }
            Self::UuidLength(n) => write!(f, "a UUID of {n} bytes, not 16 (MG3.12)"),
            Self::NoSuchDate(d) => write!(
                f,
                "{:04}-{:02}-{:02} is not a date (MG3.4)",
                d.year, d.month, d.day
            ),
            Self::NoSuchTime(t) => write!(
                f,
                "{:02}:{:02}:{:02} is not a time (MG3.4)",
                t.hour, t.minute, t.second
            ),
            Self::NullNotNull => write!(f, "NULL in a column that may not be NULL"),
            Self::Mismatch(what) => write!(f, "{what} (MG3.4)"),
            Self::NotANumber(s) => write!(f, "{s:?} is not a number (MG3.4)"),
            Self::TimeOutOfRange(s) => write!(f, "{s:?} is not a time of day (MG3.4)"),
        }
    }
}

impl std::error::Error for Refused {}

/// A converted value, and what the report counts for it.
pub type Converted = (Target, Option<Counted>);

fn days_in(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400) => {
            29
        }
        2 => 28,
        _ => 0,
    }
}

/// Whether any part is zero (`MG3.10`).
fn is_zero(d: Date) -> bool {
    d.year == 0 || d.month == 0 || d.day == 0
}

fn real_date(d: Date) -> Result<Date, Refused> {
    if d.month > 12 || d.day > days_in(d.year, d.month) {
        return Err(Refused::NoSuchDate(d));
    }
    Ok(d)
}

fn real_time(t: Time) -> Result<Time, Refused> {
    if t.hour > 23 || t.minute > 59 || t.second > 59 || t.micro > 999_999 {
        return Err(Refused::NoSuchTime(t));
    }
    Ok(t)
}

fn zero_date(column: &Column) -> Result<Converted, Refused> {
    if column.nullable {
        Ok((Target::Null, Some(Counted::ZeroDate)))
    } else {
        Err(Refused::ZeroDateNotNull)
    }
}

fn text(bytes: &[u8], max: Option<u32>) -> Result<String, Refused> {
    let s = std::str::from_utf8(bytes).map_err(|e| Refused::NotUtf8(e.valid_up_to()))?;
    if let Some(at) = s.find('\0') {
        return Err(Refused::NulByte(at));
    }
    if let Some(max) = max {
        let n = s.chars().count();
        if n > usize::try_from(max).unwrap_or(usize::MAX) {
            return Err(Refused::TooLong(n, max));
        }
    }
    Ok(s.to_owned())
}

/// Decimal text: an optional `-`, digits, and an optional `.` and digits.
fn is_decimal(s: &str) -> bool {
    let digits = s.strip_prefix('-').unwrap_or(s);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, "0"));
    !whole.is_empty()
        && !fraction.is_empty()
        && whole.bytes().all(|b| b.is_ascii_digit())
        && fraction.bytes().all(|b| b.is_ascii_digit())
}

/// MySQL's `HH:MM:SS[.ffffff]`, within a day.
fn time_of_day(s: &str) -> Result<Time, Refused> {
    let out = || Refused::TimeOutOfRange(s.to_owned());
    let (clock, fraction) = s.split_once('.').unwrap_or((s, ""));
    let parts: Vec<&str> = clock.split(':').collect();
    let [h, m, sec] = parts.as_slice() else {
        return Err(out());
    };
    let num = |p: &str| -> Result<u8, Refused> {
        if p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit()) {
            p.parse().map_err(|_| out())
        } else {
            Err(out())
        }
    };
    let micro = if fraction.is_empty() {
        0
    } else if fraction.len() <= 6 && fraction.bytes().all(|b| b.is_ascii_digit()) {
        format!("{fraction:0<6}").parse().map_err(|_| out())?
    } else {
        return Err(out());
    };
    let t = Time {
        hour: num(h)?,
        minute: num(m)?,
        second: num(sec)?,
        micro,
    };
    real_time(t).map_err(|_| out())
}

/// `MG3.7`–`MG3.12`: `value`, read from MySQL, for `column`.
///
/// # Errors
///
/// [`Refused`] for a value no rule converts; the run stops (`MG3.4`).
pub fn convert(column: &Column, value: Source) -> Result<Converted, Refused> {
    let plain = |t: Target| Ok((t, None));
    match (&column.kind, value) {
        (Kind::Uuid, Source::Null) => plain(Target::Null),
        (_, Source::Null) if column.nullable => plain(Target::Null),
        (_, Source::Null) => Err(Refused::NullNotNull),
        (Kind::Integer, Source::Signed(n)) => plain(Target::Int(n)),
        (Kind::Integer, Source::Unsigned(n)) => {
            i64::try_from(n).map_or(Err(Refused::TooLarge(n)), |n| plain(Target::Int(n)))
        }
        (Kind::Text(max), Source::Bytes(b)) => plain(Target::Text(text(&b, *max)?)),
        (Kind::Enum(values), Source::Bytes(b)) => {
            let s = text(&b, None)?;
            if values.contains(&s) {
                plain(Target::Text(s))
            } else {
                Err(Refused::NotInEnum(s))
            }
        }
        (Kind::Binary, Source::Bytes(b)) => plain(Target::Bytes(b)),
        (Kind::Uuid, Source::Bytes(b)) => {
            if b.is_empty() || (b.len() == 16 && b.iter().all(|&x| x == 0)) {
                if column.nullable {
                    return Ok((Target::Null, Some(Counted::ZeroUuid)));
                }
                return Err(Refused::NullNotNull);
            }
            <[u8; 16]>::try_from(b.as_slice()).map_or(Err(Refused::UuidLength(b.len())), |u| {
                plain(Target::Uuid(u))
            })
        }
        (Kind::Date, Source::Date(d)) => {
            if is_zero(d) {
                zero_date(column)
            } else {
                plain(Target::Date(real_date(d)?))
            }
        }
        (Kind::DateTime | Kind::Timestamp, Source::DateTime(d, t)) => {
            if is_zero(d) {
                return zero_date(column);
            }
            let (d, t) = (real_date(d)?, real_time(t)?);
            if column.kind == Kind::DateTime {
                plain(Target::Timestamp(d, t))
            } else {
                plain(Target::TimestampUtc(d, t))
            }
        }
        (Kind::Decimal, Source::Bytes(b)) => {
            let s = text(&b, None)?;
            if is_decimal(&s) {
                plain(Target::Numeric(s))
            } else {
                Err(Refused::NotANumber(s))
            }
        }
        (Kind::Float, Source::Bytes(b)) => {
            let s = text(&b, None)?;
            if s.parse::<f64>().is_ok_and(f64::is_finite) {
                plain(Target::Float(s))
            } else {
                Err(Refused::NotANumber(s))
            }
        }
        (Kind::Time, Source::Bytes(b)) => plain(Target::Time(time_of_day(&text(&b, None)?)?)),
        _ => Err(Refused::Mismatch(
            "a value of a kind this column does not take",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(kind: Kind, nullable: bool) -> Column {
        Column { kind, nullable }
    }

    const fn date(year: u16, month: u8, day: u8) -> Date {
        Date { year, month, day }
    }

    const NOON: Time = Time {
        hour: 12,
        minute: 0,
        second: 0,
        micro: 0,
    };

    #[test]
    fn integers_fit_or_stop() {
        let c = col(Kind::Integer, false);
        assert_eq!(convert(&c, Source::Signed(-3)), Ok((Target::Int(-3), None)));
        assert_eq!(
            convert(&c, Source::Unsigned(9_223_372_036_854_775_807)),
            Ok((Target::Int(i64::MAX), None))
        );
        assert_eq!(
            convert(&c, Source::Unsigned(9_223_372_036_854_775_808)),
            Err(Refused::TooLarge(9_223_372_036_854_775_808))
        );
    }

    #[test]
    fn text_is_utf8_without_nul_and_fits() {
        let c = col(Kind::Text(Some(3)), false);
        assert_eq!(
            convert(&c, Source::Bytes("çaö".into())),
            Ok((Target::Text("çaö".into()), None))
        );
        assert_eq!(
            convert(&c, Source::Bytes("abcd".into())),
            Err(Refused::TooLong(4, 3))
        );
        assert_eq!(
            convert(&c, Source::Bytes(vec![b'a', 0xff])),
            Err(Refused::NotUtf8(1))
        );
        assert_eq!(
            convert(&c, Source::Bytes(vec![b'a', 0])),
            Err(Refused::NulByte(1))
        );
        // text has no limit; binary is copied as it is (MG3.13).
        assert!(
            convert(
                &col(Kind::Text(None), false),
                Source::Bytes(vec![b'x'; 70_000])
            )
            .is_ok()
        );
        assert_eq!(
            convert(&col(Kind::Binary, false), Source::Bytes(vec![0, 0xff])),
            Ok((Target::Bytes(vec![0, 0xff]), None))
        );
    }

    #[test]
    fn enums_take_only_their_values() {
        let c = col(Kind::Enum(vec!["file_url".into(), "blob".into()]), true);
        assert_eq!(
            convert(&c, Source::Bytes(b"blob".to_vec())),
            Ok((Target::Text("blob".into()), None))
        );
        assert_eq!(
            convert(&c, Source::Bytes(Vec::new())),
            Err(Refused::NotInEnum(String::new()))
        );
    }

    #[test]
    fn zero_dates_become_null_and_are_counted() {
        for zero in [
            date(0, 0, 0),
            date(2020, 0, 15),
            date(2020, 5, 0),
            date(0, 1, 1),
        ] {
            assert_eq!(
                convert(&col(Kind::Date, true), Source::Date(zero)),
                Ok((Target::Null, Some(Counted::ZeroDate)))
            );
            assert_eq!(
                convert(&col(Kind::DateTime, true), Source::DateTime(zero, NOON)),
                Ok((Target::Null, Some(Counted::ZeroDate)))
            );
            assert_eq!(
                convert(&col(Kind::Date, false), Source::Date(zero)),
                Err(Refused::ZeroDateNotNull)
            );
        }
    }

    #[test]
    fn real_dates_are_kept_and_impossible_ones_stop() {
        let c = col(Kind::Date, false);
        assert_eq!(
            convert(&c, Source::Date(date(2024, 2, 29))),
            Ok((Target::Date(date(2024, 2, 29)), None))
        );
        assert_eq!(
            convert(&c, Source::Date(date(2023, 2, 29))),
            Err(Refused::NoSuchDate(date(2023, 2, 29)))
        );
        assert_eq!(
            convert(&c, Source::Date(date(1900, 2, 29))),
            Err(Refused::NoSuchDate(date(1900, 2, 29)))
        );
        assert!(convert(&c, Source::Date(date(2000, 2, 29))).is_ok());
        let late = Time { hour: 24, ..NOON };
        assert_eq!(
            convert(
                &col(Kind::DateTime, false),
                Source::DateTime(date(2024, 1, 1), late)
            ),
            Err(Refused::NoSuchTime(late))
        );
    }

    #[test]
    fn datetimes_keep_the_clock_and_timestamps_the_instant() {
        let d = date(2026, 12, 6);
        assert_eq!(
            convert(&col(Kind::DateTime, false), Source::DateTime(d, NOON)),
            Ok((Target::Timestamp(d, NOON), None))
        );
        assert_eq!(
            convert(&col(Kind::Timestamp, false), Source::DateTime(d, NOON)),
            Ok((Target::TimestampUtc(d, NOON), None))
        );
    }

    #[test]
    fn empty_and_zero_uuids_become_null_and_others_are_kept() {
        let c = col(Kind::Uuid, true);
        assert_eq!(
            convert(&c, Source::Bytes(Vec::new())),
            Ok((Target::Null, Some(Counted::ZeroUuid)))
        );
        assert_eq!(
            convert(&c, Source::Bytes(vec![0; 16])),
            Ok((Target::Null, Some(Counted::ZeroUuid)))
        );
        let mut u = [0u8; 16];
        u[15] = 1;
        assert_eq!(
            convert(&c, Source::Bytes(u.to_vec())),
            Ok((Target::Uuid(u), None))
        );
        assert_eq!(
            convert(&c, Source::Bytes(vec![1; 15])),
            Err(Refused::UuidLength(15))
        );
        assert_eq!(convert(&c, Source::Null), Ok((Target::Null, None)));
    }

    #[test]
    fn numbers_and_times_are_checked() {
        let d = col(Kind::Decimal, false);
        assert_eq!(
            convert(&d, Source::Bytes(b"-12.50".to_vec())),
            Ok((Target::Numeric("-12.50".into()), None))
        );
        assert_eq!(
            convert(&d, Source::Bytes(b"7".to_vec())),
            Ok((Target::Numeric("7".into()), None))
        );
        for bad in ["", "1.", ".5", "1e3", "--1"] {
            assert_eq!(
                convert(&d, Source::Bytes(bad.into())),
                Err(Refused::NotANumber(bad.into())),
                "{bad}"
            );
        }
        let f = col(Kind::Float, false);
        assert_eq!(
            convert(&f, Source::Bytes(b"1e-7".to_vec())),
            Ok((Target::Float("1e-7".into()), None))
        );
        assert_eq!(
            convert(&f, Source::Bytes(b"inf".to_vec())),
            Err(Refused::NotANumber("inf".into()))
        );
        let t = col(Kind::Time, false);
        assert_eq!(
            convert(&t, Source::Bytes(b"23:59:59.5".to_vec())),
            Ok((
                Target::Time(Time {
                    hour: 23,
                    minute: 59,
                    second: 59,
                    micro: 500_000
                }),
                None
            ))
        );
        for out in ["24:00:00", "-01:00:00", "838:59:59", "1:00:00"] {
            assert_eq!(
                convert(&t, Source::Bytes(out.into())),
                Err(Refused::TimeOutOfRange(out.into())),
                "{out}"
            );
        }
    }

    #[test]
    fn null_needs_a_nullable_column_and_kinds_must_match() {
        assert_eq!(
            convert(&col(Kind::Integer, false), Source::Null),
            Err(Refused::NullNotNull)
        );
        assert_eq!(
            convert(&col(Kind::Integer, true), Source::Null),
            Ok((Target::Null, None))
        );
        assert!(matches!(
            convert(&col(Kind::Integer, false), Source::Bytes(b"1".to_vec())),
            Err(Refused::Mismatch(_))
        ));
        assert!(Refused::TooLarge(1).to_string().contains("MG3.7"));
    }
}

/// Properties over random input (the `tasks.md` "Fuzzing" item): the
/// values come from someone else's database, so none may panic a run, and
/// each is kept exactly or refused (`MG3.4`).
#[cfg(test)]
mod properties {
    use super::{Column, Kind, Source, Target, convert, time_of_day};
    use proptest::prelude::*;

    fn column(kind: Kind) -> Column {
        Column {
            kind,
            nullable: true,
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn text_is_kept_exactly_or_refused(bytes in prop::collection::vec(any::<u8>(), 0..48), max in prop::option::of(0u32..40)) {
            let wanted = std::str::from_utf8(&bytes)
                .ok()
                .filter(|s| !s.contains('\0'))
                .filter(|s| max.is_none_or(|m| s.chars().count() <= m as usize));
            match convert(&column(Kind::Text(max)), Source::Bytes(bytes.clone())) {
                Ok((Target::Text(s), None)) => prop_assert_eq!(Some(s.as_str()), wanted),
                Ok(other) => prop_assert!(false, "{other:?}"),
                Err(_) => prop_assert!(wanted.is_none()),
            }
        }

        #[test]
        fn an_unsigned_integer_is_kept_or_too_large(n in any::<u64>()) {
            let converted = convert(&column(Kind::Integer), Source::Unsigned(n));
            match i64::try_from(n) {
                Ok(i) => prop_assert_eq!(converted, Ok((Target::Int(i), None))),
                Err(_) => prop_assert!(converted.is_err()),
            }
        }

        #[test]
        fn a_kept_decimal_is_a_number(s in "-?[0-9]{0,20}(\\.[0-9]{0,8})?|.{0,12}") {
            if let Ok((Target::Numeric(kept), None)) = convert(&column(Kind::Decimal), Source::Bytes(s.clone().into_bytes())) {
                prop_assert_eq!(&kept, &s);
                prop_assert!(kept.parse::<f64>().is_ok());
            }
        }

        #[test]
        fn a_kept_float_is_finite(s in "[-+]?[0-9]{0,20}(\\.[0-9]{0,8})?(e[-+]?[0-9]{1,3})?|inf|NaN|.{0,12}") {
            if let Ok((Target::Float(kept), None)) = convert(&column(Kind::Float), Source::Bytes(s.clone().into_bytes())) {
                prop_assert!(kept.parse::<f64>().is_ok_and(f64::is_finite));
            }
        }

        #[test]
        fn a_time_of_day_reads_back_as_written(h in 0u8..30, m in 0u8..70, s in 0u8..70, fraction in "[0-9]{0,7}") {
            let text = if fraction.is_empty() {
                format!("{h:02}:{m:02}:{s:02}")
            } else {
                format!("{h:02}:{m:02}:{s:02}.{fraction}")
            };
            match time_of_day(&text) {
                Ok(t) => {
                    prop_assert!(h < 24 && m < 60 && s < 60 && fraction.len() <= 6);
                    prop_assert_eq!((t.hour, t.minute, t.second), (h, m, s));
                    let padded = format!("{fraction:0<6}");
                    prop_assert_eq!(t.micro, padded.parse::<u32>().expect("digits"));
                }
                Err(_) => prop_assert!(h >= 24 || m >= 60 || s >= 60 || fraction.len() > 6),
            }
        }

        #[test]
        fn any_time_text_is_read_without_a_panic(text in ".{0,20}") {
            let _ = time_of_day(&text);
        }
    }
}
