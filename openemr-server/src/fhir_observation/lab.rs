//! A laboratory result as an observation (`fhir:FH7.65`–`FH7.68`), as
//! OpenEMR's `FhirObservationLaboratoryService` builds it.

use openemr_db::codes;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_allergy::{a_coding, parsed};
use crate::fhir_encounter::{coding, instant};

const PROFILE: &str = "http://hl7.org/fhir/us/core/StructureDefinition/us-core-observation-lab";

/// The common laboratory units that are UCUM codes as written.
const UCUM: [&str; 45] = [
    "%", "/min", "10*12/L", "10*3/uL", "10*6/uL", "10*9/L", "Cel", "L", "U/L", "[iU]/L", "[pH]",
    "cm", "fL", "g", "g/L", "g/dL", "h", "kg", "m[IU]/L", "m[iU]/mL", "mL", "mL/min", "meq/L",
    "mg", "mg/L", "mg/dL", "min", "mm", "mm/h", "mm[Hg]", "mmol/L", "mmol/mol", "ng/dL", "ng/mL",
    "nmol/L", "pg", "pg/mL", "pmol/L", "s", "u[IU]/mL", "ug", "ug/L", "ug/dL", "ug/mL", "umol/L",
];

/// The record's text, when it is there; unlike a flag, `0` is a result.
fn text<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record
        .get(key)
        .and_then(Value::as_str)
        .filter(|v| !v.trim().is_empty())
}

/// A number, whole ones written without a decimal point.
pub(super) fn number(text: &str) -> Option<Value> {
    let number = text.trim().parse::<f64>().ok().filter(|n| n.is_finite())?;
    #[allow(
        clippy::cast_possible_truncation,
        reason = "whole and below 1e15, so exact"
    )]
    let whole = (number.fract() == 0.0 && number.abs() < 1e15).then(|| json!(number as i64));
    Some(whole.unwrap_or_else(|| json!(number)))
}

/// A quantity of `value` in `unit` (`FH7.68`).
pub(super) fn quantity(value: &Value, unit: Option<&str>) -> Value {
    let mut out = json!({ "value": value });
    if let Some(unit) = unit.map(str::trim).filter(|u| *u != "0") {
        out["unit"] = json!(unit);
        let code = match unit.to_lowercase().as_str() {
            "mcg" => Some("ug"),
            "grams" => Some("g"),
            _ => UCUM.iter().find(|u| **u == unit).copied(),
        };
        if let Some(code) = code {
            out["system"] = json!("http://unitsofmeasure.org");
            out["code"] = json!(code);
        }
    }
    out
}

/// Whether `code` is shaped as a LOINC code: digits, a hyphen, a check digit.
fn is_loinc(code: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    code.split_once('-')
        .is_some_and(|(number, check)| digits(number) && check.len() == 1 && digits(check))
}

/// What was tested (`FH7.67`).
fn test(record: &Map<String, Value>) -> Value {
    let name = text(record, "result_text");
    match (text(record, "result_code"), name) {
        (Some(code), _) => {
            let system = is_loinc(code).then_some("http://loinc.org");
            json!({ "coding": [a_coding(system, code, name)] })
        }
        (None, Some(name)) => json!({ "text": name }),
        (None, None) => {
            let system = "http://terminology.hl7.org/CodeSystem/v3-NullFlavor";
            json!({ "coding": [coding(system, "UNK", Some("unknown"))] })
        }
    }
}

/// The reference range: two numbers as its ends, else its text.
fn range(record: &Map<String, Value>) -> Option<Value> {
    let stored = text(record, "range")?.trim();
    let unit = text(record, "units");
    let ends = stored
        .split_once('-')
        .and_then(|(low, high)| Some((number(low)?, number(high)?)));
    Some(match ends {
        Some((low, high)) => {
            json!([{ "low": quantity(&low, unit), "high": quantity(&high, unit) }])
        }
        None => json!([{ "text": stored }]),
    })
}

fn status(record: &Map<String, Value>) -> &str {
    match text(record, "result_status").unwrap_or_default() {
        "prelim" => "preliminary",
        "correct" => "corrected",
        "cancel" => "cancelled",
        "error" => "entered-in-error",
        known @ ("registered" | "preliminary" | "final" | "amended" | "corrected" | "cancelled"
        | "entered-in-error") => known,
        _ => "unknown",
    }
}

fn interpretation(record: &Map<String, Value>) -> Option<Value> {
    let flag = text(record, "abnormal").filter(|f| *f != "0")?;
    let title = text(record, "abnormal_title");
    Some(match text(record, "abnormal_codes") {
        Some(code) => {
            let system = "http://terminology.hl7.org/CodeSystem/v3-ObservationInterpretation";
            json!([{ "coding": [coding(system, code, title)] }])
        }
        None => json!([{ "text": title.unwrap_or(flag) }]),
    })
}

/// Put the result on `out`: a quantity, a coded concept, text, or why there
/// is none.
async fn value(
    conn: &mut PgConnection,
    out: &mut Value,
    record: &Map<String, Value>,
) -> Result<(), openemr_db::Error> {
    let Some(result) = text(record, "result") else {
        let system = "http://terminology.hl7.org/CodeSystem/data-absent-reason";
        out["dataAbsentReason"] = json!({ "coding": [coding(system, "unknown", Some("Unknown"))] });
        return Ok(());
    };
    if let Some(number) = number(result) {
        out["valueQuantity"] = quantity(&number, text(record, "units"));
        return Ok(());
    }
    if let Some((Some(system), code, listed)) = parsed(result).first().copied() {
        let described = codes::lookup_description(conn, listed).await?;
        if !described.is_empty() {
            let coded = a_coding(Some(system), code, Some(&described));
            out["valueCodeableConcept"] = json!({ "coding": [coded] });
            return Ok(());
        }
    }
    out["valueString"] = json!(result);
    Ok(())
}

/// The observation of a laboratory result (`FH7.66`), `offset` the database
/// session's.
pub(super) async fn resource(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
    offset: &str,
) -> Result<Value, openemr_db::Error> {
    let category = "http://terminology.hl7.org/CodeSystem/observation-category";
    let profiles = ["", "|3.1.1", "|7.0.0", "|8.0.0"].map(|v| format!("{PROFILE}{v}"));
    let mut out = json!({
        "resourceType": "Observation",
        "id": text(record, "uuid"),
        "meta": { "versionId": "1", "profile": profiles },
        "status": status(record),
        "category": [{ "coding": [coding(category, "laboratory", Some("Laboratory"))] }],
        "code": test(record),
    });
    if let Some(date) = text(record, "report_date") {
        out["meta"]["lastUpdated"] = json!(instant(date, offset));
        out["effectiveDateTime"] = json!(instant(date, offset));
    }
    for (key, member, to) in [
        ("puuid", "subject", "Patient"),
        ("euuid", "encounter", "Encounter"),
        ("specimen_uuid", "specimen", "Specimen"),
    ] {
        if let Some(id) = text(record, key) {
            out[member] = json!({ "reference": format!("{to}/{id}"), "type": to });
        }
    }
    if let Some(id) = text(record, "provider_uuid") {
        out["performer"] =
            json!([{ "reference": format!("Practitioner/{id}"), "type": "Practitioner" }]);
    }
    if let Some(comment) = text(record, "comments") {
        out["note"] = json!([{ "text": comment }]);
    }
    if let Some(flag) = interpretation(record) {
        out["interpretation"] = flag;
    }
    if let Some(range) = range(record) {
        out["referenceRange"] = range;
    }
    value(conn, &mut out, record).await?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{range, status, test as tested};
    use serde_json::json;

    #[test]
    fn a_result_keeps_what_gives_it_meaning() {
        let record = json!({"result_text": "Unnamed", "range": "0-5", "result_status": "prelim"});
        let record = record.as_object().expect("object");
        assert_eq!(tested(record), json!({"text": "Unnamed"}));
        assert_eq!(range(record).expect("range")[0]["low"]["value"], 0);
        assert_eq!(status(record), "preliminary");
        let local = json!({"result_code": "LOCAL-1x", "range": "<5"});
        let local = local.as_object().expect("object");
        assert!(tested(local)["coding"][0].get("system").is_none());
        assert_eq!(range(local), Some(json!([{"text": "<5"}])));
    }
}
