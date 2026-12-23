//! The FHIR `Encounter` resource (`fhir:FH7.30`–`FH7.35`), as OpenEMR's
//! `FhirEncounterService` builds it from the encounter record the standard
//! API also answers (`AP6.50`).

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_core::access::Wanted;
use openemr_db::encounters::{self, Visit};
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, dates, full_uuid, not_a_uuid, refused,
};

/// Who is asking: a staff user, whose sensitivity ACLs apply, or a patient's
/// context, which finds only that patient.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Asking<'a> {
    /// The staff or system user `username`.
    Staff(&'a str),
    /// A token bound to this patient.
    Patient(Uuid),
}

const PARTICIPATION: &str = "http://terminology.hl7.org/CodeSystem/v3-ParticipationType";

/// The record's text, when it has some: PHP's `!empty`.
pub(crate) fn given<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record
        .get(key)
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty() && *v != "0")
}

fn reference(kind: &str, id: &str) -> Value {
    json!({ "reference": format!("{kind}/{id}"), "type": kind })
}

/// A coding, its display left out when there is none.
pub(crate) fn coding(system: &str, code: &str, display: Option<&str>) -> Value {
    let mut coding = json!({ "system": system, "code": code });
    if let Some(display) = display {
        coding["display"] = json!(display.trim());
    }
    coding
}

/// A stored time with the offset after it (`FH7.15`).
pub(crate) fn instant(stored: &str, offset: &str) -> String {
    format!("{}{offset}", stored.replacen(' ', "T", 1))
}

fn participants(record: &Map<String, Value>, start: &Value) -> Vec<Value> {
    [
        ("provider_uuid", "PPRF", "Primary Performer"),
        ("referrer_uuid", "REF", "Referrer"),
    ]
    .into_iter()
    .filter_map(|(key, code, display)| {
        let id = given(record, key)?;
        Some(json!({
            "type": [{ "coding": [coding(PARTICIPATION, code, Some(display))] }],
            "period": { "start": start },
            "individual": reference("Practitioner", id),
        }))
    })
    .collect()
}

/// The resource of the encounter `record` (`FH7.31`), `offset` the database
/// session's.
fn resource(record: &Map<String, Value>, offset: &str) -> Value {
    let id = record
        .get("euuid")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let class = given(record, "class_code").map_or_else(
        || {
            let absent = "http://terminology.hl7.org/CodeSystem/data-absent-reason";
            json!({ "coding": [coding(absent, "unknown", Some("Unknown"))] })
        },
        |code| {
            let act = "http://terminology.hl7.org/CodeSystem/v3-ActCode";
            coding(act, code, given(record, "class_title"))
        },
    );
    let check_up = coding(
        "http://snomed.info/sct",
        "185349003",
        Some("Encounter for check up (procedure)"),
    );
    let mut out = json!({
        "resourceType": "Encounter",
        "id": id,
        "meta": { "versionId": "1" },
        "identifier": [{ "system": format!("urn:uuid:{}", id.to_lowercase()), "value": id }],
        "status": "finished",
        "class": class,
        "type": [{ "coding": [check_up] }],
    });
    if let Some(updated) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(updated, offset));
    }
    if let Some(patient) = given(record, "puuid") {
        out["subject"] = reference("Patient", patient);
    }
    if let Some(date) = given(record, "date") {
        let start = json!(instant(date, offset));
        let who = participants(record, &start);
        if !who.is_empty() {
            out["participant"] = Value::Array(who);
        }
        out["period"] = json!({ "start": start });
    }
    if let Some(reason) = given(record, "reason") {
        out["reasonCode"] = json!([{ "text": reason.trim() }]);
    }
    if let Some(disposition) = given(record, "discharge_disposition") {
        let system = "http://terminology.hl7.org/CodeSystem/discharge-disposition";
        let title = given(record, "discharge_disposition_text");
        out["hospitalization"] =
            json!({ "dischargeDisposition": { "coding": [coding(system, disposition, title)] } });
    }
    if let Some(facility) = given(record, "facility_uuid") {
        out["serviceProvider"] = reference("Organization", facility);
        if let Some(location) = given(record, "facility_location_uuid") {
            out["location"] = json!([{ "location": reference("Location", location) }]);
        }
    }
    out
}

/// Whether `username` may see the record's encounter sensitivity (`FH7.33`).
pub(crate) async fn may_see(
    conn: &mut PgConnection,
    username: &str,
    record: &Map<String, Value>,
) -> Result<bool, openemr_db::Error> {
    match given(record, "sensitivity") {
        None => Ok(true),
        Some(sensitivity) => {
            openemr_db::access::check(conn, username, "sensitivities", sensitivity, Wanted::Any)
                .await
        }
    }
}

/// How many encounters are read at once to fill a page, at least and at most.
const READ: (i64, i64) = (100, 2000);

/// The encounters meeting `criteria` that `asking` may see (`FH7.32`,
/// `FH7.33`) and that changed when `changed` asks: `limit` of them after
/// `skip`, or all when `limit` is 0. For a page, no more encounters are read
/// than it takes to fill it.
async fn visible(
    conn: &mut PgConnection,
    mut criteria: Vec<Visit>,
    asking: Asking<'_>,
    changed: &ByPatient,
    (limit, skip): (usize, usize),
) -> Result<Vec<Map<String, Value>>, openemr_db::Error> {
    for table in [
        Table::FormEncounter,
        Table::PatientData,
        Table::Users,
        Table::Facility,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        criteria.push(Visit::Patients(vec![patient]));
    }
    if limit == 0 {
        let rows = encounters::search(conn, &criteria, None).await?;
        let rows = allowed(conn, rows, asking).await?;
        return changed.changed(conn, rows, "last_update").await;
    }
    // The page is of what the caller may see, so pages have no holes.
    let wanted = skip.saturating_add(limit);
    let (least, most) = READ;
    let mut size = i64::try_from(wanted).unwrap_or(most).clamp(least, most);
    let (mut at, mut out) = (0, Vec::new());
    while out.len() < wanted {
        let rows = encounters::search(conn, &criteria, Some((size, at))).await?;
        if rows.is_empty() {
            break;
        }
        let rows = allowed(conn, rows, asking).await?;
        out.extend(changed.changed(conn, rows, "last_update").await?);
        at += size;
        size = (size * 2).min(most);
    }
    Ok(out.into_iter().skip(skip).take(limit).collect())
}

/// Those of `rows` that `asking` may see (`FH7.33`).
async fn allowed(
    conn: &mut PgConnection,
    rows: Vec<Map<String, Value>>,
    asking: Asking<'_>,
) -> Result<Vec<Map<String, Value>>, openemr_db::Error> {
    let Asking::Staff(username) = asking else {
        return Ok(rows);
    };
    let mut out = Vec::new();
    for row in rows {
        if may_see(conn, username, &row).await? {
            out.push(row);
        }
    }
    Ok(out)
}

/// `GET /fhir/Encounter/:uuid` (`FH7.30`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn one(
    conn: &mut PgConnection,
    id: &str,
    asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    let Some(uuid) = full_uuid(id) else {
        return Ok(not_a_uuid());
    };
    let by_id = vec![Visit::Ids(vec![uuid])];
    let rows = visible(conn, by_id, asking, &ByPatient::default(), (0, 0)).await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(rows.first().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |record| Json(resource(record, &offset)).into_response(),
    ))
}

/// A search: its criteria, and its page.
type Page = (Vec<Visit>, usize, usize);

/// The search of the parameters `pairs` (`FH7.30`, `FH7.34`, `FH7.35`).
fn search(pairs: &[(String, String)]) -> Result<Page, Refused> {
    let (mut criteria, mut limit, mut offset) = (Vec::new(), 0, 0);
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
        if modifier.is_some() && ["_id", "patient", "date"].contains(&name) {
            return Err(Refused::NotBuilt);
        }
        match name {
            "_count" => limit = value.parse().unwrap_or(0),
            "_offset" => offset = value.parse().unwrap_or(0),
            "_id" => criteria.push(Visit::Ids(
                values.iter().filter_map(|v| full_uuid(v)).collect(),
            )),
            "patient" => criteria.push(Visit::Patients(
                values
                    .iter()
                    .filter_map(|v| full_uuid(v.strip_prefix("Patient/").unwrap_or(v)))
                    .collect(),
            )),
            "date" => criteria.push(Visit::On(dates("date", &values)?)),
            _ => criteria.push(Visit::Ids(Vec::new())),
        }
    }
    Ok((criteria, limit, offset))
}

/// `GET /fhir/Encounter` (`FH7.30`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn list(
    conn: &mut PgConnection,
    site: &str,
    query: Option<&str>,
    asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    // When each changed is kept apart, on `last_update` (`FH7.313`).
    let (stamps, rest): (Vec<_>, Vec<_>) =
        pairs.into_iter().partition(|(k, _)| k == "_lastUpdated");
    let (changed, (criteria, limit, skip)) = match (by_patient_changed(&stamps), search(&rest)) {
        (Ok(changed), Ok(search)) => (changed, search),
        (Err(why), _) | (_, Err(why)) => return Ok(refused(&why)),
    };
    let rows = visible(conn, criteria, asking, &changed, (limit, skip)).await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let resources = rows.iter().map(|r| resource(r, &offset)).collect();
    bundle(conn, site, "Encounter", resources).await
}

#[cfg(test)]
mod tests {
    use super::{Refused, resource, search};
    use openemr_db::encounters::Visit;
    use serde_json::json;

    fn pairs(query: &str) -> Vec<(String, String)> {
        form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect()
    }

    #[test]
    fn what_is_not_built_or_not_a_date_is_refused() {
        for query in [
            "_sort=date",
            "_lastUpdated=2025",
            "date=ap2025",
            "patient:x=1",
        ] {
            assert_eq!(search(&pairs(query)), Err(Refused::NotBuilt), "{query}");
        }
        assert_eq!(search(&pairs("date=abc")), Err(Refused::BadDate("date")));
        let unknown = search(&pairs("subject=x")).expect("search");
        assert_eq!(unknown.0, [Visit::Ids(Vec::new())]);
    }

    #[test]
    fn a_member_without_a_value_is_left_out() {
        let record = json!({"euuid": "e"});
        let out = resource(record.as_object().expect("object"), "+00:00");
        for member in ["subject", "participant", "period", "reasonCode", "location"] {
            assert!(out.get(member).is_none(), "{member}");
        }
        assert_eq!(out["class"]["coding"][0]["code"], "unknown");
    }
}
