//! A value read from the source MySQL database (`MG3`): any value for any
//! column MUST NOT panic the conversion, which keeps it or refuses it.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openemr_migrate::convert::{Column, Date, Kind, Source, Time, convert};

type Input<'a> = (
    u8,
    bool,
    u8,
    &'a [u8],
    i64,
    u64,
    (u16, u8, u8),
    (u8, u8, u8, u32),
);

fuzz_target!(|input: Input| {
    let (
        kind,
        nullable,
        source,
        bytes,
        signed,
        unsigned,
        (year, month, day),
        (hour, minute, second, micro),
    ) = input;
    let kind = match kind % 13 {
        0 => Kind::Integer,
        1 => Kind::Text(None),
        2 => Kind::Text(Some(u32::from(kind / 13))),
        3 => Kind::Enum(vec!["a".to_owned(), "Yes".to_owned(), String::new()]),
        4 => Kind::Binary,
        5 => Kind::Uuid,
        6 => Kind::Date,
        7 => Kind::DateTime,
        8 => Kind::Timestamp,
        9 => Kind::Decimal,
        10 => Kind::Float,
        11 => Kind::Time,
        _ => Kind::Text(Some(1)),
    };
    let date = Date { year, month, day };
    let source = match source % 6 {
        0 => Source::Null,
        1 => Source::Signed(signed),
        2 => Source::Unsigned(unsigned),
        3 => Source::Bytes(bytes.to_vec()),
        4 => Source::Date(date),
        _ => Source::DateTime(
            date,
            Time {
                hour,
                minute,
                second,
                micro,
            },
        ),
    };
    let _ = convert(&Column { kind, nullable }, source);
});
