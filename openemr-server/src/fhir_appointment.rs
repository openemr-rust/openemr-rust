//! The FHIR `Appointment` resource (`fhir:FH7.162`–`FH7.165`), as OpenEMR's
//! `FhirAppointmentService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::records::{self, Table};
use openemr_db::{fhir_appointments, fhir_locations};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::{Asking, coding, given, instant};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, dates, full_uuid, not_a_uuid, on, refused,
};
use crate::oauth::{SITE, Settings};

const PARTICIPATION: &str = "http://terminology.hl7.org/CodeSystem/v3-ParticipationType";

/// OpenEMR's appointment status codes as FHIR's.
fn status(stored: Option<&str>) -> &'static str {
    match stored.unwrap_or_default() {
        "-" => "proposed",
        ">" | "$" => "fulfilled",
        "AVM" | "SMS" | "EMAIL" | "*" => "booked",
        "%" | "!" | "x" => "cancelled",
        "?" => "noshow",
        "~" | "@" => "arrived",
        "<" | "+" => "checked-in",
        "CALL" => "waitlist",
        _ => "pending",
    }
}

fn participant((code, display): (&str, &str), kind: &str, id: &str) -> Value {
    json!({
        "type": [{ "coding": [coding(PARTICIPATION, code, Some(display))] }],
        "actor": { "reference": format!("{kind}/{id}"), "type": kind },
        "status": "accepted",
    })
}

/// The patient, the provider and the place.
fn participants(record: &Map<String, Value>) -> Vec<Value> {
    let patient =
        given(record, "puuid").map(|id| participant(("PART", "Participant"), "Patient", id));
    let provider = given(record, "provider_uuid").map(|id| {
        // A provider without an NPI is a person, not a practitioner.
        let kind = if given(record, "has_npi").is_some() {
            "Practitioner"
        } else {
            "Person"
        };
        participant(("PPRF", "Primary Performer"), kind, id)
    });
    let place =
        given(record, "location_uuid").map(|id| participant(("LOC", "Location"), "Location", id));
    [patient, provider, place].into_iter().flatten().collect()
}

/// The resource of an appointment (`FH7.163`), its kinds named under
/// `kinds`.
fn resource(record: &Map<String, Value>, kinds: &str, offset: &str) -> Value {
    let mut out = json!({
        "resourceType": "Appointment",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1" },
        "status": status(given(record, "status")),
        "participant": participants(record),
    });
    if let Some(changed) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    if let Some(category) = given(record, "category") {
        let name = given(record, "category_name");
        out["appointmentType"] = json!({ "coding": [coding(kinds, category, name)] });
    }
    if let Some(day) = given(record, "day") {
        // No start time is the start of the day.
        let start = given(record, "starts").unwrap_or("00:00:00");
        out["start"] = json!(instant(&format!("{day} {start}"), offset));
        if let Some(end) = given(record, "ends") {
            out["end"] = json!(instant(&format!("{day} {end}"), offset));
        }
    }
    out
}

/// A search: by id and patient, and the days.
#[derive(Debug, Default)]
struct Search {
    by: ByPatient,
    days: Vec<Vec<(openemr_db::patients::Born, String, String)>>,
}

/// The search of the parameters `pairs` (`FH7.162`, `FH7.165`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let (mut days, mut rest) = (Vec::new(), Vec::new());
    for (key, value) in pairs {
        if key == "date" {
            let values: Vec<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
            if !values.is_empty() {
                days.push(dates("date", &values)?);
            }
        } else if key.contains(':') {
            return Err(Refused::NotBuilt);
        } else {
            rest.push((key.clone(), value.clone()));
        }
    }
    Ok(Search {
        by: by_patient_changed(&rest)?,
        days,
    })
}

/// The resources of `search` that `asking` may see, one page of them.
async fn found(
    conn: &mut PgConnection,
    mut search: Search,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [
        Table::Events,
        Table::PatientData,
        Table::Users,
        Table::Facility,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    fhir_locations::map_all(conn).await?;
    if let Asking::Patient(patient) = asking {
        search.by.patients.push(vec![patient]);
    }
    let rows = fhir_appointments::search(conn, &search.by.ids, &search.by.patients).await?;
    let mut rows = search.by.changed(conn, rows, "last_update").await?;
    rows.retain(|record| {
        let day = given(record, "day");
        search
            .days
            .iter()
            .all(|periods| day.is_some_and(|day| on(day, periods)))
    });
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let base = Settings::read(conn).await?.site_address;
    let kinds = format!("{base}/apis/{SITE}/fhir/ValueSet/appointment-type");
    Ok(search
        .by
        .page(rows)
        .iter()
        .map(|row| resource(row, &kinds, &offset))
        .collect())
}

/// `GET /fhir/Appointment/:uuid` (`FH7.162`).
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
    let by_id = Search {
        by: ByPatient::one(uuid),
        days: Vec::new(),
    };
    let mut resources = found(conn, by_id, asking).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/Appointment` (`FH7.162`).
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
    let search = match search(&pairs) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, search, asking).await?;
    bundle(conn, site, "Appointment", resources).await
}

#[cfg(test)]
mod tests {
    use super::status;

    #[test]
    fn a_cancelled_or_missed_appointment_is_not_booked() {
        for cancelled in ["%", "!", "x"] {
            assert_eq!(status(Some(cancelled)), "cancelled");
        }
        assert_eq!(status(Some("?")), "noshow");
        assert_eq!(status(Some("*")), "booked");
        assert_eq!(status(Some("unheard of")), "pending");
        assert_eq!(status(None), "pending");
    }
}
