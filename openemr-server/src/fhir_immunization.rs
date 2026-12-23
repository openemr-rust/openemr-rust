//! The FHIR `Immunization` resource (`fhir:FH7.50`–`FH7.54`), as OpenEMR's
//! `FhirImmunizationService` builds it from the immunization the standard
//! API also answers (`AP6.77`).

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::immunizations;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::{Asking, coding, given};
use crate::fhir_search::{ByPatient, bundle, by_patient_changed, full_uuid, not_a_uuid, refused};

/// A stored date or time of the record, its offset the database session's.
fn at(record: &Map<String, Value>, key: &str, offset: &str) -> Option<String> {
    let stored = given(record, key)?;
    let local = stored.get(..19)?.replacen(' ', "T", 1);
    Some(format!("{local}{offset}"))
}

/// The completion status of a dose given only in part (`FH7.53`).
const PARTLY: &str = "Partially_Administered";

/// The status, and why nothing was given when a refusal is recorded
/// (`FH7.51`, `FH7.52`).
fn status(record: &Map<String, Value>) -> (&'static str, Option<Value>) {
    let erroneous = record.get("added_erroneously").and_then(Value::as_i64);
    if erroneous.is_some_and(|n| n != 0) {
        return ("entered-in-error", None);
    }
    let completion = given(record, "completion_status");
    if matches!(completion, Some("Completed" | PARTLY)) {
        return ("completed", None);
    }
    if completion != Some("Refused") && given(record, "refusal_reason").is_none() {
        return ("not-done", None);
    }
    let religious = record
        .get("refusal_reason_cdc_nip_code")
        .and_then(Value::as_str)
        == Some("01");
    let (code, display) = if religious {
        ("RELIG", "religious objection")
    } else {
        ("PATOBJ", "patient objection")
    };
    let system = "http://terminology.hl7.org/CodeSystem/v3-ActReason";
    let reason = json!({ "coding": [coding(system, code, Some(display))] });
    ("not-done", Some(reason))
}

fn site(record: &Map<String, Value>) -> Option<Value> {
    let stored = given(record, "administration_site")?;
    let system = "http://terminology.hl7.org/CodeSystem/v3-ActSite";
    Some(match given(record, "site_code") {
        Some(code) => json!({ "coding": [coding(system, code, given(record, "site_display"))] }),
        None => json!({ "text": given(record, "site_display").unwrap_or(stored) }),
    })
}

/// The UCUM code of one of the list's units, for those that are units.
pub(crate) fn ucum(unit: &str) -> Option<&'static str> {
    match unit {
        "mg" => Some("mg"),
        "mL" => Some("mL"),
        "mcg" => Some("ug"),
        "grams" => Some("g"),
        _ => None,
    }
}

/// The dose, with its unit's name and, where it is one, UCUM code.
fn dose(record: &Map<String, Value>) -> Option<Value> {
    let amount = record.get("amount_administered")?;
    if !amount.as_f64().is_some_and(|n| n > 0.0) {
        return None;
    }
    let mut out = json!({ "value": amount });
    let stored = given(record, "amount_administered_unit")
        .filter(|u| !u.trim().chars().all(|c| c.is_ascii_digit()));
    let unit = given(record, "amount_administered_unit_title")
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .or_else(|| stored.map(str::trim));
    if let Some(unit) = unit {
        out["unit"] = json!(unit);
        let code = ucum(unit);
        if let Some(code) = code {
            out["system"] = json!("http://unitsofmeasure.org");
            out["code"] = json!(code);
        }
    }
    Some(out)
}

/// Where and by whom.
fn references(out: &mut Value, record: &Map<String, Value>) {
    for (key, member, to) in [
        ("puuid", "patient", "Patient"),
        ("euuid", "encounter", "Encounter"),
        ("facility_location_uuid", "location", "Location"),
    ] {
        if let Some(id) = given(record, key) {
            out[member] = json!({ "reference": format!("{to}/{id}") });
        }
    }
    if let (Some(id), Some(_)) = (
        given(record, "provider_uuid"),
        given(record, "provider_npi"),
    ) {
        out["performer"] = json!([{ "actor": {
            "reference": format!("Practitioner/{id}"),
            "type": "Practitioner",
        } }]);
    }
}

/// The resource of an immunization (`FH7.51`).
fn resource(record: &Map<String, Value>, offset: &str) -> Value {
    let (status, reason) = status(record);
    let primary = record.get("primarySource").and_then(Value::as_bool);
    let mut out = json!({
        "resourceType": "Immunization",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1" },
        "status": status,
        "primarySource": primary.unwrap_or(false),
    });
    if let Some(reason) = reason {
        out["statusReason"] = reason;
    }
    if status == "completed" && given(record, "completion_status") == Some(PARTLY) {
        out["isSubpotent"] = json!(true);
    }
    if let Some(updated) = at(record, "update_date", offset) {
        out["meta"]["lastUpdated"] = json!(updated);
    }
    if let Some(code) = given(record, "cvx_code") {
        let cvx = "http://hl7.org/fhir/sid/cvx";
        let display = given(record, "cvx_code_text");
        out["vaccineCode"] = json!({ "coding": [coding(cvx, code, display)] });
    }
    references(&mut out, record);
    for (key, member) in [
        ("administered_date", "occurrenceDateTime"),
        ("create_date", "recorded"),
    ] {
        if let Some(time) = at(record, key, offset) {
            out[member] = json!(time);
        }
    }
    if let Some(expires) = given(record, "expiration_date").and_then(|d| d.get(..10)) {
        out["expirationDate"] = json!(expires);
    }
    if let Some(note) = given(record, "note") {
        out["note"] = json!([{ "text": note }]);
    }
    if let Some(site) = site(record) {
        out["site"] = site;
    }
    if let Some(lot) = given(record, "lot_number") {
        out["lotNumber"] = json!(lot);
    }
    if let Some(dose) = dose(record) {
        out["doseQuantity"] = dose;
    }
    out
}

/// The resources of `search` that `asking` may see, one page of them.
async fn found(
    conn: &mut PgConnection,
    mut search: ByPatient,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [
        Table::Immunizations,
        Table::PatientData,
        Table::Users,
        Table::FormEncounter,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.patients.push(vec![patient]);
    }
    let rows = immunizations::search(conn, &search.ids, &search.patients).await?;
    let rows = search.changed(conn, rows, "update_date").await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(search
        .page(rows)
        .iter()
        .map(|row| resource(row, &offset))
        .collect())
}

/// `GET /fhir/Immunization/:uuid` (`FH7.50`).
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

/// `GET /fhir/Immunization` (`FH7.50`).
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
    bundle(conn, site, "Immunization", resources).await
}

#[cfg(test)]
mod tests {
    use super::{dose, resource, status};
    use serde_json::json;

    #[test]
    fn an_objection_is_reported_only_when_one_is_recorded() {
        let of = |record: serde_json::Value| status(record.as_object().expect("object"));
        assert_eq!(of(json!({"completion_status": ""})), ("not-done", None));
        let (code, reason) = of(json!({"completion_status": "Refused"}));
        assert_eq!(code, "not-done");
        assert_eq!(reason.expect("reason")["coding"][0]["code"], "PATOBJ");
        let (_, reason) = of(json!({
            "refusal_reason": "religious_exemption",
            "refusal_reason_cdc_nip_code": "01",
        }));
        assert_eq!(reason.expect("reason")["coding"][0]["code"], "RELIG");
        assert_eq!(of(json!({"added_erroneously": 1})).0, "entered-in-error");
    }

    #[test]
    fn a_partly_given_dose_is_given_and_marked_so() {
        let out =
            |record: serde_json::Value| resource(record.as_object().expect("object"), "+00:00");
        let partly = out(json!({"completion_status": "Partially_Administered"}));
        assert_eq!(partly["status"], "completed");
        assert_eq!(partly["isSubpotent"], true);
        let full = out(json!({"completion_status": "Completed"}));
        assert!(full.get("isSubpotent").is_none());
        let wrong = out(json!({
            "completion_status": "Partially_Administered", "added_erroneously": 1,
        }));
        assert_eq!(wrong["status"], "entered-in-error");
        assert!(wrong.get("isSubpotent").is_none());
        assert_eq!(out(json!({}))["status"], "not-done");
    }

    #[test]
    fn a_dose_names_its_unit_and_an_expiry_is_a_date() {
        let record = json!({
            "amount_administered": 2,
            "amount_administered_unit_title": "mcg",
            "expiration_date": "2027-01-31T00:00:00+00:00",
        });
        let record = record.as_object().expect("object");
        assert_eq!(dose(record).expect("dose")["code"], "ug");
        assert_eq!(resource(record, "+00:00")["expirationDate"], "2027-01-31");
        let numbered = json!({"amount_administered": 1, "amount_administered_unit": "9"});
        let out = dose(numbered.as_object().expect("object")).expect("dose");
        assert!(out.get("unit").is_none(), "{out}");
    }
}
