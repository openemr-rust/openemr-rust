//! The FHIR `Observation` resource for vital signs (`fhir:FH7.59`–`FH7.64`),
//! as OpenEMR's `FhirObservationVitalsService` builds it from the vitals the
//! standard API also answers.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_vitals;
use openemr_db::records::{self, Table};
use openemr_db::vitals::{self, By};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use openemr_db::login::global;

use crate::fhir_encounter::{Asking, given, instant, may_see};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient, dates, full_uuid, not_a_uuid, refused,
};

mod resource;

use resource::{CODES, resource};

/// The code searched for as the observation that carries it.
fn base_code(code: &str) -> &str {
    match code {
        "8480-6" | "8462-4" => "85354-9",
        "3151-8" | "3150-0" => "59408-5",
        other => other,
    }
}

/// A search: by id and patient, the codes wanted, and the days.
#[derive(Debug, Default, PartialEq, Eq)]
struct Search {
    by: ByPatient,
    codes: Vec<Vec<String>>,
    days: Vec<Vec<(openemr_db::patients::Born, String, String)>>,
}

/// The values of one parameter, any system before a `|` dropped.
fn tokens(value: &str) -> Vec<&str> {
    value
        .split(',')
        .filter(|v| !v.is_empty())
        .map(|v| v.rsplit('|').next().unwrap_or(v))
        .collect()
}

/// The search of the parameters `pairs` (`FH7.61`, `FH7.64`): it must say it
/// is for vital signs.
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let (mut codes, mut days, mut rest) = (Vec::new(), Vec::new(), Vec::new());
    let mut vital = false;
    for (key, value) in pairs {
        let values = tokens(value);
        match key.as_str() {
            "category" if !values.is_empty() => {
                if values.iter().any(|v| *v != "vital-signs") {
                    return Err(Refused::NotBuilt);
                }
                vital = true;
            }
            "code" if !values.is_empty() => {
                let wanted: Vec<String> = values.iter().map(|v| base_code(v).to_owned()).collect();
                if wanted.iter().any(|w| !CODES.contains(&w.as_str())) {
                    return Err(Refused::NotBuilt);
                }
                vital = true;
                codes.push(wanted);
            }
            "date" if !values.is_empty() => days.push(dates("date", &values)?),
            "category:not" | "code:not" | "date:missing" => return Err(Refused::NotBuilt),
            "category" | "code" | "date" => {}
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    let by = by_patient(&rest)?;
    if !vital && by.ids.is_empty() {
        return Err(Refused::NotBuilt);
    }
    Ok(Search { by, codes, days })
}

/// Whether the day `day` meets one of the periods.
fn on(day: &str, periods: &[(openemr_db::patients::Born, String, String)]) -> bool {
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

/// Whether scopes limited to the categories `only` reach vital signs.
fn reached(only: Option<&[String]>) -> bool {
    only.is_none_or(|only| only.iter().any(|c| tokens(c) == ["vital-signs"]))
}

/// The forms to read: the observation's, each named patient's, or all.
async fn forms(
    conn: &mut PgConnection,
    search: &Search,
) -> Result<Vec<Map<String, Value>>, openemr_db::Error> {
    let metric = matches!(
        global(conn, "units_of_measurement", "1").await?.as_str(),
        "2" | "4"
    );
    let mut rows = Vec::new();
    if let Some(ids) = search.by.ids.first() {
        for id in ids {
            if let Some((form, _)) = fhir_vitals::observation(conn, *id).await? {
                rows.extend(vitals::rows(conn, By::Uuid(form)).await?);
            }
        }
    } else if let Some(patients) = search.by.patients.last() {
        for patient in patients {
            rows.extend(vitals::rows(conn, By::Patient(*patient)).await?);
        }
    } else {
        rows = vitals::rows(conn, By::All).await?;
    }
    Ok(vitals::records(rows, metric))
}

/// Whether the form is one `asking` may see and the search wants (`FH7.62`).
async fn shown(
    conn: &mut PgConnection,
    search: &Search,
    record: &Map<String, Value>,
    asking: Asking<'_>,
) -> Result<bool, openemr_db::Error> {
    let patient = given(record, "puuid").and_then(full_uuid);
    let theirs = |set: &Vec<Uuid>| patient.is_some_and(|p| set.contains(&p));
    if !search.by.patients.iter().all(theirs) {
        return Ok(false);
    }
    let day = given(record, "date").and_then(|d| d.get(..10));
    if !search
        .days
        .iter()
        .all(|periods| day.is_some_and(|day| on(day, periods)))
    {
        return Ok(false);
    }
    let Asking::Staff(username) = asking else {
        return Ok(true);
    };
    let Some(encounter) = given(record, "euuid").and_then(full_uuid) else {
        return Ok(true);
    };
    let mut marked = Map::new();
    if let Some(sensitivity) = fhir_vitals::sensitivity(conn, encounter).await? {
        marked.insert("sensitivity".to_owned(), Value::String(sensitivity));
    }
    may_see(conn, username, &marked).await
}

/// The resources of `search` that `asking` may see, one page of them.
async fn found(
    conn: &mut PgConnection,
    mut search: Search,
    asking: Asking<'_>,
    only: Option<&[String]>,
) -> Result<Vec<Value>, openemr_db::Error> {
    if !reached(only) {
        return Ok(Vec::new());
    }
    for table in [
        Table::FormVitals,
        Table::PatientData,
        Table::Users,
        Table::FormEncounter,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.by.patients.push(vec![patient]);
    }
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let mut out = Vec::new();
    for record in forms(conn, &search).await? {
        let Some(form) = given(&record, "uuid").and_then(full_uuid) else {
            continue;
        };
        if !shown(conn, &search, &record, asking).await? {
            continue;
        }
        let ids = fhir_vitals::observation_ids(conn, form, &CODES).await?;
        for (code, id) in CODES.iter().zip(&ids) {
            let wanted = search.codes.iter().all(|set| set.iter().any(|c| c == code))
                && search.by.ids.iter().all(|set| set.contains(id));
            if wanted {
                out.push(resource(code, *id, &ids, &record, &|time| {
                    instant(time, &offset)
                }));
            }
        }
    }
    Ok(search.by.page(out))
}

/// `GET /fhir/Observation/:uuid` (`FH7.61`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn one(
    conn: &mut PgConnection,
    id: &str,
    asking: Asking<'_>,
    only: Option<&[String]>,
) -> Result<Response, openemr_db::Error> {
    let Some(uuid) = full_uuid(id) else {
        return Ok(not_a_uuid());
    };
    let by_id = Search {
        by: ByPatient::one(uuid),
        ..Search::default()
    };
    let mut resources = found(conn, by_id, asking, only).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/Observation` (`FH7.61`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn list(
    conn: &mut PgConnection,
    site: &str,
    query: Option<&str>,
    asking: Asking<'_>,
    only: Option<&[String]>,
) -> Result<Response, openemr_db::Error> {
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    let search = match search(&pairs) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, search, asking, only).await?;
    bundle(conn, site, "Observation", resources).await
}

#[cfg(test)]
mod tests {
    use super::{Refused, reached, search};

    fn pairs(query: &str) -> Vec<(String, String)> {
        form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect()
    }

    #[test]
    fn a_search_must_be_for_vital_signs() {
        for query in [
            "",
            "patient=9a0e0000-0000-4000-8000-0000000000ba",
            "category=laboratory",
            "category=vital-signs,laboratory",
            "code=96607-7",
        ] {
            assert_eq!(search(&pairs(query)), Err(Refused::NotBuilt), "{query}");
        }
        let found = search(&pairs("code=http://loinc.org|8480-6")).expect("search");
        assert_eq!(found.codes, [["85354-9"]]);
    }

    #[test]
    fn a_scope_for_other_categories_reaches_no_vital_sign() {
        let of = |c: &str| vec![format!("http://x/CodeSystem/observation-category|{c}")];
        assert!(reached(None));
        assert!(reached(Some(&of("vital-signs"))));
        assert!(!reached(Some(&of("laboratory"))));
        assert!(!reached(Some(&[])));
    }
}
