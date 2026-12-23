//! One vital sign observation (`fhir:FH7.59`, `FH7.60`).

use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::fhir_encounter::{coding, given};

const BASE: &str = "http://hl7.org/fhir/us/core/StructureDefinition/";
const LOINC: &str = "http://loinc.org";

/// The observations of a vitals form, in the order they are answered.
pub(super) const CODES: [&str; 15] = [
    "85353-1", "9279-1", "8867-4", "2708-6", "59408-5", "8310-5", "8327-9", "8302-2", "9843-4",
    "29463-7", "39156-5", "85354-9", "8289-1", "59576-9", "77606-2",
];

/// The code's name, and the measurement it reads.
fn named(code: &str) -> (&'static str, &'static str) {
    match code {
        "85353-1" => (
            "Vital signs, weight, height, head circumference, oxygen saturation and BMI panel",
            "",
        ),
        "9279-1" => ("Respiratory Rate", "respiration"),
        "8867-4" => ("Heart rate", "pulse"),
        "2708-6" => ("Oxygen saturation in Arterial blood", "oxygen_saturation"),
        "59408-5" => (
            "Oxygen saturation in Arterial blood by Pulse oximetry",
            "oxygen_saturation",
        ),
        "8310-5" => ("Body Temperature", "temperature"),
        "8327-9" => ("Temperature Location", ""),
        "8302-2" => ("Body height", "height"),
        "9843-4" => ("Head Occipital-frontal circumference", "head_circ"),
        "29463-7" => ("Body weight", "weight"),
        "39156-5" => ("Body mass index (BMI) [Ratio]", "BMI"),
        "85354-9" => ("Blood pressure systolic and diastolic", ""),
        "8289-1" => (
            "Head Occipital-frontal circumference Percentile",
            "ped_head_circ",
        ),
        "59576-9" => (
            "Body mass index (BMI) [Percentile] Per age and sex",
            "ped_bmi",
        ),
        "77606-2" => ("Weight-for-length Per age and sex", "ped_weight_height"),
        _ => ("", ""),
    }
}

/// The US Core profiles the observation claims.
fn profiles(code: &str) -> Vec<String> {
    let versions = |url: String, versions: &[&str]| {
        let mut out = vec![url.clone()];
        out.extend(versions.iter().map(|v| format!("{url}|{v}")));
        out
    };
    let all = |name: &str| versions(format!("{BASE}{name}"), &["3.1.1", "7.0.0", "8.0.0"]);
    let paired = |old: &str, name: &str| {
        let mut out = versions(old.to_owned(), &["3.1.1"]);
        out.extend(versions(format!("{BASE}{name}"), &["7.0.0", "8.0.0"]));
        out
    };
    let hl7 = "http://hl7.org/fhir/StructureDefinition/";
    match code {
        "85353-1" => paired(
            "http://hl7.org/fhir/R4/observation-vitalsigns",
            "us-core-vital-signs",
        ),
        "9279-1" => paired(&format!("{hl7}resprate"), "us-core-respiratory-rate"),
        "8867-4" => paired(&format!("{hl7}heartrate"), "us-core-heart-rate"),
        "2708-6" | "59408-5" => all("us-core-pulse-oximetry"),
        "8310-5" => paired(&format!("{hl7}bodytemp"), "us-core-body-temperature"),
        "8327-9" => versions(
            format!("{BASE}us-core-simple-observation"),
            &["7.0.0", "8.0.0"],
        ),
        "8302-2" => paired(&format!("{hl7}bodyheight"), "us-core-body-height"),
        "9843-4" => all("us-core-head-circumference"),
        "29463-7" => paired(&format!("{hl7}bodyweight"), "us-core-body-weight"),
        "39156-5" => all("us-core-bmi"),
        "85354-9" => paired(&format!("{hl7}bp"), "us-core-blood-pressure"),
        "8289-1" => all("head-occipital-frontal-circumference-percentile"),
        "59576-9" => all("pediatric-bmi-for-age"),
        "77606-2" => all("pediatric-weight-for-height"),
        _ => Vec::new(),
    }
}

fn absent() -> Value {
    let system = "http://terminology.hl7.org/CodeSystem/data-absent-reason";
    json!({ "coding": [coding(system, "unknown", Some("Unknown"))] })
}

/// The measurement `column` as a quantity, when it was recorded: more than
/// nothing.
fn quantity(record: &Map<String, Value>, column: &str) -> Option<Value> {
    let number = match record.get(column)? {
        Value::String(text) => text.replace(',', "").trim().parse::<f64>().ok()?,
        other => other.as_f64()?,
    };
    if !number.is_finite() || number <= 0.0 {
        return None;
    }
    // A whole number is written without a decimal point.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "whole and below 1e15, so exact"
    )]
    let value = if number.fract() == 0.0 && number < 1e15 {
        json!(number as i64)
    } else {
        json!(number)
    };
    let stored = given(record, &format!("{column}_unit"))?;
    let (unit, code) = match stored {
        "in" => ("in_i", "[in_i]"),
        "lb" => ("lb_av", "[lb_av]"),
        "degF" => ("degF", "[degF]"),
        other => (other, other),
    };
    Some(json!({
        "value": value,
        "unit": unit,
        "system": "http://unitsofmeasure.org",
        "code": code,
    }))
}

/// Put the value of `column`, or why there is none, and its recorded
/// interpretation on `out`.
fn measured(out: &mut Value, record: &Map<String, Value>, column: &str) {
    match quantity(record, column) {
        Some(value) => out["valueQuantity"] = value,
        None => out["dataAbsentReason"] = absent(),
    }
    interpreted(out, record, column);
}

fn interpreted(out: &mut Value, record: &Map<String, Value>, column: &str) {
    let detail = record
        .get("details")
        .and_then(|d| d.get(column))
        .and_then(Value::as_object);
    if let Some(detail) = detail
        && let Some(code) = given(detail, "interpretation_codes")
    {
        let system = "http://terminology.hl7.org/CodeSystem/v3-ObservationInterpretation";
        let title = given(detail, "interpretation_title");
        out["interpretation"] = json!([{ "coding": [coding(system, code, title)] }]);
    }
}

fn component(record: &Map<String, Value>, column: &str, code: &str, display: &str) -> Value {
    let mut out = json!({ "code": { "coding": [coding(LOINC, code, Some(display))] } });
    measured(&mut out, record, column);
    out
}

/// The parts particular to the code.
fn body(out: &mut Value, code: &str, ids: &[Uuid], record: &Map<String, Value>) {
    match code {
        "85353-1" => {
            // Every measurement but the panel itself and the percentiles.
            let members: Vec<Value> = CODES
                .iter()
                .zip(ids)
                .skip(1)
                .take(11)
                .map(|(code, id)| {
                    json!({
                        "reference": format!("Observation/{id}"),
                        "type": "Observation",
                        "display": named(code).0,
                    })
                })
                .collect();
            out["hasMember"] = Value::Array(members);
            if let Some(note) = given(record, "note") {
                out["note"] = json!([{ "text": note }]);
            }
        }
        "2708-6" | "59408-5" => {
            measured(out, record, "oxygen_saturation");
            out["code"] = json!({
                "coding": [
                    coding(LOINC, "2708-6", Some(named("2708-6").0)),
                    coding(LOINC, "59408-5", Some(named("59408-5").0)),
                ],
                "text": "oxygen_saturation",
            });
            out["component"] = json!([
                component(
                    record,
                    "oxygen_flow_rate",
                    "3151-8",
                    "Inhaled oxygen flow rate"
                ),
                component(
                    record,
                    "inhaled_oxygen_concentration",
                    "3150-0",
                    "Inhaled oxygen concentration"
                ),
            ]);
        }
        "85354-9" => {
            if quantity(record, "bps").is_none() && quantity(record, "bpd").is_none() {
                out["dataAbsentReason"] = absent();
            }
            out["component"] = json!([
                component(record, "bps", "8480-6", "Systolic blood pressure"),
                component(record, "bpd", "8462-4", "Diastolic blood pressure"),
            ]);
        }
        "8327-9" => match given(record, "temp_method") {
            Some(method) => out["valueString"] = json!(method),
            None => out["dataAbsentReason"] = absent(),
        },
        _ => measured(out, record, named(code).1),
    }
}

/// The observation `code` of a vitals form, its uuid `id` and the form's
/// observations' `ids`; `time` writes a stored time.
pub(super) fn resource(
    code: &str,
    id: Uuid,
    ids: &[Uuid],
    record: &Map<String, Value>,
    time: &dyn Fn(&str) -> String,
) -> Value {
    let category = "http://terminology.hl7.org/CodeSystem/observation-category";
    let mut out = json!({
        "resourceType": "Observation",
        "id": id.to_string(),
        "meta": { "versionId": "1", "profile": profiles(code) },
        "status": "final",
        "category": [{ "coding": [coding(category, "vital-signs", None)] }],
        "code": { "coding": [coding(LOINC, code, Some(named(code).0))] },
    });
    if let Some(updated) = given(record, "last_updated") {
        out["meta"]["lastUpdated"] = json!(time(updated));
    }
    if let Some(date) = given(record, "date") {
        out["effectiveDateTime"] = json!(time(date));
    }
    for (key, member, to) in [
        ("puuid", "subject", "Patient"),
        ("euuid", "encounter", "Encounter"),
    ] {
        if let Some(id) = given(record, key) {
            out[member] = json!({ "reference": format!("{to}/{id}"), "type": to });
        }
    }
    if let (Some(user), Some(_)) = (given(record, "user_uuid"), given(record, "user_npi")) {
        out["performer"] = json!([{
            "reference": format!("Practitioner/{user}"),
            "type": "Practitioner",
        }]);
    }
    body(&mut out, code, ids, record);
    out
}

#[cfg(test)]
mod tests {
    use super::{CODES, quantity, resource};
    use serde_json::json;
    use uuid::Uuid;

    #[test]
    fn each_saturation_carries_the_reading() {
        let record = json!({"oxygen_saturation": "98.00", "oxygen_saturation_unit": "%"});
        let record = record.as_object().expect("object");
        let ids = [Uuid::nil(); 15];
        for code in ["2708-6", "59408-5"] {
            let out = resource(code, ids[0], &ids, record, &str::to_owned);
            assert_eq!(out["valueQuantity"]["value"], 98, "{code}");
        }
    }

    #[test]
    fn nothing_recorded_is_no_value() {
        let record =
            json!({"weight": "0.000000", "weight_unit": "lb", "height": "68", "height_unit": "in"});
        let record = record.as_object().expect("object");
        assert!(quantity(record, "weight").is_none());
        assert_eq!(
            quantity(record, "height").expect("height")["code"],
            "[in_i]"
        );
        let ids = [Uuid::nil(); 15];
        let panel = resource(CODES[0], ids[0], &ids, record, &str::to_owned);
        assert_eq!(panel["hasMember"].as_array().map(Vec::len), Some(11));
    }
}
