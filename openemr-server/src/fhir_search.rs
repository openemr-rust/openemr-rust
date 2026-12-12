//! `GET /fhir/Patient` (`fhir:FH7.17`–`FH7.22`): its parameters, and the
//! `Bundle` it answers.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::login::global;
use openemr_db::patients::{self, Born, Criterion, Text};
use openemr_db::records::{self, Table};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_patient;

/// The parameters OpenEMR knows that are not built here (`FH7.22`).
const NOT_BUILT: [&str; 12] = [
    "address",
    "address-city",
    "address-postalcode",
    "address-state",
    "active",
    "email",
    "phone",
    "telecom",
    "_lastUpdated",
    "generalPractitioner",
    "_sort",
    "_revinclude",
];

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
        let how = match prefix {
            "eq" => Born::In,
            "ne" => Born::Outside,
            "gt" | "sa" => Born::After,
            "lt" | "eb" => Born::Before,
            "ge" => Born::From,
            "le" => Born::Until,
            "ap" => return Err(Refused::NotBuilt),
            _ => return Err(Refused::BadDate(name)),
        };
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
        "_id" | "birthdate" => &[],
        _ => return Ok(None),
    };
    let token = matches!(name, "identifier" | "gender" | "_id" | "birthdate");
    if modifier == Some("missing") || (token && modifier.is_some()) {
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
        "identifier" | "gender" => {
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
            Criterion::Text(columns, how, owned())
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
    let found = patients::matching(conn, &search.criteria, (search.limit, search.offset)).await?;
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
}

impl ByPatient {
    /// The record with the uuid `id`.
    pub(crate) fn one(id: Uuid) -> Self {
        Self {
            ids: vec![vec![id]],
            ..Self::default()
        }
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
    use super::{Refused, period, search};
    use openemr_db::patients::Criterion;

    fn pairs(query: &str) -> Vec<(String, String)> {
        form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect()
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

    #[test]
    fn what_is_not_built_is_refused_not_ignored() {
        for query in [
            "address=x",
            "_sort=family",
            "family=a&email=b",
            "gender:not=male",
            "birthdate=ap1980",
            "name:missing=true",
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
