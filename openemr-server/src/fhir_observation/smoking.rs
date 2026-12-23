//! The smoking observations (`fhir:FH7.69`–`FH7.72`), as OpenEMR's
//! `FhirObservationSocialHistoryService` builds them.

use serde_json::{Map, Value, json};

use crate::fhir_allergy::{a_coding, parsed};
use crate::fhir_encounter::{coding, given, instant};

/// Smoking status, and pack-years.
pub(super) const CODES: [&str; 2] = ["72166-2", "401201003"];

const PROFILE: &str = "http://hl7.org/fhir/us/core/StructureDefinition/us-core-smokingstatus";

/// The part `index` of the stored `tobacco` column, when it holds something.
fn part(record: &Map<String, Value>, index: usize) -> Option<&str> {
    let stored = record.get("tobacco")?.as_str()?;
    let part = stored.split('|').nth(index)?.trim();
    (!part.is_empty()).then_some(part)
}

/// The value of the observation `code`, as the member and what goes in it;
/// `None` when nothing is recorded (`FH7.71`).
fn value(record: &Map<String, Value>, code: &str) -> Option<(&'static str, Value)> {
    if code == CODES[1] {
        let count = part(record, 4)?.parse::<f64>().ok()?;
        if !count.is_finite() || count <= 0.0 {
            return None;
        }
        #[allow(
            clippy::cast_possible_truncation,
            reason = "whole and below 1e15, so exact"
        )]
        let whole = (count.fract() == 0.0 && count < 1e15).then(|| json!(count as i64));
        let count = whole.unwrap_or_else(|| json!(count));
        return Some(("valueQuantity", json!({ "value": count })));
    }
    if part(record, 3).is_some() {
        let title = given(record, "smoking_title");
        let coded = given(record, "smoking_codes").and_then(|codes| {
            let (system, code, _) = *parsed(codes).first()?;
            Some(a_coding(system, code, title))
        });
        if let Some(coding) = coded {
            return Some(("valueCodeableConcept", json!({ "coding": [coding] })));
        }
        if let Some(title) = title {
            return Some(("valueString", json!(title)));
        }
    }
    part(record, 0).map(|note| ("valueString", json!(note)))
}

/// The observation `code` of a history, with the uuid `id`; `None` when the
/// history records no such thing.
pub(super) fn resource(
    record: &Map<String, Value>,
    code: &str,
    id: &str,
    offset: &str,
) -> Option<Value> {
    let (member, value) = value(record, code)?;
    let (system, display) = if code == CODES[0] {
        ("http://loinc.org", "Tobacco smoking status NHIS")
    } else {
        (
            "http://snomed.info/sct",
            "Cigarette pack-years (observable entity)",
        )
    };
    let category = "http://terminology.hl7.org/CodeSystem/observation-category";
    let profiles = ["", "|3.1.1", "|7.0.0", "|8.0.0"].map(|v| format!("{PROFILE}{v}"));
    let mut out = json!({
        "resourceType": "Observation",
        "id": id,
        "meta": { "versionId": "1", "profile": profiles },
        "status": "final",
        "category": [{ "coding": [coding(category, "social-history", Some("Social History"))] }],
        "code": { "coding": [coding(system, code, Some(display))] },
    });
    out[member] = value;
    if let Some(date) = given(record, "date") {
        let date = instant(date, offset);
        out["meta"]["lastUpdated"] = json!(date);
        out["effectiveDateTime"] = json!(date);
        out["issued"] = json!(date);
    }
    if let Some(patient) = given(record, "puuid") {
        out["subject"] = json!({ "reference": format!("Patient/{patient}") });
    }
    let performer = given(record, "user_uuid").map_or_else(
        || {
            let url = "http://hl7.org/fhir/StructureDefinition/data-absent-reason";
            json!({ "extension": [{ "valueCode": "unknown", "url": url }] })
        },
        |user| json!({ "reference": format!("Practitioner/{user}"), "type": "Practitioner" }),
    );
    out["performer"] = json!([performer]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::{CODES, value};
    use serde_json::json;

    #[test]
    fn the_stored_column_is_never_sent_whole() {
        let none = json!({"tobacco": "|quittobacco|2020-01-01||"});
        let none = none.as_object().expect("object");
        assert!(value(none, CODES[0]).is_none());
        assert!(value(none, CODES[1]).is_none());
        let noted = json!({"tobacco": "pipe|currenttobacco|||0.5"});
        let noted = noted.as_object().expect("object");
        assert_eq!(value(noted, CODES[0]), Some(("valueString", json!("pipe"))));
        let packs = Some(("valueQuantity", json!({"value": 0.5})));
        assert_eq!(value(noted, CODES[1]), packs);
    }
}
