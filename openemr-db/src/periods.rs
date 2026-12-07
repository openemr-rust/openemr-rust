//! Date searches, as OpenEMR's `SearchFieldStatementResolver` writes them
//! (`src/Services/Search/`, `AP6.100`).

use crate::records::Bind;

/// How a date column stands to a period (`AP6.100`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    /// Inside it.
    Inside,
    /// Outside it.
    Outside,
    /// Before its start.
    Before,
    /// Up to its end.
    UpTo,
    /// After its end.
    After,
    /// From its start.
    From,
}

/// A period of time and how a column is to stand to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Period {
    /// The comparison.
    pub comparison: Comparison,
    /// The first moment, as a timestamp's text.
    pub start: String,
    /// The last moment, as a timestamp's text.
    pub end: String,
    /// The minutes east of UTC the moments were given in; `None` for the
    /// database's local time.
    pub zone: Option<i32>,
}

/// The SQL for the moment bound as `$n`.
fn moment(n: usize, zone: Option<i32>) -> String {
    match zone {
        None => format!("${n}::text::timestamp"),
        Some(minutes) => format!(
            "((${n}::text::timestamp - make_interval(mins => {minutes})) \
             AT TIME ZONE 'UTC')::timestamp"
        ),
    }
}

/// The condition one period makes on `column` (the caller's constant),
/// comparing whole days when `by_day`.
pub(crate) fn condition(
    column: &str,
    wanted: &Period,
    by_day: bool,
    binds: &mut Vec<Bind>,
) -> String {
    let mut bound = |text: &str| {
        binds.push(Bind::Text(text.to_owned()));
        let moment = moment(binds.len(), wanted.zone);
        if by_day {
            format!("({moment})::date")
        } else {
            moment
        }
    };
    match wanted.comparison {
        Comparison::Inside | Comparison::Outside => {
            let (start, end) = (bound(&wanted.start), bound(&wanted.end));
            let not = if wanted.comparison == Comparison::Outside {
                "NOT "
            } else {
                ""
            };
            format!("{column} {not}BETWEEN {start} AND {end}")
        }
        Comparison::Before => format!("{column} < {}", bound(&wanted.start)),
        Comparison::UpTo => format!("{column} <= {}", bound(&wanted.end)),
        Comparison::After => format!("{column} > {}", bound(&wanted.end)),
        Comparison::From => format!("{column} >= {}", bound(&wanted.start)),
    }
}
