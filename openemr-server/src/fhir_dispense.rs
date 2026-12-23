//! The FHIR `MedicationDispense` resource (`fhir:FH7.172`–`FH7.174`), a drug
//! handed to a patient, as OpenEMR's
//! `FhirMedicationDispenseLocalDispensaryService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_dispenses;
use openemr_db::prescriptions::business_entity;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_allergy::a_coding;
use crate::fhir_encounter::{Asking, coding, given, instant};
use crate::fhir_search::{ByPatient, bundle, by_patient_changed, full_uuid, not_a_uuid, refused};

const NDC: &str = "http://hl7.org/fhir/sid/ndc";

fn reference(kind: &str, id: &str) -> Value {
    json!({ "reference": format!("{kind}/{id}"), "type": kind })
}

/// What was handed over: the drug's codes and name, or data-absent.
fn medication(record: &Map<String, Value>) -> Value {
    let name = given(record, "name");
    let mut concept = crate::fhir_medication::code(record).unwrap_or_else(|| json!({}));
    if let Some(ndc) = given(record, "ndc_number") {
        let added = a_coding(Some(NDC), ndc, name);
        match concept["coding"].as_array_mut() {
            Some(codings) => codings.push(added),
            None => concept["coding"] = json!([added]),
        }
    }
    if concept.as_object().is_some_and(Map::is_empty) {
        let absent = "http://terminology.hl7.org/CodeSystem/data-absent-reason";
        concept = json!({ "coding": [coding(absent, "unknown", Some("Unknown"))] });
    }
    concept
}

/// Who handed it over: the user, when a practitioner, and the business.
fn performers(record: &Map<String, Value>, entity: Option<Uuid>) -> Vec<Value> {
    let user = given(record, "uuuid").map(|id| reference("Practitioner", id));
    let entity = entity.map(|id| reference("Organization", &id.to_string()));
    user.into_iter()
        .chain(entity)
        .map(|actor| json!({ "actor": actor }))
        .collect()
}

/// The parts read from the sale alone (`FH7.173`).
fn resource(record: &Map<String, Value>, entity: Option<Uuid>, offset: &str) -> Value {
    let mut out = json!({
        "resourceType": "MedicationDispense",
        "id": given(record, "uuid"),
        "meta": {
            "versionId": "1",
            "profile": ["http://hl7.org/fhir/us/core/StructureDefinition/us-core-medicationdispense"],
        },
        "status": "completed",
        "medicationCodeableConcept": medication(record),
    });
    if let Some(updated) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(updated, offset));
    }
    if let Some(patient) = given(record, "puuid") {
        out["subject"] = reference("Patient", patient);
    }
    if let Some(visit) = given(record, "euuid") {
        out["context"] = reference("Encounter", visit);
    }
    let performers = performers(record, entity);
    if !performers.is_empty() {
        out["performer"] = Value::Array(performers);
    }
    if let Some(prescription) = given(record, "ruuid") {
        out["authorizingPrescription"] = json!([reference("MedicationRequest", prescription)]);
    }
    // The kind of fill only when it was recorded.
    if let Some(code) = given(record, "supply_code") {
        let system = "http://terminology.hl7.org/CodeSystem/v3-ActCode";
        let concept = coding(system, code, given(record, "supply_title"));
        out["type"] = json!({ "coding": [concept] });
    }
    if let Some(count) = given(record, "quantity")
        .and_then(|q| q.parse::<i64>().ok())
        .filter(|q| *q != 0)
    {
        out["quantity"] = json!({ "value": count });
        if let Some(form) = given(record, "form") {
            out["quantity"]["unit"] = json!(form);
        }
    }
    // The day only: no time of day is recorded.
    if let Some(day) = given(record, "sale_date") {
        out["whenHandedOver"] = json!(day);
    }
    if let Some(note) = given(record, "notes") {
        out["note"] = json!([{ "text": note }]);
    }
    out
}

async fn found(
    conn: &mut PgConnection,
    mut search: ByPatient,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [
        Table::DrugSales,
        Table::PatientData,
        Table::FormEncounter,
        Table::Prescriptions,
        Table::Users,
        Table::Facility,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.patients.push(vec![patient]);
    }
    let rows = fhir_dispenses::search(conn, &search.ids, &search.patients).await?;
    let rows = search.changed(conn, rows, "sale_date").await?;
    let entity = business_entity(conn).await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let mut resources = Vec::new();
    for row in search.page(rows) {
        let mut out = resource(&row, entity, &offset);
        // How to take it, as the prescription says (`FH7.56`).
        if given(&row, "ruuid").is_some()
            && let Some(dosage) = crate::fhir_medication_request::dosage(conn, &row).await?
        {
            out["dosageInstruction"] = dosage;
        }
        resources.push(out);
    }
    Ok(resources)
}

/// `GET /fhir/MedicationDispense/:uuid` (`FH7.172`).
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

/// `GET /fhir/MedicationDispense` (`FH7.172`).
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
    bundle(conn, site, "MedicationDispense", resources).await
}

#[cfg(test)]
mod tests {
    use super::resource;
    use serde_json::json;

    #[test]
    fn nothing_is_said_that_was_not_recorded() {
        let record = json!({ "uuid": "x", "quantity": "0", "sale_date": "2025-07-03" });
        let out = resource(record.as_object().expect("object"), None, "+00:00");
        assert!(out.get("type").is_none(), "no assumed first fill");
        assert!(out.get("quantity").is_none());
        assert_eq!(out["whenHandedOver"], "2025-07-03");
        assert_eq!(
            out["medicationCodeableConcept"]["coding"][0]["code"],
            "unknown"
        );
    }
}
