//! Whose patient a FHIR write may touch (`FH7.346`, `FH7.347`), as OpenEMR's
//! `FhirGenericRestController` decides it (`patientWrite`,
//! `enforcePatientCompartment`).

use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::fhir_generic_write::reference_uuid;
use crate::fhir_write::outcome;

/// The resource of a route's pattern.
fn kind(pattern: &str) -> &str {
    pattern.split('/').nth(2).unwrap_or_default()
}

/// Whether the resource belongs to a patient, so that a token bound to one
/// may write it for that one alone.
pub(crate) fn is_patients(pattern: &str) -> bool {
    matches!(
        kind(pattern),
        "AllergyIntolerance"
            | "Appointment"
            | "CarePlan"
            | "CareTeam"
            | "Condition"
            | "Coverage"
            | "Device"
            | "Encounter"
            | "Goal"
            | "Immunization"
            | "MedicationRequest"
            | "Observation"
            | "RelatedPerson"
            | "ServiceRequest"
            | "Task"
    )
}

/// Whether a write of the resource in a patient's context is refused as one
/// (`FH7.346`), rather than not built.
pub(crate) fn refuses_patients(pattern: &str) -> bool {
    is_patients(pattern) || matches!(kind(pattern), "Medication" | "Person" | "PractitionerRole")
}

/// The refusal of a write in a patient's context.
pub(crate) fn refused() -> Response {
    let text = "FHIR write endpoints do not accept patient-context tokens";
    outcome(StatusCode::FORBIDDEN, "error", "forbidden", text)
}

/// The refusal of a write whose token's patient cannot be reached (`FH7.351`).
pub(crate) fn lost() -> Response {
    let text = "The token's patient can't be reached";
    outcome(StatusCode::FORBIDDEN, "error", "forbidden", text)
}

/// The patient a reference names, read as the writes read it (`FH7.219`):
/// its id, or `""` for a patient the writes would not find by it, such as
/// another server's. `fhir` is this server's FHIR address.
fn named(element: Option<&Value>, fhir: &str) -> Option<String> {
    let reference = element?.get("reference")?.as_str()?;
    if !reference
        .split(['/', '#', '?'])
        .any(|part| part == "Patient")
    {
        return None;
    }
    Some(reference_uuid(reference, "Patient", fhir).unwrap_or_default())
}

/// The member a write of the resource reads its patient from.
fn own_member(pattern: &str) -> &'static str {
    match kind(pattern) {
        "AllergyIntolerance" | "Device" | "Immunization" | "RelatedPerson" => "patient",
        "Appointment" => "participant",
        "Coverage" => "beneficiary",
        "Task" => "for",
        _ => "subject",
    }
}

/// The patients the body names, each with the member that names it.
fn patients(body: &Map<String, Value>, fhir: &str) -> Vec<(&'static str, String)> {
    let mut found: Vec<(&str, String)> = ["subject", "patient", "beneficiary", "for"]
        .into_iter()
        .filter_map(|member| Some((member, named(body.get(member), fhir)?)))
        .collect();
    let participants: Vec<&Value> = match body.get("participant") {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(Value::Object(items)) => items.values().collect(),
        _ => Vec::new(),
    };
    for participant in participants {
        found.extend(
            ["actor", "member", "individual"]
                .iter()
                .filter_map(|member| named(participant.get(*member), fhir))
                .map(|id| ("participant", id)),
        );
    }
    found
}

/// The refusal of a `body` that is not about the patient `bound` alone
/// (`FH7.347`), as a write of `pattern` reads it.
pub(crate) fn problem(
    pattern: &str,
    body: &Map<String, Value>,
    (bound, fhir): (Uuid, &str),
) -> Option<Response> {
    let bound = bound.to_string();
    let patients = patients(body, fhir);
    let own = own_member(pattern);
    let text = if !patients
        .iter()
        .all(|(_, id)| id.eq_ignore_ascii_case(&bound))
    {
        "Patient reference in request body does not match the token-bound patient"
    } else if patients.iter().any(|(member, _)| *member == own) {
        return None;
    } else {
        "Request body must name the token-bound patient for this resource"
    };
    Some(outcome(StatusCode::FORBIDDEN, "error", "forbidden", text))
}

#[cfg(test)]
mod tests {
    use super::{is_patients, own_member, problem, refused, refuses_patients};
    use serde_json::{Value, json};
    use uuid::Uuid;

    const BOUND: Uuid = Uuid::from_u128(0xab);
    const FHIR: &str = "https://emr.example/apis/default/fhir";

    fn may(pattern: &str, body: &Value) -> bool {
        problem(pattern, body.as_object().expect("body"), (BOUND, FHIR)).is_none()
    }

    fn patient(id: Uuid) -> Value {
        json!({ "reference": format!("Patient/{id}") })
    }

    /// `FH7.346`: the writes refused to a token in a patient's context, and
    /// those a bound token is not limited in.
    #[test]
    fn a_patients_token_is_refused_the_writes_of_records() {
        for kind in ["Condition", "Medication", "Person", "PractitionerRole"] {
            assert!(refuses_patients(&format!("/fhir/{kind}")), "{kind}");
        }
        for kind in ["Organization", "Location", "Practitioner", "Group"] {
            let pattern = format!("/fhir/{kind}/:uuid");
            assert!(!refuses_patients(&pattern), "{kind}");
            assert!(!is_patients(&pattern), "{kind}");
        }
        for kind in ["Medication", "Person", "PractitionerRole"] {
            assert!(!is_patients(&format!("/fhir/{kind}")), "{kind}");
        }
        assert_eq!(refused().status(), axum::http::StatusCode::FORBIDDEN);
    }

    /// `FH7.347`: the bound patient, where the resource names its own.
    #[test]
    fn a_body_names_the_bound_patient_in_its_own_member() {
        let own = patient(BOUND);
        let upper = json!({ "reference": format!("Patient/{}", BOUND.to_string().to_uppercase()) });
        let far = json!({ "reference": format!("{FHIR}/Patient/{BOUND}") });
        let other = patient(Uuid::from_u128(0xcd));
        for (kind, member) in [
            ("AllergyIntolerance", "patient"),
            ("CarePlan", "subject"),
            ("CareTeam", "subject"),
            ("Condition", "subject"),
            ("Coverage", "beneficiary"),
            ("Device", "patient"),
            ("Encounter", "subject"),
            ("Goal", "subject"),
            ("Immunization", "patient"),
            ("MedicationRequest", "subject"),
            ("Observation", "subject"),
            ("RelatedPerson", "patient"),
            ("ServiceRequest", "subject"),
            ("Task", "for"),
        ] {
            let pattern = format!("/fhir/{kind}/:uuid");
            assert!(is_patients(&pattern), "{kind}");
            assert_eq!(own_member(&pattern), member, "{kind}");
            for named in [&own, &upper, &far] {
                assert!(may(&pattern, &json!({ member: named })), "{kind}");
            }
            assert!(!may(&pattern, &json!({ member: other })), "{kind}");
            assert!(!may(&pattern, &json!({})), "{kind}");
            // Named only elsewhere, the write would read no patient.
            let elsewhere = json!({ "participant": [{ "actor": own }] });
            assert!(!may(&pattern, &elsewhere), "{kind}");
        }
        for actor in ["actor", "member", "individual"] {
            let with = |list: Value| may("/fhir/Appointment", &json!({ "participant": list }));
            assert!(with(json!([{ actor: own }])), "{actor}");
            assert!(!with(json!([{ actor: own }, { actor: other }])), "{actor}");
            assert!(!with(json!({ "0": { actor: other } })), "{actor}");
            assert!(with(json!({ "0": { actor: own } })), "{actor}");
        }
    }

    /// `FH7.347`: another patient is found however the reference is written,
    /// beside the bound one too.
    #[test]
    fn another_patient_is_not_hidden_by_how_it_is_written() {
        let other = Uuid::from_u128(0xcd);
        for hidden in [
            format!("Patient/{other}#x"),
            format!("Patient/{other}?x"),
            format!("Patient/{other}/"),
            format!("/Patient/{other}/#"),
            format!("Patient/{other}/_history/1"),
            format!("https://emr.example/apis/default/fhir/Patient/{other}?a=b"),
            // The writes find no patient of theirs by another server's address.
            format!("https://elsewhere.example/fhir/Patient/{BOUND}"),
            format!("Patient/{BOUND}/_history/1"),
            "Patient/".to_owned(),
            "Patient".to_owned(),
        ] {
            let hidden = json!({ "reference": hidden });
            let own = patient(BOUND);
            let team = json!({ "subject": hidden, "participant": [{ "actor": own }] });
            assert!(!may("/fhir/CareTeam", &team), "{hidden}");
            let visit = json!({ "participant": [{ "actor": own }, { "actor": hidden }] });
            assert!(!may("/fhir/Appointment", &visit), "{hidden}");
        }
        // Who is no patient is not the check's to refuse.
        let with = json!({
            "subject": patient(BOUND),
            "participant": [{ "member": { "reference": "Practitioner/x" } }],
        });
        assert!(may("/fhir/CareTeam", &with));
    }
}
