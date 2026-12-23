//! An observation form entry (`fhir:FH7.142`–`FH7.144`), as OpenEMR's
//! `FhirObservationObservationFormService` builds it.

use openemr_db::{codes, fhir_observation_forms};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use super::lab::{number, quantity};
use crate::fhir_allergy::{a_coding, parsed};
use crate::fhir_encounter::{coding, given, instant};

const PROFILE: &str = "http://hl7.org/fhir/us/core/StructureDefinition/us-core-simple-observation";
const ABSENT: &str = "http://terminology.hl7.org/CodeSystem/data-absent-reason";

/// The categories that are US Core's own, not HL7's.
const US_CORE: [&str; 7] = [
    "sdoh",
    "functional-status",
    "disability-status",
    "cognitive-status",
    "treatment-intervention-preference",
    "care-experience-preference",
    "observation-adi-documentation",
];

/// The category an entry is searched under; a survey when none is stored.
pub(super) fn category(record: &Map<String, Value>) -> &str {
    given(record, "ob_type").unwrap_or("survey")
}

fn concept(code: &str, title: Option<&str>) -> Value {
    let system = if US_CORE.contains(&code) {
        "http://hl7.org/fhir/us/core/CodeSystem/us-core-category"
    } else {
        "http://terminology.hl7.org/CodeSystem/observation-category"
    };
    json!({ "coding": [coding(system, code, title)] })
}

fn categories(record: &Map<String, Value>) -> Vec<Value> {
    let kind = category(record);
    let mut out = vec![concept(kind, given(record, "type_title"))];
    if kind == "survey"
        && let Some(screening) = given(record, "category").filter(|c| *c != kind)
    {
        out.push(concept(screening, given(record, "category_title")));
    }
    out
}

fn status(record: &Map<String, Value>) -> &str {
    let known = [
        "registered",
        "preliminary",
        "final",
        "amended",
        "corrected",
        "cancelled",
        "entered-in-error",
        "unknown",
    ];
    // None stored is preliminary, as OpenEMR; one not known is unknown.
    let stored = given(record, "ob_status").unwrap_or("preliminary");
    known
        .into_iter()
        .find(|k| *k == stored)
        .unwrap_or("unknown")
}

/// What was observed: LOINC when the code names no type.
async fn code(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
) -> Result<Value, openemr_db::Error> {
    let stored = given(record, "code").unwrap_or_default();
    let (system, value) = match parsed(stored).first() {
        Some((system, value, full)) if full.contains(':') => (*system, *value),
        _ => (Some("http://loinc.org"), stored),
    };
    let described = codes::lookup_description(conn, stored).await?;
    let display = Some(described.trim())
        .filter(|d| !d.is_empty())
        .or_else(|| given(record, "description"));
    Ok(json!({ "coding": [a_coding(system, value, display)] }))
}

/// The value: coded, a quantity, or words; absent when there is none and no
/// part says more.
fn value(record: &Map<String, Value>, has_parts: bool, out: &mut Value) {
    let Some(stored) = record.get("ob_value").and_then(Value::as_str) else {
        return absent(has_parts, out);
    };
    if stored.trim().is_empty() {
        return absent(has_parts, out);
    }
    let described = given(record, "ob_value_code_description");
    if let Some(described) = described
        && let Some((Some(system), value, full)) = parsed(stored).first().copied()
        && full.contains(':')
    {
        out["valueCodeableConcept"] =
            json!({ "coding": [a_coding(Some(system), value, Some(described))] });
    } else if let Some(number) = number(stored) {
        out["valueQuantity"] = quantity(&number, given(record, "ob_unit"));
    } else {
        out["valueString"] = json!(stored);
    }
}

fn absent(has_parts: bool, out: &mut Value) {
    if !has_parts {
        out["dataAbsentReason"] = json!({ "coding": [coding(ABSENT, "unknown", Some("Unknown"))] });
    }
}

/// Who observed: the user, the patient who answered, or data-absent.
fn performer(record: &Map<String, Value>) -> Value {
    let who = given(record, "user_uuid")
        .map(|id| ("Practitioner", id))
        .or_else(|| {
            given(record, "by_patient")
                .and(given(record, "puuid"))
                .map(|id| ("Patient", id))
        });
    match who {
        Some((kind, id)) => json!({ "reference": format!("{kind}/{id}"), "type": kind }),
        None => json!({ "extension": [{
            "valueCode": "unknown",
            "url": "http://hl7.org/fhir/StructureDefinition/data-absent-reason",
        }] }),
    }
}

/// When it held, and when it was written.
fn times(record: &Map<String, Value>, offset: &str, out: &mut Value) {
    let Some(date) = given(record, "date").map(|d| instant(d, offset)) else {
        return;
    };
    out["meta"]["lastUpdated"] = json!(date);
    out["issued"] = json!(date);
    match given(record, "date_end") {
        Some(end) => {
            out["effectivePeriod"] = json!({ "start": date, "end": instant(end, offset) });
        }
        None => out["effectiveDateTime"] = json!(date),
    }
}

/// The resource of an entry (`FH7.143`).
pub(super) async fn resource(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
    offset: &str,
) -> Result<Value, openemr_db::Error> {
    let number = given(record, "id").unwrap_or_default();
    let members: Vec<Value> = fhir_observation_forms::parts(conn, number)
        .await?
        .iter()
        .filter_map(|part| given(part, "uuid"))
        .map(|id| json!({ "reference": format!("Observation/{id}") }))
        .collect();
    let profiles = ["", "|7.0.0", "|8.0.0"].map(|v| format!("{PROFILE}{v}"));
    let mut out = json!({
        "resourceType": "Observation",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1", "profile": profiles },
        "status": status(record),
        "category": categories(record),
        "code": code(conn, record).await?,
        "performer": [performer(record)],
    });
    times(record, offset, &mut out);
    if let Some(patient) = given(record, "puuid") {
        out["subject"] = json!({ "reference": format!("Patient/{patient}") });
    }
    if let Some(encounter) = given(record, "euuid") {
        out["encounter"] = json!({ "reference": format!("Encounter/{encounter}") });
    }
    value(record, !members.is_empty(), &mut out);
    if !members.is_empty() {
        out["hasMember"] = Value::Array(members);
    }
    let from: Vec<Value> = [
        ("response_uuid", "QuestionnaireResponse"),
        ("parent_uuid", "Observation"),
    ]
    .into_iter()
    .filter_map(|(key, kind)| {
        given(record, key).map(|id| json!({ "reference": format!("{kind}/{id}") }))
    })
    .collect();
    if !from.is_empty() {
        out["derivedFrom"] = Value::Array(from);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{categories, status, value};
    use serde_json::json;

    #[test]
    fn a_zero_is_a_value_and_us_core_categories_are_named_so() {
        let of = |record: serde_json::Value| record.as_object().expect("object").clone();
        let mut out = json!({});
        value(
            &of(json!({"ob_value": "0", "ob_unit": "mm"})),
            false,
            &mut out,
        );
        assert_eq!(out["valueQuantity"]["value"], 0);
        let sdoh = categories(&of(json!({"ob_type": "sdoh"})));
        assert!(
            sdoh[0]["coding"][0]["system"]
                .as_str()
                .expect("system")
                .contains("us-core")
        );
        assert_eq!(status(&of(json!({}))), "preliminary");
        assert_eq!(status(&of(json!({"ob_status": "perhaps"}))), "unknown");
    }
}
