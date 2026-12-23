//! Occupation and sexual orientation observations (`fhir:FH7.148`–`FH7.150`),
//! as OpenEMR's employer and patient observation services build them.

use serde_json::{Map, Value, json};

use crate::fhir_encounter::{coding, given, instant};

/// The codes of the pregnancy observations, intent first as OpenEMR lists them.
pub(super) const PREGNANCY: [&str; 2] = ["86645-9", "82810-3"];

/// The code of an occupation, and of a sexual orientation.
pub(super) const OCCUPATION: &str = "11341-5";
pub(super) const ORIENTATION: &str = "76690-7";

const LOINC: &str = "http://loinc.org";
const OCCUPATIONS: &str = "urn:oid:2.16.840.1.114222.4.11.7901";
const INDUSTRIES: &str = "urn:oid:2.16.840.1.114222.4.11.7900";

/// A listed answer as a concept: `system` for a plain code, else the system its
/// type names.
fn concept(code: &str, system: Option<&str>, title: Option<&str>) -> Value {
    let (system, code) = match code.split_once(':') {
        Some(("SNOMED" | "SNOMED-CT", code)) => (Some("http://snomed.info/sct"), code),
        Some(("HL7", code)) => (
            Some("http://terminology.hl7.org/CodeSystem/v3-NullFlavor"),
            code,
        ),
        _ => (system, code),
    };
    let mut out = coding(system.unwrap_or_default(), code, title);
    if system.is_none()
        && let Some(map) = out.as_object_mut()
    {
        map.shift_remove("system");
    }
    json!({ "coding": [out] })
}

/// Put the answer of `record`'s columns into `out`: coded when the list has a
/// code for it, else its words.
fn answer(
    record: &Map<String, Value>,
    (stored, codes, title): (&str, &str, &str),
    system: Option<&str>,
    out: &mut Value,
) -> bool {
    let Some(stored) = given(record, stored) else {
        return false;
    };
    match given(record, codes) {
        Some(code) => {
            out["valueCodeableConcept"] = concept(code, system, given(record, title));
        }
        None => out["valueString"] = json!(given(record, title).unwrap_or(stored)),
    }
    true
}

/// The members every one of these has (`FH7.149`).
fn observation(
    record: &Map<String, Value>,
    id: &str,
    (code, name, profile): (&str, &str, &str),
    offset: &str,
) -> Value {
    let uri = format!("http://hl7.org/fhir/us/core/StructureDefinition/{profile}");
    let profiles = ["", "|7.0.0", "|8.0.0"].map(|v| format!("{uri}{v}"));
    let category = "http://terminology.hl7.org/CodeSystem/observation-category";
    let mut out = json!({
        "resourceType": "Observation",
        "id": id,
        "meta": { "versionId": "1", "profile": profiles },
        "status": "final",
        "category": [{ "coding": [coding(category, "social-history", Some("Social History"))] }],
        "code": { "coding": [coding(LOINC, code, Some(name))] },
    });
    if let Some(patient) = given(record, "puuid") {
        out["subject"] = json!({ "reference": format!("Patient/{patient}") });
    }
    out["performer"] = json!([match given(record, "user_uuid") {
        Some(user) =>
            json!({ "reference": format!("Practitioner/{user}"), "type": "Practitioner" }),
        None => json!({ "extension": [{
            "valueCode": "unknown",
            "url": "http://hl7.org/fhir/StructureDefinition/data-absent-reason",
        }] }),
    }]);
    if let Some(changed) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    match given(record, "date").map(|d| instant(d, offset)) {
        Some(date) => {
            out["issued"] = json!(date);
            match given(record, "date_end") {
                Some(end) => {
                    out["effectivePeriod"] = json!({ "start": date, "end": instant(end, offset) });
                }
                None => out["effectiveDateTime"] = json!(date),
            }
        }
        None => {
            out["_effectiveDateTime"] = json!({ "extension": [{
                "valueCode": "unknown",
                "url": "http://hl7.org/fhir/StructureDefinition/data-absent-reason",
            }] });
        }
    }
    out
}

/// The occupation of one employment, with its industry.
pub(super) fn occupation(record: &Map<String, Value>, offset: &str) -> Value {
    let id = given(record, "uuid").unwrap_or_default();
    let named = (OCCUPATION, "Occupation", "us-core-observation-occupation");
    let mut out = observation(record, id, named, offset);
    let columns = ("value", "value_codes", "value_title");
    if !answer(record, columns, Some(OCCUPATIONS), &mut out) {
        let absent = "http://terminology.hl7.org/CodeSystem/data-absent-reason";
        out["dataAbsentReason"] = json!({ "coding": [coding(absent, "unknown", Some("Unknown"))] });
    }
    let industry = "History of Occupation industry";
    let mut component = json!({ "code": { "coding": [coding(LOINC, "86188-0", Some(industry))] } });
    let columns = ("industry", "industry_codes", "industry_title");
    if answer(record, columns, Some(INDUSTRIES), &mut component) {
        out["component"] = json!([component]);
    }
    out
}

/// What a screening history says of `code`, one of [`PREGNANCY`], as the
/// observation `id`; nothing when it says nothing.
pub(super) fn pregnancy(
    record: &Map<String, Value>,
    (code, id): (&str, &str),
    offset: &str,
) -> Option<Value> {
    let (named, columns) = if code == PREGNANCY[0] {
        let named = ("Pregnancy intent", "us-core-observation-pregnancyintent");
        (named, ("pregnancy_intent", "intent_codes", "intent_title"))
    } else {
        let named = ("Pregnancy status", "us-core-observation-pregnancystatus");
        (named, ("pregnancy_status", "status_codes", "status_title"))
    };
    given(record, columns.0)?;
    let mut out = observation(record, id, (code, named.0, named.1), offset);
    if let Some(encounter) = given(record, "euuid") {
        out["encounter"] = json!({ "reference": format!("Encounter/{encounter}") });
    }
    answer(record, columns, None, &mut out);
    Some(out)
}

/// The patient's recorded sexual orientation, as the observation `id`.
pub(super) fn orientation(record: &Map<String, Value>, id: &str, offset: &str) -> Value {
    let named = (
        ORIENTATION,
        "Sexual Orientation",
        "us-core-observation-sexual-orientation",
    );
    let mut out = observation(record, id, named, offset);
    answer(
        record,
        ("value", "value_codes", "value_title"),
        None,
        &mut out,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::occupation;
    use serde_json::json;

    #[test]
    fn unlisted_work_keeps_its_words_and_a_missing_date_is_said_so() {
        let record = json!({"value": "no-such", "industry": "other-such"});
        let out = occupation(record.as_object().expect("object"), "+00:00");
        assert_eq!(out["valueString"], "no-such");
        assert_eq!(out["component"][0]["valueString"], "other-such");
        assert!(out.get("effectiveDateTime").is_none());
        assert!(out.get("_effectiveDateTime").is_some());
    }
}
