//! That an advance directive is on file (`fhir:FH7.153`, `FH7.154`), as
//! OpenEMR's `FhirObservationAdvanceDirectiveService` builds it.

use serde_json::{Map, Value, json};

use crate::fhir_encounter::{coding, given, instant};

pub(super) const CATEGORY: &str = "observation-adi-documentation";

const LOINC: &str = "http://loinc.org";
const PROFILE: &str =
    "http://hl7.org/fhir/us/core/StructureDefinition/us-core-observation-adi-documentation|8.0.0";

/// The observation for a document filed in the directive category `filed`:
/// its code and name. The category decides, never the file's name (`FH7.154`).
fn meaning(filed: &str) -> (&'static str, &'static str) {
    match filed {
        "84095-9" => ("78823-2", "Do not resuscitate order"),
        "86533-7" => ("75320-2", "Advance directive - living will"),
        "64298-3" => ("75787-2", "Advance directive - medical power of attorney"),
        _ => ("42348-3", "Advance directive"),
    }
}

/// Whether `code` is one of these observations'.
pub(super) fn known(code: &str) -> bool {
    ["78823-2", "75320-2", "75787-2", "42348-3"].contains(&code)
}

/// The code of the observation of a filed document, when it is a directive.
pub(super) fn code(record: &Map<String, Value>) -> Option<&'static str> {
    given(record, "directive").map(|filed| meaning(filed).0)
}

/// The resource of a directive's document (`FH7.153`).
pub(super) fn resource(record: &Map<String, Value>, offset: &str) -> Option<Value> {
    let (code, name) = meaning(given(record, "directive")?);
    let id = given(record, "uuid")?;
    let mut document = json!({
        "reference": format!("DocumentReference/{id}"),
        "type": "DocumentReference",
    });
    if let Some(title) = given(record, "name") {
        document["display"] = json!(title);
    }
    let categories = "http://hl7.org/fhir/us/core/CodeSystem/us-core-category";
    let named = Some("Observation ADI Documentation");
    let mut out = json!({
        "resourceType": "Observation",
        "id": id,
        "meta": { "versionId": "1", "profile": [PROFILE] },
        "extension": [{
            "url": "http://hl7.org/fhir/StructureDefinition/workflow-supportingInfo",
            "valueReference": document,
        }],
        "status": "final",
        "category": [{ "coding": [coding(categories, CATEGORY, named)] }],
        "code": { "coding": [coding(LOINC, code, Some(name))] },
        "valueCodeableConcept": {
            "coding": [coding("http://snomed.info/sct", "373066001", Some("Yes"))],
        },
    });
    if let Some(patient) = given(record, "puuid") {
        out["subject"] = json!({ "reference": format!("Patient/{patient}") });
    }
    if let Some(effective) = given(record, "effective") {
        out["effectiveDateTime"] = json!(instant(effective, offset));
    }
    if let Some(changed) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
        out["issued"] = json!(instant(changed, offset));
    }
    out["performer"] = json!([match given(record, "author_uuid") {
        Some(user) =>
            json!({ "reference": format!("Practitioner/{user}"), "type": "Practitioner" }),
        None => json!({ "extension": [{
            "valueCode": "unknown",
            "url": "http://hl7.org/fhir/StructureDefinition/data-absent-reason",
        }] }),
    }]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::resource;
    use serde_json::json;

    #[test]
    fn the_category_says_what_it_is_not_the_name() {
        let record = json!({"uuid": "x", "directive": "84095-9", "name": "living will.pdf"});
        let out = resource(record.as_object().expect("object"), "+00:00").expect("directive");
        assert_eq!(out["code"]["coding"][0]["code"], "78823-2");
        let filed = json!({"uuid": "x", "directive": "42348-3", "name": "no dnr.pdf"});
        let out = resource(filed.as_object().expect("object"), "+00:00").expect("directive");
        assert_eq!(out["code"]["coding"][0]["code"], "42348-3");
        let plain = json!({"uuid": "x", "name": "dnr.pdf"});
        assert!(resource(plain.as_object().expect("object"), "+00:00").is_none());
    }
}
