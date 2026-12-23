//! The values of the standard API's search parameters, as OpenEMR's
//! `TokenSearchValue`, `DateSearchField` and `CodeTypesService` read them
//! (`src/Services/Search/`, `AP6.99`, `AP6.100`).

use openemr_db::codes::types_for;
use openemr_db::periods::{Comparison, Period};

/// What OpenEMR searches for a token `value` (`AP6.99`).
pub(crate) fn codes(value: &str) -> Vec<String> {
    let Some((system, rest)) = value.split_once('|') else {
        return vec![value.to_owned()];
    };
    let code = rest.rsplit('|').next().unwrap_or_default();
    let types = types_for(system);
    if types.is_empty() {
        return vec![code.to_owned()];
    }
    types
        .iter()
        .map(|kind| {
            if code.is_empty() || code == "0" {
                String::new()
            } else if code.matches(':').count() == 1 {
                code.to_owned()
            } else {
                format!("{kind}:{code}")
            }
        })
        .collect()
}

/// `text` as a number of exactly `length` digits.
fn digits(text: &str, length: usize) -> Option<u32> {
    (text.len() == length && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// `text` split from the zone it ends with, in minutes east of UTC.
fn zone(text: &str) -> (&str, Option<i32>) {
    if let Some(rest) = text.strip_suffix('Z') {
        return (rest, Some(0));
    }
    let offset = || {
        let (rest, tail) = text.split_at_checked(text.len().checked_sub(6)?)?;
        let sign = match tail.get(..1)? {
            "+" => 1,
            "-" => -1,
            _ => return None,
        };
        let (hours, minutes) = tail.get(1..)?.split_once(':')?;
        let east = digits(hours, 2)? * 60 + digits(minutes, 2)?;
        Some((rest, sign * i32::try_from(east).ok()?))
    };
    offset().map_or((text, None), |(rest, east)| (rest, Some(east)))
}

/// The days in `month` of `year`.
const fn days_in(year: u32, month: u32) -> u32 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        _ => 31,
    }
}

/// The first and last time of day `text` (`hh:mm[:ss[.f]]`) names, each
/// `hh:mm:ss.mmm`.
fn time_of_day(text: &str) -> Option<(String, String)> {
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (text, None),
    };
    let mut parts = whole.split(':');
    let hour = digits(parts.next()?, 2)?.min(23);
    let minute = digits(parts.next()?, 2)?.min(59);
    let second = match parts.next() {
        Some(second) => Some(digits(second, 2)?.min(59)),
        None => None,
    };
    if parts.next().is_some() {
        return None;
    }
    let (first_part, last_part) = match fraction {
        None => ("000".to_owned(), "999".to_owned()),
        Some(f) => {
            if second.is_none() || f.len() > 9 || digits(f, f.len()).is_none() {
                return None;
            }
            let kept = &f[..f.len().min(3)];
            (format!("{kept:0<3}"), format!("{kept:9<3}"))
        }
    };
    Some((
        format!(
            "{hour:02}:{minute:02}:{:02}.{first_part}",
            second.unwrap_or(0)
        ),
        format!(
            "{hour:02}:{minute:02}:{:02}.{last_part}",
            second.unwrap_or(59)
        ),
    ))
}

/// The period a date parameter's `value` stands for (`AP6.100`).
pub(crate) fn period(value: &str) -> Option<Period> {
    let (comparison, rest) = match value.get(..2) {
        Some(prefix) if !prefix.bytes().any(|b| b.is_ascii_digit()) => {
            let comparison = match prefix {
                "eq" => Comparison::Inside,
                "ne" => Comparison::Outside,
                "lt" | "eb" => Comparison::Before,
                "le" => Comparison::UpTo,
                "gt" | "sa" => Comparison::After,
                "ge" => Comparison::From,
                _ => return None,
            };
            (comparison, &value[2..])
        }
        _ => (Comparison::Inside, value),
    };
    let (rest, zone) = zone(rest);
    let (date, time) = match rest.split_once('T') {
        Some((date, time)) => (date, Some(time_of_day(time)?)),
        None => (rest, None),
    };
    let mut parts = date.split('-');
    let year = digits(parts.next()?, 4)?;
    let month = match parts.next() {
        Some(month) => Some(digits(month, 2)?.clamp(1, 12)),
        None => None,
    };
    let (first_month, last_month) = (month.unwrap_or(1), month.unwrap_or(12));
    let last_day = days_in(year, last_month);
    let (first_day, last_day) = match parts.next() {
        Some(day) => {
            let day = digits(day, 2)?.clamp(1, last_day);
            (day, day)
        }
        None => (1, last_day),
    };
    if parts.next().is_some() {
        return None;
    }
    let (from, to) = time.unwrap_or_else(|| ("00:00:00.000".to_owned(), "23:59:59.999".to_owned()));
    // PostgreSQL has no year 0: it is before every date.
    let moment = |month: u32, day: u32, time: &str| {
        if year == 0 {
            "-infinity".to_owned()
        } else {
            format!("{year:04}-{month:02}-{day:02} {time}")
        }
    };
    Some(Period {
        comparison,
        start: moment(first_month, first_day, &from),
        end: moment(last_month, last_day, &to),
        zone,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(value: &str, start: &str, end: &str, zone: Option<i32>) {
        let found = period(value).map(|p| (p.start, p.end, p.zone));
        assert_eq!(
            found,
            Some((start.to_owned(), end.to_owned(), zone)),
            "{value}"
        );
    }

    #[test]
    fn a_date_names_its_whole_period() {
        check(
            "2024-02",
            "2024-02-01 00:00:00.000",
            "2024-02-29 23:59:59.999",
            None,
        );
        check(
            "ge2023-13-40",
            "2023-12-31 00:00:00.000",
            "2023-12-31 23:59:59.999",
            None,
        );
        check(
            "2020-01-02T03:04:05.6-05:30",
            "2020-01-02 03:04:05.600",
            "2020-01-02 03:04:05.699",
            Some(-330),
        );
        // With no day, `-05:00` is the zone.
        check(
            "2020-05:00",
            "2020-01-01 00:00:00.000",
            "2020-12-31 23:59:59.999",
            Some(-300),
        );
    }

    #[test]
    fn what_is_no_date_is_refused() {
        for value in [
            "",
            "2020-3",
            "ap2020",
            "xx2020",
            "20",
            "2020T10",
            "2020-01-02T03:04.5",
            "2020é",
        ] {
            assert_eq!(period(value), None, "{value}");
        }
    }

    #[test]
    fn a_known_system_names_its_code_types() {
        assert_eq!(codes("23-1011.00"), ["23-1011.00"]);
        assert_eq!(codes("urn:oid:1|2|3"), ["3"]);
        assert_eq!(codes("http://loinc.org|1-8"), ["LOINC:1-8"]);
        assert_eq!(codes("http://snomed.info/sct|5").len(), 3);
    }
}

/// Properties over random input (the `tasks.md` "Fuzzing" item): a search
/// parameter's value comes from anyone, so none may panic the reader.
#[cfg(test)]
mod properties {
    use super::{codes, days_in, period};
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn any_token_is_searched_for_something(value in ".{0,24}|[A-Za-z0-9-]{0,8}\\|[A-Za-z0-9:|]{0,12}") {
            prop_assert!(!codes(&value).is_empty());
        }

        #[test]
        fn any_date_value_is_a_period_or_none(value in ".{0,32}") {
            if let Some(found) = period(&value) {
                prop_assert!(found.start.len() >= 9 && found.end.len() >= 9);
            }
        }

        #[test]
        fn a_written_moment_is_read_in_order(
            prefix in "(eq|ne|lt|le|gt|ge|sa|eb)?",
            (year, month) in (1u32..=9999, 1u32..=12),
            day in 1u32..=31,
            time in prop::option::of((0u32..24, 0u32..60, 0u32..60)),
            zone in "(Z|[+-][01][0-9]:[0-5][0-9])?",
        ) {
            let day = day.min(days_in(year, month));
            let clock = time.map_or_else(String::new, |(h, m, s)| format!("T{h:02}:{m:02}:{s:02}{zone}"));
            let value = format!("{prefix}{year:04}-{month:02}-{day:02}{clock}");
            let found = period(&value).expect("a written moment");
            prop_assert!(found.start <= found.end, "{value}: {} > {}", found.start, found.end);
            let written = format!("{year:04}-{month:02}-{day:02}");
            prop_assert!(found.start.starts_with(&written));
        }
    }
}
