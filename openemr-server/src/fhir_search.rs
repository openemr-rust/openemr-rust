//! `GET /fhir/Patient` (`fhir:FH7.17`–`FH7.22`): its parameters, and the
//! `Bundle` it answers.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::login::global;
use openemr_db::patients::{self, Born, Criterion, Text};
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_patient;

/// The parameters OpenEMR knows that are not built here (`FH7.22`).
const NOT_BUILT: [&str; 1] = ["_revinclude"];

/// The patient's columns and an additional address's that each address
/// parameter searches (`FH7.319`).
const ADDRESSES: [(&str, &[&str], &[&str]); 4] = [
    (
        "address",
        &["street", "street_line_2", "postal_code", "city", "state"],
        &["line1", "line2", "zip", "city", "state", "district"],
    ),
    ("address-city", &["city"], &["city"]),
    ("address-postalcode", &["postal_code"], &["zip"]),
    ("address-state", &["state"], &["state"]),
];

/// The `patient_data` columns a `_sort` by each parameter orders by: those
/// of its search definition that `PatientService` allows (`FH7.318`).
const SORTS: [(&str, &[&str]); 14] = [
    ("identifier", &["pubpid"]),
    ("name", &["fname", "mname", "lname", "title"]),
    ("birthdate", &["dob"]),
    ("gender", &["sex"]),
    ("address", &["street", "postal_code", "city", "state"]),
    ("address-city", &["city"]),
    ("address-postalcode", &["postal_code"]),
    ("address-state", &["state"]),
    ("email", &["email"]),
    ("family", &["lname"]),
    ("given", &["fname", "mname"]),
    ("phone", &["phone_home", "phone_biz", "phone_cell"]),
    (
        "telecom",
        &["email", "phone_home", "phone_biz", "phone_cell"],
    ),
    ("_lastUpdated", &["last_updated"]),
];

/// The order a `_sort` asks for: each parameter it names, `-` before one
/// for descending; one that orders by no column is passed over.
fn sort_order(value: &str) -> Vec<(&'static str, bool)> {
    let mut order = Vec::new();
    for field in value.split(',') {
        let (name, up) = field
            .strip_prefix('-')
            .map_or((field, true), |name| (name, false));
        if let Some((_, columns)) = SORTS.iter().find(|(known, _)| *known == name) {
            order.extend(columns.iter().map(|column| (*column, up)));
        }
    }
    order
}

/// Why a search cannot be run.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// It asks for something not built yet.
    NotBuilt,
    /// This date parameter is not a date.
    BadDate(&'static str),
}

/// A search as it is to be run.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Search {
    /// Every one to hold; one with no value finds no one.
    pub criteria: Vec<Criterion>,
    /// At most this many, `0` for all.
    pub limit: i64,
    /// Skipped, when there is a limit.
    pub offset: i64,
    /// The columns ordered by, and whether ascending (`FH7.318`).
    pub order: Vec<(&'static str, bool)>,
}

/// The days of a `YYYY`, `YYYY-MM` or `YYYY-MM-DD` period; `Ok(None)` for
/// one that does not exist, `Err` for text that is no date.
fn period(text: &str) -> Result<Option<(String, String)>, Refused> {
    if text.contains('T') {
        return Err(Refused::NotBuilt);
    }
    let parts: Vec<&str> = text.split('-').collect();
    let number = |part: &str, width: usize| {
        (part.len() == width && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse::<u32>().ok())
            .flatten()
            .ok_or(Refused::BadDate("birthdate"))
    };
    let year = number(parts.first().copied().unwrap_or_default(), 4)?;
    let month = parts.get(1).map(|m| number(m, 2)).transpose()?;
    let day = parts.get(2).map(|d| number(d, 2)).transpose()?;
    if parts.len() > 3 {
        return Err(Refused::BadDate("birthdate"));
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = |month: u32| match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let (first, last) = match (month, day) {
        (None, _) => ((1, 1), (12, 31)),
        (Some(m), _) if !(1..=12).contains(&m) => return Ok(None),
        (Some(m), None) => ((m, 1), (m, days(m))),
        (Some(m), Some(d)) if !(1..=days(m)).contains(&d) => return Ok(None),
        (Some(m), Some(d)) => ((m, d), (m, d)),
    };
    if year == 0 {
        return Ok(None);
    }
    let day = |(m, d): (u32, u32)| format!("{year:04}-{m:02}-{d:02}");
    Ok(Some((day(first), day(last))))
}

/// How a date prefix compares (`FH7.19`); `ap` is not built.
fn comparison(prefix: &str, name: &'static str) -> Result<Born, Refused> {
    Ok(match prefix {
        "eq" => Born::In,
        "ne" => Born::Outside,
        "gt" | "sa" => Born::After,
        "lt" | "eb" => Born::Before,
        "ge" => Born::From,
        "le" => Born::Until,
        "ap" => return Err(Refused::NotBuilt),
        _ => return Err(Refused::BadDate(name)),
    })
}

/// The first and last instant of a `_lastUpdated` value's period, as
/// OpenEMR's `DateSearchField` reads it: `YYYY-MM-DD HH:MM:SS.ffffff`, then
/// the zone when one was given. `None` for text that is no date-time.
fn instant_period(text: &str) -> Option<(String, String)> {
    let digits = |s: &str, n: usize| {
        (s.len() >= n && s.as_bytes()[..n].iter().all(u8::is_ascii_digit))
            .then(|| s[..n].parse::<u32>().ok())
            .flatten()
    };
    // The database has no year 0.
    let year = digits(text, 4)?.max(1);
    let mut rest = &text[4..];
    let part = |rest: &mut &str, lead: char, n: usize| -> Option<u32> {
        let after = rest.strip_prefix(lead)?;
        let value = digits(after, n)?;
        *rest = &after[n..];
        Some(value)
    };
    let month = part(&mut rest, '-', 2);
    let day = part(&mut rest, '-', 2);
    let (hour, minute) = match part(&mut rest, 'T', 2) {
        Some(hour) => (Some(hour), Some(part(&mut rest, ':', 2)?)),
        None => (None, None),
    };
    let second = minute.and_then(|_| part(&mut rest, ':', 2));
    let mut fraction = None;
    if second.is_some()
        && let Some(after) = rest.strip_prefix('.')
    {
        let length = after.bytes().take_while(u8::is_ascii_digit).count();
        if !(1..=9).contains(&length) {
            return None;
        }
        fraction = Some(&after[..length.min(3)]);
        rest = &after[length..];
    }
    let zone = match rest {
        "" => "",
        "Z" => "Z",
        _ => {
            let b = rest.as_bytes();
            let shaped = b.len() == 6
                && matches!(b[0], b'+' | b'-')
                && b[3] == b':'
                && [1, 2, 4, 5].iter().all(|&i| b[i].is_ascii_digit())
                // As far from UTC as the database takes.
                && rest[1..3] <= *"15"
                && rest[4..6] <= *"59";
            if !shaped {
                return None;
            }
            rest
        }
    };
    let month = month.map_or((1, 12), |m| (m.clamp(1, 12), m.clamp(1, 12)));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last_day = match month.1 {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let day = day.map_or((1, last_day), |d| {
        (d.clamp(1, last_day), d.clamp(1, last_day))
    });
    let hour = hour.map_or((0, 23), |h| (h.min(23), h.min(23)));
    let minute = minute.map_or((0, 59), |m| (m.min(59), m.min(59)));
    let second = second.map_or((0, 59), |s| (s.min(59), s.min(59)));
    let milli = fraction.map_or((0, 999), |f| {
        let pad = |fill: char| {
            let mut padded = f.to_owned();
            while padded.len() < 3 {
                padded.push(fill);
            }
            padded.parse().unwrap_or(0)
        };
        (pad('0'), pad('9'))
    });
    let at = |pick: fn((u32, u32)) -> u32| {
        format!(
            "{year:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}000{zone}",
            pick(month),
            pick(day),
            pick(hour),
            pick(minute),
            pick(second),
            pick(milli)
        )
    };
    Some((at(|(a, _)| a), at(|(_, b)| b)))
}

/// `_lastUpdated` values, each with its prefix (`FH7.312`): how, and the
/// period's first and last instant.
pub(crate) fn instants(
    name: &'static str,
    values: &[&str],
) -> Result<Vec<(Born, String, String)>, Refused> {
    let mut periods = Vec::new();
    for value in values {
        let (prefix, text) = match value.char_indices().nth(2) {
            Some((at, _)) if !value[..at].bytes().any(|b| b.is_ascii_digit()) => {
                (&value[..at], &value[at..])
            }
            _ => ("eq", *value),
        };
        let how = comparison(prefix, name)?;
        let (first, last) = instant_period(text).ok_or(Refused::BadDate(name))?;
        periods.push((how, first, last));
    }
    Ok(periods)
}

/// Date values, each with its prefix (`FH7.19`): how, and the period.
pub(crate) fn dates(
    name: &'static str,
    values: &[&str],
) -> Result<Vec<(Born, String, String)>, Refused> {
    let mut periods = Vec::new();
    for value in values {
        let (prefix, date) = value
            .split_at_checked(2)
            .filter(|(p, _)| p.bytes().all(|b| b.is_ascii_lowercase()))
            .unwrap_or(("eq", value));
        let how = comparison(prefix, name)?;
        let found = period(date).map_err(|why| match why {
            Refused::BadDate(_) => Refused::BadDate(name),
            other @ Refused::NotBuilt => other,
        })?;
        if let Some((first, last)) = found {
            periods.push((how, first, last));
        }
    }
    Ok(periods)
}

/// The criterion of `name:missing` (`FH7.321`): one value, `true` or
/// `false`; otherwise, and for a date or reference, it finds no one, as
/// OpenEMR.
fn missing(name: &str, columns: &'static [&'static str], values: &[&str]) -> Criterion {
    let wanted = match values {
        ["true"] => Some(true),
        ["false"] => Some(false),
        _ => None,
    };
    let unsupported = matches!(name, "birthdate" | "_lastUpdated" | "generalPractitioner");
    // A patient's uuid is never missing.
    let columns = if name == "_id" {
        &["uuid"][..]
    } else {
        columns
    };
    match wanted.filter(|_| !unsupported) {
        Some(wanted) => match ADDRESSES.iter().find(|(known, _, _)| *known == name) {
            Some((_, ours, theirs)) => Criterion::Missing(ours, theirs, wanted),
            None => Criterion::Missing(columns, &[], wanted),
        },
        None => Criterion::Uuid(Vec::new()),
    }
}

/// The criterion of the parameter `name` with `modifier`, or `None` for one
/// OpenEMR does not know.
fn criterion(
    name: &str,
    modifier: Option<&str>,
    values: &[&str],
) -> Result<Option<Criterion>, Refused> {
    let columns: &'static [&'static str] = match name {
        "name" => &["fname", "mname", "lname", "title"],
        "family" => &["lname"],
        "given" => &["fname", "mname"],
        "identifier" => &["ss", "pubpid"],
        "gender" => &["sex"],
        "email" => &["email", "email_direct"],
        "active" => &["active"],
        "generalPractitioner" => &[],
        "phone" => &["phone_home", "phone_biz", "phone_cell"],
        "telecom" => &[
            "email",
            "email_direct",
            "phone_home",
            "phone_biz",
            "phone_cell",
        ],
        _ if ADDRESSES.iter().any(|(known, _, _)| *known == name) => &[],
        "_id" | "birthdate" | "_lastUpdated" => &[],
        _ => return Ok(None),
    };
    let token = matches!(
        name,
        "identifier"
            | "gender"
            | "email"
            | "phone"
            | "telecom"
            | "_id"
            | "birthdate"
            | "_lastUpdated"
    );
    if modifier == Some("missing") {
        return Ok(Some(missing(name, columns, values)));
    }
    // An active search takes `:exact`; any other modifier, as any value but
    // `true` and `false`, finds no one, as OpenEMR (`FH7.320`).
    if name == "active" {
        let read: Option<Vec<String>> = values
            .iter()
            .map(|v| match v.rsplit_once('|').map_or(*v, |(_, code)| code) {
                "true" => Some("1".to_owned()),
                "false" => Some("0".to_owned()),
                _ => None,
            })
            .collect();
        return Ok(Some(match read {
            Some(codes) if modifier.is_none_or(|m| m == "exact") => {
                Criterion::Text(columns, Text::Whole, codes)
            }
            _ => Criterion::Uuid(Vec::new()),
        }));
    }
    if (token || name == "generalPractitioner") && modifier.is_some() {
        return Err(Refused::NotBuilt);
    }
    let owned = || values.iter().map(|v| (*v).to_owned()).collect();
    Ok(Some(match name {
        "_id" => Criterion::Uuid(
            values
                .iter()
                .filter_map(|v| Uuid::try_parse(v).ok().filter(|_| v.len() == 36))
                .collect(),
        ),
        "birthdate" => Criterion::Born(dates("birthdate", values)?),
        "generalPractitioner" => Criterion::Provider(
            values
                .iter()
                .filter_map(|v| full_uuid(v.strip_prefix("Practitioner/").unwrap_or(v)))
                .collect(),
        ),
        "_lastUpdated" => Criterion::Changed(instants("_lastUpdated", values)?),
        "identifier" | "gender" | "email" | "phone" | "telecom" => {
            let values = values
                .iter()
                .map(|v| v.rsplit_once('|').map_or(*v, |(_, value)| value))
                .map(str::to_owned)
                .filter(|v| !v.is_empty())
                .collect();
            Criterion::Text(columns, Text::Whole, values)
        }
        _ => {
            let how = match modifier {
                Some("contains") => Text::Contains,
                Some("exact") => Text::Exact,
                _ => Text::Starts,
            };
            match ADDRESSES.iter().find(|(known, _, _)| *known == name) {
                Some((_, ours, theirs)) => Criterion::Address(ours, theirs, how, owned()),
                None => Criterion::Text(columns, how, owned()),
            }
        }
    }))
}

/// The search of the parameters `pairs`, in the order given
/// (`FH7.18`–`FH7.22`).
///
/// # Errors
///
/// [`Refused`] when it cannot be run.
pub fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let mut out = Search::default();
    let mut unknown = false;
    for (key, value) in pairs {
        let (name, modifier) = match key.split_once(':') {
            Some((name, modifier)) => (name, Some(modifier)),
            None => (key.as_str(), None),
        };
        if NOT_BUILT.contains(&name) {
            return Err(Refused::NotBuilt);
        }
        let values: Vec<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
        if values.is_empty() {
            continue;
        }
        let whole = || value.parse::<u32>().map_or(0, i64::from);
        match name {
            "_count" => out.limit = whole(),
            "_offset" => out.offset = whole(),
            // The last given counts, as PHP reads a query (`FH7.318`).
            "_sort" if modifier.is_none() => out.order = sort_order(value),
            "_sort" => return Err(Refused::NotBuilt),
            _ => match criterion(name, modifier, &values)? {
                Some(criterion) => out.criteria.push(criterion),
                None => unknown = true,
            },
        }
    }
    if unknown {
        out.criteria.push(Criterion::Uuid(Vec::new()));
    }
    Ok(out)
}

/// The refusal's answer.
pub(crate) fn refused(why: &Refused) -> Response {
    match why {
        Refused::NotBuilt => crate::api::failure(StatusCode::NOT_IMPLEMENTED, "Not implemented", 0),
        Refused::BadDate(name) => {
            let outcome = json!({
                "resourceType": "OperationOutcome",
                "issue": [{
                    "severity": "error",
                    "code": "invalid",
                    "diagnostics": format!("Search parameter '{name}' must be a FHIR date or dateTime, such as 2020-01-31 or 2020-01-31T13:45:00Z."),
                }],
            });
            (StatusCode::BAD_REQUEST, Json(outcome)).into_response()
        }
    }
}

/// `GET /fhir/Patient` for the site `site` and the raw query `query`
/// (`FH7.17`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    site: &str,
    query: Option<&str>,
    only: Option<Uuid>,
) -> Result<Response, openemr_db::Error> {
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    let mut search = match search(&pairs) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    // A patient's context: their own record and no other (`FH7.28`).
    if let Some(patient) = only {
        search.criteria.push(Criterion::Uuid(vec![patient]));
    }
    records::fill_missing_uuids(conn, Table::PatientData).await?;
    let found = patients::matching(
        conn,
        &search.criteria,
        &search.order,
        (search.limit, search.offset),
    )
    .await?;
    let context = fhir_patient::Context::load(conn).await?;
    let resources = found
        .iter()
        .map(|record| fhir_patient::resource(record, &context))
        .collect();
    bundle(conn, site, "Patient", resources).await
}

/// The answer to a read of an id that is not a uuid (`FH7.12`).
pub(crate) fn not_a_uuid() -> Response {
    let body = json!({"validationErrors": {"_id": "The search field argument was invalid, improperly formatted, or could not be parsed.  Inner message: UUID columns must be a valid UUID string"}});
    (StatusCode::BAD_REQUEST, Json(body)).into_response()
}

/// A uuid written in full.
pub(crate) fn full_uuid(value: &str) -> Option<Uuid> {
    Uuid::try_parse(value).ok().filter(|_| value.len() == 36)
}

/// A search by id and patient: the sets each record's uuid and patient must
/// be in, and the page.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ByPatient {
    pub(crate) ids: Vec<Vec<Uuid>>,
    pub(crate) patients: Vec<Vec<Uuid>>,
    pub(crate) limit: usize,
    pub(crate) offset: usize,
    /// Each `_lastUpdated` given, its periods (`FH7.313`).
    pub(crate) changed: Vec<Vec<(Born, String, String)>>,
    /// Each time the resource's own date-time parameter, such as a task's
    /// `authored-on`, is given, its periods (`FH7.325`).
    pub(crate) dated: Vec<Periods>,
}

/// The `rows` whose time, as `stamp` reads it, meets every set of
/// `periods` (one of each), as OpenEMR's SQL compares it: a row with none is
/// not found (`FH7.313`, `FH7.325`).
async fn within<T>(
    conn: &mut PgConnection,
    periods: &[Periods],
    mut rows: Vec<T>,
    stamp: impl Fn(&T) -> Option<&str>,
) -> Result<Vec<T>, openemr_db::Error> {
    if periods.is_empty() {
        return Ok(rows);
    }
    let mut wanted = Vec::new();
    for any in periods {
        let mut local_periods = Vec::new();
        for (how, first, last) in any {
            local_periods.push((*how, local(conn, first).await?, local(conn, last).await?));
        }
        wanted.push(local_periods);
    }
    rows.retain(|row| {
        let Some(at) = stamp(row).and_then(instant_of) else {
            return false;
        };
        wanted
            .iter()
            .all(|any| any.iter().any(|(how, a, b)| meets(*how, &at, (a, b))))
    });
    Ok(rows)
}

/// The periods one date-time parameter asks for: how each compares, and its
/// first and last instant.
pub(crate) type Periods = Vec<(Born, String, String)>;

/// The periods of a resource's own date-time parameter `name` given as
/// `value` (`FH7.325`), each read as `_lastUpdated` is (`FH7.312`); `None`
/// for an empty value.
pub(crate) fn date_time(name: &'static str, value: &str) -> Result<Option<Periods>, Refused> {
    let values: Vec<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
    if values.is_empty() {
        return Ok(None);
    }
    instants(name, &values).map(Some)
}

impl ByPatient {
    /// The record with the uuid `id`.
    pub(crate) fn one(id: Uuid) -> Self {
        Self {
            ids: vec![vec![id]],
            ..Self::default()
        }
    }

    /// The `rows` whose `column`, when they last changed, meets every
    /// `_lastUpdated` asked for (`FH7.313`), as OpenEMR's SQL compares it: a
    /// row with none is not found.
    ///
    /// # Errors
    ///
    /// [`openemr_db::Error`] when the database fails.
    pub(crate) async fn changed(
        &self,
        conn: &mut PgConnection,
        rows: Vec<Map<String, Value>>,
        column: &str,
    ) -> Result<Vec<Map<String, Value>>, openemr_db::Error> {
        self.changed_by(conn, rows, |row| row.get(column).and_then(Value::as_str))
            .await
    }

    /// The `rows` whose time of change, as `stamp` reads it, meets every
    /// `_lastUpdated` asked for, as [`Self::changed`].
    ///
    /// # Errors
    ///
    /// [`openemr_db::Error`] when the database fails.
    pub(crate) async fn changed_by<T>(
        &self,
        conn: &mut PgConnection,
        rows: Vec<T>,
        stamp: impl Fn(&T) -> Option<&str>,
    ) -> Result<Vec<T>, openemr_db::Error> {
        within(conn, &self.changed, rows, stamp).await
    }

    /// The `rows` whose `column` meets every period of the resource's own
    /// date-time parameter (`FH7.325`), compared as [`Self::changed`] compares
    /// `_lastUpdated`.
    ///
    /// # Errors
    ///
    /// [`openemr_db::Error`] when the database fails.
    pub(crate) async fn dated(
        &self,
        conn: &mut PgConnection,
        rows: Vec<Map<String, Value>>,
        column: &str,
    ) -> Result<Vec<Map<String, Value>>, openemr_db::Error> {
        within(conn, &self.dated, rows, |row| {
            row.get(column).and_then(Value::as_str)
        })
        .await
    }

    /// The `_lastUpdated` periods moved to the server's time, so that
    /// [`Self::changed_at`] may compare them.
    ///
    /// # Errors
    ///
    /// [`openemr_db::Error`] when the database fails.
    pub(crate) async fn localize(
        &mut self,
        conn: &mut PgConnection,
    ) -> Result<(), openemr_db::Error> {
        for any in &mut self.changed {
            for (_, first, last) in any.iter_mut() {
                *first = local(conn, first).await?;
                *last = local(conn, last).await?;
            }
        }
        Ok(())
    }

    /// Whether a record that last changed at `stamp` meets every
    /// `_lastUpdated`, once [`Self::localize`]d; one with none does not.
    pub(crate) fn changed_at(&self, stamp: Option<&str>) -> bool {
        if self.changed.is_empty() {
            return true;
        }
        let Some(at) = stamp.and_then(instant_of) else {
            return false;
        };
        self.changed
            .iter()
            .all(|any| any.iter().any(|(how, a, b)| meets(*how, &at, (a, b))))
    }

    /// One page of `rows`.
    pub(crate) fn page<T>(&self, rows: Vec<T>) -> Vec<T> {
        if self.limit == 0 {
            return rows;
        }
        rows.into_iter()
            .skip(self.offset)
            .take(self.limit)
            .collect()
    }
}

/// An instant in the server's time: one given in a zone is moved there.
async fn local(conn: &mut PgConnection, text: &str) -> Result<String, openemr_db::Error> {
    if text.len() > "YYYY-MM-DD HH:MM:SS.ffffff".len() {
        patients::local_instant(conn, text).await
    } else {
        Ok(text.to_owned())
    }
}

/// A stored time as `YYYY-MM-DD HH:MM:SS.ffffff`, a day being its midnight.
fn instant_of(stamp: &str) -> Option<String> {
    let stamp = stamp.replacen('T', " ", 1);
    match stamp.len() {
        10 => Some(format!("{stamp} 00:00:00.000000")),
        19.. => Some(format!("{}.000000", stamp.get(..19)?)),
        _ => None,
    }
}

/// Whether the instant `at` meets the period from `a` to `b` as `how` asks.
fn meets(how: Born, at: &str, (a, b): (&str, &str)) -> bool {
    let inside = a <= at && at <= b;
    match how {
        Born::In => inside,
        Born::Outside => !inside,
        Born::After => at > b,
        Born::Before => at < a,
        Born::From => at >= a,
        Born::Until => at <= b,
    }
}

/// The search of `by_patient` with `_lastUpdated` too (`FH7.313`), for
/// the resources that know when each record changed.
pub(crate) fn by_patient_changed(pairs: &[(String, String)]) -> Result<ByPatient, Refused> {
    let mut rest = Vec::new();
    let mut changed = Vec::new();
    for (key, value) in pairs {
        match key.split_once(':') {
            None if key == "_lastUpdated" => {
                let values: Vec<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
                if !values.is_empty() {
                    changed.push(instants("_lastUpdated", &values)?);
                }
            }
            Some(("_lastUpdated", _)) => return Err(Refused::NotBuilt),
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    let mut search = by_patient(&rest)?;
    search.changed = changed;
    Ok(search)
}

/// The parameters that name another resource.
const REFERENCES: [&str; 9] = [
    "patient",
    "subject",
    "encounter",
    "practitioner",
    "generalPractitioner",
    "focus",
    "owner",
    "requester",
    "part-of",
];

/// `query` with the type a reference parameter names in its modifier moved
/// to its values (`patient:Patient=x` as `patient=Patient/x`), when one does
/// (`FH7.348`).
pub(crate) fn without_types(query: &str) -> Option<String> {
    let typed = |part: &str| {
        let (key, value) = form_urlencoded::parse(part.as_bytes()).next()?;
        let (name, kind) = key.split_once(':')?;
        let is_type = kind.starts_with(|c: char| c.is_ascii_uppercase())
            && kind.bytes().all(|b| b.is_ascii_alphabetic());
        if !is_type || !REFERENCES.contains(&name) {
            return None;
        }
        let values: Vec<String> = value
            .split(',')
            .map(|v| {
                if v.is_empty() || v.contains('/') {
                    v.to_owned()
                } else {
                    format!("{kind}/{v}")
                }
            })
            .collect();
        let mut out = form_urlencoded::Serializer::new(String::new());
        out.append_pair(name, &values.join(","));
        Some(out.finish())
    };
    let parts: Vec<&str> = query.split('&').collect();
    parts.iter().any(|part| typed(part).is_some()).then(|| {
        parts
            .iter()
            .map(|part| typed(part).unwrap_or_else(|| (*part).to_owned()))
            .collect::<Vec<_>>()
            .join("&")
    })
}

/// The search of `_id`, `patient`, `_count` and `_offset` (`FH7.44`,
/// `FH7.50`); any other parameter finds nothing.
pub(crate) fn by_patient(pairs: &[(String, String)]) -> Result<ByPatient, Refused> {
    let mut search = ByPatient::default();
    for (key, value) in pairs {
        let (name, modifier) = match key.split_once(':') {
            Some((name, modifier)) => (name, Some(modifier)),
            None => (key.as_str(), None),
        };
        if ["_lastUpdated", "_sort", "_revinclude"].contains(&name) {
            return Err(Refused::NotBuilt);
        }
        let values: Vec<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
        if values.is_empty() {
            continue;
        }
        if modifier.is_some() && ["_id", "patient"].contains(&name) {
            return Err(Refused::NotBuilt);
        }
        match name {
            "_count" => search.limit = value.parse().unwrap_or(0),
            "_offset" => search.offset = value.parse().unwrap_or(0),
            "_id" => search
                .ids
                .push(values.iter().filter_map(|v| full_uuid(v)).collect()),
            "patient" => search.patients.push(
                values
                    .iter()
                    .filter_map(|v| full_uuid(v.strip_prefix("Patient/").unwrap_or(v)))
                    .collect(),
            ),
            _ => search.ids.push(Vec::new()),
        }
    }
    Ok(search)
}

/// Whether the day `day` meets one of the periods.
pub(crate) fn on(day: &str, periods: &[(openemr_db::patients::Born, String, String)]) -> bool {
    use openemr_db::patients::Born;
    periods.iter().any(|(how, first, last)| {
        let (first, last) = (first.as_str(), last.as_str());
        match how {
            Born::In => day >= first && day <= last,
            Born::Outside => day < first || day > last,
            Born::After => day > last,
            Born::Before => day < first,
            Born::From => day >= first,
            Born::Until => day <= last,
        }
    })
}

/// The `Bundle` of `resources`, of the type `kind` (`FH7.17`).
pub(crate) async fn bundle(
    conn: &mut PgConnection,
    site: &str,
    kind: &str,
    resources: Vec<Value>,
) -> Result<Response, openemr_db::Error> {
    let site_address = global(conn, "site_addr_oath", "").await?;
    let url = format!("{site_address}/apis/{site}/fhir/{kind}");
    let entries: Vec<Value> = resources
        .into_iter()
        .map(|resource| {
            let id = resource["id"].as_str().unwrap_or_default();
            json!({ "fullUrl": format!("{url}/{id}"), "resource": resource })
        })
        .collect();
    let (now, _) = openemr_db::patients::now(conn).await?;
    let mut bundle = json!({
        "meta": { "lastUpdated": now.replacen(' ', "T", 1) },
        "resourceType": "Bundle",
        "type": "collection",
        "total": entries.len(),
        "link": [{ "relation": "self", "url": url }],
    });
    if !entries.is_empty() {
        bundle["entry"] = Value::Array(entries);
    }
    Ok(Json(bundle).into_response())
}

#[cfg(test)]
mod tests {
    use super::{
        Refused, date_time, instant_of, instant_period, instants, meets, period, search, sort_order,
    };
    use openemr_db::patients::Born;
    use openemr_db::patients::Criterion;

    fn pairs(query: &str) -> Vec<(String, String)> {
        form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect()
    }

    #[test]
    fn a_date_time_parameter_is_read_as_last_updated_is() {
        let periods = date_time("authored-on", "ge2025-03,2025-03-01T09:00")
            .expect("dates")
            .expect("given");
        assert_eq!(periods.len(), 2, "FH7.325");
        assert_eq!(periods[0].0, Born::From);
        assert_eq!(date_time("authored-on", ""), Ok(None));
        assert_eq!(
            date_time("authored-on", "nope"),
            Err(Refused::BadDate("authored-on"))
        );
    }

    #[test]
    fn missing_takes_one_true_or_false() {
        let found = search(&pairs("_id:missing=false")).expect("search");
        assert_eq!(found.criteria, [Criterion::Missing(&["uuid"], &[], false)]);
        let none = search(&pairs("email:missing=yes")).expect("search");
        assert_eq!(none.criteria, [Criterion::Uuid(Vec::new())]);
        let dated = search(&pairs("birthdate:missing=true")).expect("search");
        assert_eq!(dated.criteria, [Criterion::Uuid(Vec::new())]);
    }

    #[test]
    fn a_sort_orders_by_the_allowed_columns_of_each_parameter() {
        assert_eq!(
            sort_order("-family,given,bogus,_id"),
            [("lname", false), ("fname", true), ("mname", true)]
        );
        assert_eq!(sort_order("birthdate"), [("dob", true)]);
        assert_eq!(sort_order(""), Vec::<(&str, bool)>::new());
    }

    #[test]
    fn a_stored_time_meets_a_period_as_sql_compares_it() {
        assert_eq!(
            instant_of("2025-01-08 10:05:00").as_deref(),
            Some("2025-01-08 10:05:00.000000")
        );
        assert_eq!(
            instant_of("2025-01-08").as_deref(),
            Some("2025-01-08 00:00:00.000000")
        );
        assert_eq!(instant_of("2025-01"), None);
        let at = "2025-01-08 10:05:00.000000";
        let minute = ("2025-01-08 10:05:00.000000", "2025-01-08 10:05:59.999000");
        assert!(meets(Born::In, at, minute));
        assert!(!meets(Born::Outside, at, minute));
        assert!(!meets(Born::After, at, minute));
        assert!(!meets(Born::Before, at, minute));
        assert!(meets(Born::From, at, minute));
        assert!(meets(Born::Until, at, minute));
    }

    #[test]
    fn an_instant_period_is_read_as_openemr_reads_it() {
        let both = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(
            instant_period("2025"),
            both("2025-01-01 00:00:00.000000", "2025-12-31 23:59:59.999000")
        );
        assert_eq!(
            instant_period("2024-02"),
            both("2024-02-01 00:00:00.000000", "2024-02-29 23:59:59.999000")
        );
        assert_eq!(
            instant_period("2025-01-05T10:30"),
            both("2025-01-05 10:30:00.000000", "2025-01-05 10:30:59.999000")
        );
        assert_eq!(
            instant_period("2025-01-05T10:30:15.5Z"),
            both("2025-01-05 10:30:15.500000Z", "2025-01-05 10:30:15.599000Z")
        );
        assert_eq!(
            instant_period("2025-01-05T10:30+05:00"),
            both(
                "2025-01-05 10:30:00.000000+05:00",
                "2025-01-05 10:30:59.999000+05:00"
            )
        );
        // Out-of-range parts are brought within range, as OpenEMR does.
        assert_eq!(
            instant_period("2025-13-40"),
            both("2025-12-31 00:00:00.000000", "2025-12-31 23:59:59.999000")
        );
        assert_eq!(
            instant_period("0000-00-00"),
            both("0001-01-01 00:00:00.000000", "0001-01-01 23:59:59.999000")
        );
        for bad in [
            "2025-01-05T10:30+16:00",
            "2025-01-05T10:30-05:60",
            "abc",
            "2025-1",
            "2025-01-05T10",
            "2025Z1",
            "2025-01-05T10:30:15.",
            "20255",
        ] {
            assert_eq!(instant_period(bad), None, "{bad}");
        }
        assert_eq!(
            instants("_lastUpdated", &["ge2025"]).map(|p| p.len()),
            Ok(1)
        );
        assert_eq!(
            instants("_lastUpdated", &["GE2025"]),
            Err(Refused::BadDate("_lastUpdated"))
        );
        assert_eq!(
            instants("_lastUpdated", &["ap2025"]),
            Err(Refused::NotBuilt)
        );
    }

    #[test]
    fn periods_cover_their_year_month_or_day() {
        let days = |t| period(t).map(|p| p.map(|(a, b)| format!("{a} {b}")));
        assert_eq!(days("1980"), Ok(Some("1980-01-01 1980-12-31".to_owned())));
        assert_eq!(
            days("1980-02"),
            Ok(Some("1980-02-01 1980-02-29".to_owned()))
        );
        assert_eq!(
            days("1900-02"),
            Ok(Some("1900-02-01 1900-02-28".to_owned()))
        );
        assert_eq!(days("1980-02-30"), Ok(None));
        assert_eq!(days("1980-13"), Ok(None));
        for bad in ["abc", "80", "1980-2", "1980-02-03-04"] {
            assert_eq!(days(bad), Err(Refused::BadDate("birthdate")), "{bad}");
        }
        assert_eq!(days("1980-02-03T10:00"), Err(Refused::NotBuilt));
    }

    /// `FH7.348`: only a type is moved, and only of a reference.
    #[test]
    fn a_reference_takes_its_type_as_a_modifier() {
        let moved = |query| super::without_types(query);
        assert_eq!(
            moved("_count=5&patient%3APatient=a,Patient/b&status=x").as_deref(),
            Some("_count=5&patient=Patient%2Fa%2CPatient%2Fb&status=x")
        );
        assert_eq!(
            moved("owner:Practitioner=a").as_deref(),
            Some("owner=Practitioner%2Fa")
        );
        assert_eq!(
            moved("patient:Group=a").as_deref(),
            Some("patient=Group%2Fa")
        );
        for query in [
            "patient=a",
            "patient:missing=true",
            "patient:=a",
            "code:Patient=a",
            "",
        ] {
            assert_eq!(moved(query), None, "{query}");
        }
    }

    #[test]
    fn what_is_not_built_is_refused_not_ignored() {
        for query in [
            "_sort:x=family",
            "generalPractitioner:x=b",
            "email:exact=a",
            "gender:not=male",
            "birthdate=ap1980",
        ] {
            assert_eq!(search(&pairs(query)), Err(Refused::NotBuilt), "{query}");
        }
    }

    #[test]
    fn a_parameter_openemr_does_not_know_finds_no_one() {
        let found = search(&pairs("family=a&_format=json")).expect("search");
        assert_eq!(found.criteria.last(), Some(&Criterion::Uuid(Vec::new())));
        assert_eq!(
            search(&pairs("name=&_count=abc")).expect("search").criteria,
            []
        );
    }

    #[test]
    fn a_parameter_given_twice_holds_twice() {
        let both = search(&pairs("birthdate=ge1975&birthdate=le1980")).expect("search");
        assert_eq!(both.criteria.len(), 2, "FH7.21");
    }
}

/// Properties over random input (the `tasks.md` "Fuzzing" item): the FHIR
/// search parameters come from anyone, so no value may panic the parser,
/// and what it accepts keeps its stated shape.
#[cfg(test)]
mod properties {
    use super::{ByPatient, Refused, by_patient, dates, period, search};
    use openemr_db::patients::Criterion;
    use proptest::prelude::*;

    /// A parameter name: one the search knows, one it does not build, or any.
    fn name() -> impl Strategy<Value = String> {
        prop_oneof![
            prop::sample::select(vec![
                "name",
                "family",
                "given",
                "identifier",
                "gender",
                "_id",
                "birthdate",
                "_count",
                "_offset",
                "patient",
                "_lastUpdated",
                "address",
                "foo",
            ])
            .prop_map(str::to_owned),
            ".{0,12}",
        ]
    }

    /// A name, perhaps with a modifier.
    fn key() -> impl Strategy<Value = String> {
        (name(), prop::option::of("[a-z]{0,8}|.{0,4}")).prop_map(
            |(name, modifier)| match modifier {
                Some(modifier) => format!("{name}:{modifier}"),
                None => name,
            },
        )
    }

    /// A value: dates with prefixes, uuids, lists, or any text.
    fn value() -> impl Strategy<Value = String> {
        prop_oneof![
            "(eq|ne|gt|lt|ge|le|sa|eb|ap|xx)?[0-9]{4}(-[0-9]{2}(-[0-9]{2})?)?",
            "(Patient/)?[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}",
            "[0-9]{1,12}",
            "[^,]{0,8}(,[^,]{0,8}){0,3}",
            ".{0,24}",
        ]
    }

    fn pairs() -> impl Strategy<Value = Vec<(String, String)>> {
        prop::collection::vec((key(), value()), 0..6)
    }

    /// A real calendar day, `YYYY-MM-DD`, from year 1.
    fn day() -> impl Strategy<Value = String> {
        (1u32..=9999, 1u32..=12, 1u32..=31).prop_filter_map("a real day", |(y, m, d)| {
            let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
            let last = match m {
                2 if leap => 29,
                2 => 28,
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            (d <= last).then(|| format!("{y:04}-{m:02}-{d:02}"))
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn any_patient_search_is_run_or_refused(pairs in pairs()) {
            if let Ok(found) = search(&pairs) {
                prop_assert!(found.limit >= 0 && found.offset >= 0);
                for criterion in &found.criteria {
                    if let Criterion::Born(periods) = criterion {
                        for (_, first, last) in periods {
                            prop_assert!(first.len() == 10 && last.len() == 10 && first <= last);
                        }
                    }
                }
            }
        }

        #[test]
        fn an_unknown_parameter_finds_no_one(value in "[a-z0-9]{1,8}") {
            let found = search(&[("zz-unknown".to_owned(), value)]).unwrap();
            prop_assert_eq!(found.criteria, vec![Criterion::Uuid(Vec::new())]);
        }

        #[test]
        fn a_real_day_is_that_day_alone(day in day()) {
            prop_assert_eq!(period(&day), Ok(Some((day.clone(), day.clone()))));
            let born = dates("birthdate", &[&format!("ge{day}")]).unwrap();
            prop_assert_eq!(born.len(), 1);
            prop_assert_eq!(&born[0].1, &day);
        }

        #[test]
        fn any_date_text_is_a_period_none_or_refused(text in ".{0,16}") {
            match period(&text) {
                Ok(Some((first, last))) => prop_assert!(first <= last && first.len() == 10),
                Ok(None) | Err(Refused::NotBuilt | Refused::BadDate(_)) => {}
            }
        }

        #[test]
        fn any_search_by_patient_is_run_or_refused(pairs in pairs()) {
            if let Ok(found) = by_patient(&pairs) {
                let rows: Vec<usize> = (0..50).collect();
                prop_assert!(found.page(rows).len() <= 50);
            }
        }

        #[test]
        fn a_patient_reference_is_its_uuid(id in any::<u128>()) {
            let uuid = uuid::Uuid::from_u128(id);
            let found = by_patient(&[("patient".to_owned(), format!("Patient/{uuid}"))]).unwrap();
            prop_assert_eq!(found.patients, vec![vec![uuid]]);
        }

        #[test]
        fn a_page_is_at_most_its_limit(limit in 0usize..100, offset in any::<usize>(), rows in 0usize..200) {
            let search = ByPatient { limit, offset, ..ByPatient::default() };
            let page = search.page((0..rows).collect::<Vec<_>>());
            if limit == 0 {
                prop_assert_eq!(page.len(), rows);
            } else {
                prop_assert!(page.len() <= limit);
            }
        }
    }
}
