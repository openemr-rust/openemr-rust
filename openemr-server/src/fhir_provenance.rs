//! The FHIR `Provenance` resource (`fhir:FH7.166`–`FH7.168`): who recorded
//! another resource, as OpenEMR's `FhirProvenanceService` derives it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::prescriptions::business_entity;
use openemr_db::records::{self, Table};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir::{Wanted, read_as_caller};
use crate::fhir_encounter::{Asking, coding};
use crate::fhir_search::bundle;
use crate::oauth::SITE;

/// The resources a provenance can be of, and where each names its author.
pub(crate) const TARGETS: [(&str, Option<&str>); 20] = [
    ("AllergyIntolerance", Some("/recorder")),
    ("Appointment", None),
    ("CarePlan", Some("/author")),
    ("CareTeam", None),
    ("Condition", None),
    ("Coverage", None),
    ("Device", None),
    ("DiagnosticReport", Some("/performer/0")),
    ("DocumentReference", Some("/author/0")),
    ("Encounter", Some("/participant/0/individual")),
    ("Goal", Some("/expressedBy")),
    ("Immunization", Some("/performer/0/actor")),
    ("MedicationDispense", None),
    ("MedicationRequest", Some("/requester")),
    ("Observation", Some("/performer/0")),
    ("Patient", None),
    ("Procedure", Some("/recorder")),
    ("ServiceRequest", Some("/requester")),
    ("Specimen", None),
    ("Task", Some("/requester")),
];

/// The resource and id a provenance id names.
fn parts(key: &str) -> Option<(&str, &str)> {
    let (kind, id) = key.split_once("-PSK-").or_else(|| key.split_once(':'))?;
    TARGETS
        .iter()
        .any(|(known, _)| *known == kind)
        .then_some((kind, id))
}

/// Who wrote the target, when it names someone by reference.
fn author(kind: &str, target: &Value) -> Option<Value> {
    // A laboratory report's performer is the laboratory, not its author.
    if kind == "DiagnosticReport" && target.pointer("/presentedForm").is_none() {
        return None;
    }
    let (_, pointer) = TARGETS.iter().find(|(known, _)| *known == kind)?;
    let named = target.pointer((*pointer)?)?;
    named.get("reference").map(|_| named.clone())
}

fn agent((system, code, display): (&str, &str, &str), who: &Value, entity: &Value) -> Value {
    json!({
        "type": { "coding": [coding(system, code, Some(display))] },
        "who": who,
        "onBehalfOf": entity,
    })
}

/// The provenance of `target` (`FH7.166`), asked for as `key`, on behalf of
/// the primary business entity.
pub(crate) fn resource(key: &str, kind: &str, target: &Value, entity: Uuid) -> Value {
    let entity = json!({
        "reference": format!("Organization/{entity}"),
        "type": "Organization",
    });
    let id = target["id"].as_str().unwrap_or_default();
    let who = author(kind, target).unwrap_or_else(|| entity.clone());
    let participant = "http://terminology.hl7.org/CodeSystem/provenance-participant-type";
    let core = "http://hl7.org/fhir/us/core/CodeSystem/us-core-provenance-participant-type";
    let mut out = json!({
        "resourceType": "Provenance",
        "id": key,
        "target": [{ "reference": format!("{kind}/{id}"), "type": kind }],
        "agent": [
            agent((participant, "author", "Author"), &who, &entity),
            agent((core, "transmitter", "Transmitter"), &entity, &entity),
        ],
    });
    match target.pointer("/meta/lastUpdated") {
        Some(recorded) => out["recorded"] = recorded.clone(),
        None => {
            out["_recorded"] = json!({ "extension": [{
                "valueCode": "unknown",
                "url": "http://hl7.org/fhir/StructureDefinition/data-absent-reason",
            }] });
        }
    }
    out
}

/// The provenance named `key`, when the caller may read what it is of and the
/// site has a primary business entity.
async fn one(
    conn: &mut PgConnection,
    wanted: Wanted<'_>,
    asking: Asking<'_>,
    key: &str,
) -> Result<Result<Option<Value>, Response>, openemr_db::Error> {
    let Some((kind, id)) = parts(key) else {
        let errors = json!({ "validationErrors": { "_id": "Provenance _id was invalid" } });
        return Ok(Err((StatusCode::BAD_REQUEST, Json(errors)).into_response()));
    };
    let target = match read_as_caller(conn, wanted, asking, (kind, id)).await {
        Ok(target) => target,
        Err(refused) => return Ok(Err(refused)),
    };
    records::fill_missing_uuids(conn, Table::Facility).await?;
    let entity = business_entity(conn).await?;
    Ok(Ok(target.zip(entity).map(|(target, entity)| {
        resource(key, kind, &target, entity)
    })))
}

/// `GET /fhir/Provenance/:uuid` and `GET /fhir/Provenance?_id=` (`FH7.166`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn answer(
    conn: &mut PgConnection,
    wanted: Wanted<'_>,
    asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    if let [key] = wanted.params {
        return Ok(match one(conn, wanted, asking, key).await? {
            Ok(Some(resource)) => Json(resource).into_response(),
            Ok(None) => (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
            Err(refused) => refused,
        });
    }
    let pairs: Vec<(String, String)> =
        form_urlencoded::parse(wanted.query.unwrap_or_default().as_bytes())
            .into_owned()
            .collect();
    // Only by id: a search of every record's provenance is not built.
    let [(name, value)] = pairs.as_slice() else {
        return Ok(not_a_search());
    };
    if name != "_id" {
        return Ok(not_a_search());
    }
    let mut resources = Vec::new();
    for key in value.split(',').filter(|k| !k.is_empty()) {
        match one(conn, wanted, asking, key).await? {
            Ok(found) => resources.extend(found),
            Err(refused) => return Ok(refused),
        }
    }
    bundle(conn, SITE, "Provenance", resources).await
}

fn not_a_search() -> Response {
    crate::api::failure(StatusCode::NOT_IMPLEMENTED, "Not implemented", 0)
}

#[cfg(test)]
mod tests {
    use super::{author, parts};
    use serde_json::json;

    #[test]
    fn only_a_reference_is_an_author() {
        assert_eq!(parts("Encounter-PSK-x"), Some(("Encounter", "x")));
        assert_eq!(parts("Patient:x"), Some(("Patient", "x")));
        assert!(parts("Practitioner-PSK-x").is_none());
        assert!(parts("nonsense").is_none());
        let unknown = json!({"performer": [{"extension": []}]});
        assert!(author("Observation", &unknown).is_none());
        let laboratory = json!({"performer": [{"reference": "Organization/x"}]});
        assert!(author("DiagnosticReport", &laboratory).is_none());
    }
}
