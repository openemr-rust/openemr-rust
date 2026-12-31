//! Whose patient a FHIR write may touch (`FH7.346`, `FH7.347`), as OpenEMR's
//! `FhirGenericRestController` decides it (`patientWrite`,
//! `enforcePatientCompartment`).

use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value};
use uuid::Uuid;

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

/// The patient a reference names.
fn named(element: Option<&Value>) -> Option<&str> {
    let reference = element?.get("reference")?.as_str()?;
    let (before, id) = reference.rsplit_once('/')?;
    let plain = !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    (plain && (before == "Patient" || before.ends_with("/Patient"))).then_some(id)
}

/// The patients the body is about.
fn patients(body: &Map<String, Value>) -> Vec<&str> {
    let mut found: Vec<&str> = ["subject", "patient", "beneficiary", "for"]
        .iter()
        .filter_map(|member| named(body.get(*member)))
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
                .filter_map(|member| named(participant.get(*member))),
        );
    }
    found
}

/// The refusal of a `body` that is not about the patient `bound` alone
/// (`FH7.347`).
pub(crate) fn problem(body: &Map<String, Value>, bound: Uuid) -> Option<Response> {
    let bound = bound.to_string();
    let patients = patients(body);
    let text = if patients.is_empty() {
        "Request body must name the token-bound patient for this resource"
    } else if patients.iter().all(|p| p.eq_ignore_ascii_case(&bound)) {
        return None;
    } else {
        "Patient reference in request body does not match the token-bound patient"
    };
    Some(outcome(StatusCode::FORBIDDEN, "error", "forbidden", text))
}

#[cfg(test)]
mod tests {
    use super::problem;
    use serde_json::{Value, json};
    use uuid::Uuid;

    /// `FH7.347`: the bound patient, in any place a body names one, and no
    /// other.
    #[test]
    fn a_body_is_about_the_bound_patient_alone() {
        let bound = Uuid::from_u128(0xab);
        let own = json!({ "reference": format!("Patient/{bound}").to_uppercase().replace("PATIENT", "Patient") });
        let far = json!({ "reference": format!("https://emr.example/fhir/Patient/{bound}") });
        let other = json!({ "reference": format!("Patient/{}", Uuid::from_u128(0xcd)) });
        let may = |body: &Value| problem(body.as_object().expect("body"), bound).is_none();
        for member in ["subject", "patient", "beneficiary", "for"] {
            assert!(may(&json!({ member: own })), "{member}");
            assert!(may(&json!({ member: far })), "{member}");
            assert!(!may(&json!({ member: other })), "{member}");
        }
        for member in ["actor", "member", "individual"] {
            assert!(
                may(&json!({ "participant": [{ member: own }] })),
                "{member}"
            );
            assert!(!may(
                &json!({ "participant": [{ member: own }, { member: other }] })
            ));
            assert!(!may(&json!({ "participant": { "0": { member: other } } })));
        }
        assert!(!may(&json!({ "for": own, "subject": other })));
        for unnamed in [
            json!({}),
            json!({ "subject": "Patient" }),
            json!({ "subject": { "reference": bound.to_string() } }),
            json!({ "subject": { "reference": format!("NotPatient/{bound}") } }),
            json!({ "subject": { "reference": "Patient/" } }),
        ] {
            assert!(!may(&unnamed), "{unnamed}");
        }
    }
}
