//! The FHIR `Device` resource (`fhir:FH7.114`–`FH7.117`), as OpenEMR's
//! `FhirDeviceService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::records::{self, Table};
use openemr_db::{codes, fhir_devices};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_allergy::{a_coding, parsed};
use crate::fhir_encounter::{Asking, given, instant};
use crate::fhir_search::{ByPatient, bundle, by_patient_changed, full_uuid, not_a_uuid, refused};

/// The stored UDI elements (`udi_data.standard_elements`), if any can be read.
fn elements(record: &Map<String, Value>) -> Map<String, Value> {
    given(record, "udi_data")
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|data| data.get("standard_elements")?.as_object().cloned())
        .unwrap_or_default()
}

/// A stored date as a FHIR `dateTime`: whole when it is a date or has a zone,
/// else its date; nothing when it is neither (`FH7.116`).
fn date(stored: &str) -> Option<&str> {
    // A year, or a year and month, is a FHIR date as it is.
    let partial = stored.bytes().enumerate().all(|(at, byte)| match at {
        4 => byte == b'-',
        _ => byte.is_ascii_digit(),
    });
    if partial && (stored.len() == 4 || stored.len() == 7) {
        return Some(stored);
    }
    let day = stored.get(..10)?;
    let shaped = day.bytes().enumerate().all(|(at, byte)| match at {
        4 | 7 => byte == b'-',
        _ => byte.is_ascii_digit(),
    });
    if !shaped {
        return None;
    }
    let rest = &stored[10..];
    let zoned = rest.starts_with('T') && (rest.ends_with('Z') || rest[1..].contains(['+', '-']));
    Some(if zoned { stored } else { day })
}

/// What kind of device, from the diagnosis codes, else marked absent.
async fn kind(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
) -> Result<Value, openemr_db::Error> {
    let mut codings = Vec::new();
    for (system, code, text) in parsed(given(record, "diagnosis").unwrap_or_default()) {
        let described = codes::lookup_description(conn, text).await?;
        let display = Some(described.as_str()).filter(|d| !d.is_empty());
        codings.push(a_coding(system, code, display));
    }
    Ok(if codings.is_empty() {
        json!({ "extension": [{
            "url": "http://hl7.org/fhir/StructureDefinition/data-absent-reason",
            "valueCode": "unknown",
        }] })
    } else {
        json!({ "coding": codings })
    })
}

/// Whether the device is still there (`FH7.116`).
fn status(record: &Map<String, Value>) -> &'static str {
    if given(record, "verification") == Some("entered-in-error") {
        "entered-in-error"
    } else if given(record, "gone").is_some() {
        "inactive"
    } else {
        "active"
    }
}

/// The members the UDI and its stored elements give.
fn identity(record: &Map<String, Value>, out: &mut Value) {
    let elements = elements(record);
    let mut carrier = json!({});
    if let Some(identifier) = given(&elements, "di") {
        carrier["deviceIdentifier"] = json!(identifier);
    }
    if let Some(udi) = given(record, "udi") {
        carrier["carrierHRF"] = json!(udi);
    }
    if carrier.as_object().is_some_and(|c| !c.is_empty()) {
        out["udiCarrier"] = json!([carrier]);
    }
    for (stored, member) in [
        ("companyName", "manufacturer"),
        ("lotNumber", "lotNumber"),
        ("serialNumber", "serialNumber"),
        ("donationId", "distinctIdentifier"),
    ] {
        if let Some(value) = given(&elements, stored) {
            out[member] = json!(value);
        }
    }
    for (stored, member) in [
        ("manufacturingDate", "manufactureDate"),
        ("expirationDate", "expirationDate"),
    ] {
        if let Some(value) = given(&elements, stored).and_then(date) {
            out[member] = json!(value);
        }
    }
}

/// The resource of a device (`FH7.115`), of the type `kind`.
fn resource(record: &Map<String, Value>, kind: &Value, offset: &str) -> Value {
    let mut out = json!({
        "resourceType": "Device",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1" },
        "status": status(record),
        "type": kind,
    });
    if let Some(changed) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    if let Some(patient) = given(record, "puuid") {
        out["patient"] = json!({ "reference": format!("Patient/{patient}"), "type": "Patient" });
    }
    if let Some(title) = given(record, "title") {
        out["deviceName"] = json!([{ "name": title, "type": "user-friendly-name" }]);
    }
    identity(record, &mut out);
    out
}

/// The resources of `search` that `asking` may see, one page of them.
async fn found(
    conn: &mut PgConnection,
    mut search: ByPatient,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [Table::Lists, Table::PatientData] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.patients.push(vec![patient]);
    }
    let rows = fhir_devices::search(conn, &search.ids, &search.patients).await?;
    let rows = search.changed(conn, rows, "last_update").await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let mut resources = Vec::new();
    for row in search.page(rows) {
        let kind = kind(conn, &row).await?;
        resources.push(resource(&row, &kind, &offset));
    }
    Ok(resources)
}

/// `GET /fhir/Device/:uuid` (`FH7.114`).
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
    let mut resources = found(conn, ByPatient::one(uuid), asking).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/Device` (`FH7.114`).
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
    let search = match by_patient_changed(&pairs) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, search, asking).await?;
    bundle(conn, site, "Device", resources).await
}

#[cfg(test)]
mod tests {
    use super::{date, elements};

    #[test]
    fn a_year_or_month_is_a_date_as_it_is() {
        assert_eq!(date("2020"), Some("2020"));
        assert_eq!(date("2020-01"), Some("2020-01"));
        assert_eq!(date("2020-1"), None);
        assert_eq!(date("20201"), None);
    }
    use serde_json::json;

    #[test]
    fn only_a_date_is_sent_as_one() {
        assert_eq!(date("2030-01-01"), Some("2030-01-01"));
        assert_eq!(date("2030-01-01 10:00:00"), Some("2030-01-01"));
        assert_eq!(date("2030-01-01T10:00:00"), Some("2030-01-01"));
        assert_eq!(date("2030-01-01T10:00:00Z"), Some("2030-01-01T10:00:00Z"));
        assert_eq!(date("next spring"), None);
        assert_eq!(date("01/01/2030"), None);
        assert_eq!(date("ééééééé"), None);
    }

    #[test]
    fn unreadable_stored_elements_are_none() {
        for stored in ["not json", "[]", "{\"standard_elements\": 3}"] {
            let record = json!({ "udi_data": stored });
            assert!(elements(record.as_object().expect("object")).is_empty());
        }
    }
}
