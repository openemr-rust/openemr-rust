//! A patient's stated preference as an observation (`fhir:FH7.145`–`FH7.147`),
//! as OpenEMR's two preference observation services build it.

use openemr_db::fhir_preferences::Kind;
use serde_json::{Map, Value, json};

use crate::fhir_allergy::a_coding;
use crate::fhir_encounter::{coding, given, instant};

const LOINC: &str = "http://loinc.org";
const CATEGORIES: &str = "http://hl7.org/fhir/us/core/CodeSystem/us-core-category";

/// The LOINC codes of each kind, with OpenEMR's names for them.
const TREATMENT: [(&str, &str); 10] = [
    (
        "75773-2",
        "Goals, preferences, and priorities for medical treatment [Reported]",
    ),
    ("81329-5", "Thoughts on resuscitation (CPR)"),
    ("81330-3", "Thoughts on intubation"),
    ("81331-1", "Thoughts on tube feeding"),
    ("81332-9", "Thoughts on IV fluid and support"),
    ("81333-7", "Thoughts on antibiotics"),
    ("81336-0", "Patient's thoughts on cardiopulmonary bypass"),
    ("81337-8", "Patient's thoughts on mechanical ventilation"),
    ("81376-6", "Upon death organ donation consent"),
    ("81378-2", "Patient Healthcare goals"),
];
const CARE: [(&str, &str); 9] = [
    ("95541-9", "Care experience preference"),
    ("81364-2", "Religious or cultural beliefs [Reported]"),
    (
        "81365-9",
        "Religious/cultural affiliation contact to notify [Reported]",
    ),
    ("103980-9", "Preferred pharmacy"),
    (
        "81338-6",
        "Patient goals, preferences & priorities for care experience",
    ),
    (
        "81342-8",
        "Care experience preference under certain health conditions",
    ),
    ("81343-6", "Care experience preference at end of life"),
    ("81362-6", "Preferred location for healthcare"),
    ("81363-4", "Preferred healthcare professional"),
];

/// The category code of a kind.
pub(super) const fn category(kind: Kind) -> &'static str {
    match kind {
        Kind::Treatment => "treatment-intervention-preference",
        Kind::CareExperience => "care-experience-preference",
    }
}

const fn listed(kind: Kind) -> &'static [(&'static str, &'static str)] {
    match kind {
        Kind::Treatment => &TREATMENT,
        Kind::CareExperience => &CARE,
    }
}

/// Whether `code` is one a preference is recorded under.
pub(super) fn known(code: &str) -> bool {
    TREATMENT.iter().chain(&CARE).any(|(c, _)| *c == code)
}

/// What was wanted: yes or no, words, or a coded answer; absent when nothing
/// was written (`FH7.147`).
fn value(record: &Map<String, Value>, out: &mut Value) {
    match given(record, "value_type") {
        Some("boolean") => {
            if let Some(stored) = record.get("value_boolean").and_then(Value::as_str) {
                out["valueBoolean"] = json!(stored != "0");
            }
        }
        Some("text") => {
            if let Some(text) = given(record, "value_text") {
                out["valueString"] = json!(text);
            }
        }
        _ => {
            let display = given(record, "value_display");
            if let Some(code) = record.get("value_code").and_then(Value::as_str)
                && !code.is_empty()
            {
                let system = given(record, "value_code_system").or(Some(LOINC));
                out["valueCodeableConcept"] =
                    json!({ "coding": [a_coding(system, code, display)] });
            } else if let Some(text) = display {
                out["valueCodeableConcept"] = json!({ "text": text });
            }
        }
    }
    let said = ["valueBoolean", "valueString", "valueCodeableConcept"];
    if said.iter().all(|member| out.get(member).is_none()) {
        let absent = "http://terminology.hl7.org/CodeSystem/data-absent-reason";
        out["dataAbsentReason"] = json!({ "coding": [coding(absent, "unknown", Some("Unknown"))] });
    }
}

fn status(record: &Map<String, Value>) -> &str {
    match given(record, "status").unwrap_or("final") {
        known @ ("final" | "amended" | "preliminary" | "corrected" | "cancelled"
        | "entered-in-error" | "registered") => known,
        _ => "unknown",
    }
}

/// The resource of a preference of `kind` (`FH7.146`).
pub(super) fn resource(kind: Kind, record: &Map<String, Value>, offset: &str) -> Value {
    let wanted = category(kind);
    let treatment = kind == Kind::Treatment;
    let profile = format!("http://hl7.org/fhir/us/core/StructureDefinition/us-core-{wanted}");
    let named = treatment.then_some("Treatment Intervention Preference");
    let stored = given(record, "code").unwrap_or_default();
    let display = given(record, "code_text").or_else(|| {
        listed(kind)
            .iter()
            .find(|(code, _)| *code == stored)
            .map(|(_, name)| *name)
    });
    let mut out = json!({
        "resourceType": "Observation",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1", "profile": [profile] },
        "status": status(record),
        "category": [{ "coding": [coding(CATEGORIES, wanted, named)] }],
        "code": { "coding": [coding(LOINC, stored, display)] },
    });
    if let Some(patient) = given(record, "puuid") {
        out["subject"] = json!({ "reference": format!("Patient/{patient}") });
        if !treatment {
            out["subject"]["type"] = json!("Patient");
        }
    }
    if let Some(date) = given(record, "date").map(|d| instant(d, offset)) {
        out["meta"]["lastUpdated"] = json!(date);
        out["effectiveDateTime"] = json!(date);
    }
    value(record, &mut out);
    if let Some(note) = given(record, "note") {
        out["note"] = json!([{ "text": note }]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::value;
    use serde_json::json;

    #[test]
    fn a_no_is_kept_and_words_claim_no_code_system() {
        let of = |record: serde_json::Value| {
            let mut out = json!({});
            value(record.as_object().expect("object"), &mut out);
            out
        };
        let no = of(json!({"value_type": "boolean", "value_boolean": "0"}));
        assert_eq!(no, json!({"valueBoolean": false}));
        let words = of(json!({"value_type": "coded", "value_display": "Only words"}));
        assert_eq!(
            words,
            json!({"valueCodeableConcept": {"text": "Only words"}})
        );
        assert!(
            of(json!({"value_type": "boolean"}))
                .get("dataAbsentReason")
                .is_some()
        );
    }
}
