//! What the FHIR API says it can do (`fhir:FH7.23`–`FH7.25`): the SMART
//! configuration and the `CapabilityStatement`. Both describe this server as
//! it behaves.

use serde_json::{Value, json};

use crate::oauth::{Settings, discovery_document};

/// The SMART capabilities this server has (`FH7.23`).
const CAPABILITIES: [&str; 14] = [
    "launch-standalone",
    "client-confidential-symmetric",
    "client-confidential-asymmetric",
    "client-public",
    "context-banner",
    "context-style",
    "context-standalone-patient",
    "sso-openid-connect",
    "permission-user",
    "permission-patient",
    "permission-offline",
    "permission-v1",
    "permission-v2",
    "authorize-post",
];

/// The patient search parameters built (`FH7.18`, `FH7.19`), and their types.
const PATIENT_SEARCH: [(&str, &str); 17] = [
    ("_id", "token"),
    ("active", "token"),
    ("generalPractitioner", "reference"),
    ("_lastUpdated", "date"),
    ("address", "string"),
    ("address-city", "string"),
    ("address-postalcode", "string"),
    ("address-state", "string"),
    ("email", "token"),
    ("phone", "token"),
    ("telecom", "token"),
    ("identifier", "token"),
    ("name", "string"),
    ("family", "string"),
    ("given", "string"),
    ("birthdate", "date"),
    ("gender", "token"),
];

/// The parameters of the resources searched by id, patient and date
/// (`FH7.30`, `FH7.87`).
const ENCOUNTER_SEARCH: [(&str, &str); 3] =
    [("_id", "token"), ("patient", "reference"), ("date", "date")];

/// The parameters of the resources searched by id, patient and category
/// (`FH7.38`, `FH7.101`).
const CONDITION_SEARCH: [(&str, &str); 3] = [
    ("_id", "token"),
    ("patient", "reference"),
    ("category", "token"),
];

/// The parameters of the resources searched by id and patient (`FH7.44`,
/// `FH7.50`).
const BY_PATIENT: [(&str, &str); 2] = [("_id", "token"), ("patient", "reference")];

/// The medication request search parameters built (`FH7.55`).
const MEDICATION_SEARCH: [(&str, &str); 4] = [
    ("_id", "token"),
    ("patient", "reference"),
    ("status", "token"),
    ("intent", "token"),
];

/// The vital sign search parameters built (`FH7.61`).
const OBSERVATION_SEARCH: [(&str, &str); 5] = [
    ("_id", "token"),
    ("patient", "reference"),
    ("category", "token"),
    ("code", "token"),
    ("date", "date"),
];

/// The practitioner search parameters built (`FH7.73`).
const PRACTITIONER_SEARCH: [(&str, &str); 5] = [
    ("_id", "token"),
    ("name", "string"),
    ("family", "string"),
    ("given", "string"),
    ("active", "token"),
];

/// The laboratory report search parameters built (`FH7.93`).
const REPORT_SEARCH: [(&str, &str); 4] = [
    ("_id", "token"),
    ("patient", "reference"),
    ("category", "token"),
    ("date", "date"),
];

/// The clinical note document search parameters built (`FH7.132`).
const DOCUMENT_SEARCH: [(&str, &str); 4] = [
    ("_id", "token"),
    ("patient", "reference"),
    ("category", "token"),
    ("date", "date"),
];

/// The care team search parameters built (`FH7.105`).
const TEAM_SEARCH: [(&str, &str); 3] = [
    ("_id", "token"),
    ("patient", "reference"),
    ("status", "token"),
];

const PROFILE: &str = "http://hl7.org/fhir/us/core/StructureDefinition/us-core-patient";

/// `GET /fhir/.well-known/smart-configuration` (`FH7.23`): what the sign-in
/// discovery document says, with SMART's capabilities.
#[must_use]
pub fn smart_configuration(settings: &Settings) -> Value {
    let discovery = discovery_document(settings);
    let mut out = json!({
        "capabilities": CAPABILITIES,
        "token_endpoint_auth_methods_supported":
            ["client_secret_basic", "client_secret_post", "private_key_jwt"],
    });
    for member in [
        "issuer",
        "jwks_uri",
        "authorization_endpoint",
        "token_endpoint",
        "introspection_endpoint",
        "scopes_supported",
        "response_types_supported",
        "code_challenge_methods_supported",
        "grant_types_supported",
    ] {
        out[member] = discovery[member].clone();
    }
    out
}

/// A resource read and searched by the parameters `search`.
fn served(kind: &str, search: &[(&str, &str)]) -> Value {
    let search: Vec<Value> = search
        .iter()
        .map(|(name, kind)| json!({ "name": name, "type": kind }))
        .collect();
    json!({
        "type": kind,
        "profile": format!("http://hl7.org/fhir/StructureDefinition/{kind}"),
        "interaction": [{ "code": "read" }, { "code": "search-type" }],
        "searchParam": search,
    })
}

/// The search parameters of `Task` (`FH7.184`).
const TASK_SEARCH: [(&str, &str); 9] = [
    ("_id", "token"),
    ("patient", "reference"),
    ("subject", "reference"),
    ("status", "token"),
    ("code", "token"),
    ("focus", "reference"),
    ("owner", "reference"),
    ("requester", "reference"),
    ("part-of", "reference"),
];

/// The resources after those of the first FHIR releases: directory entries,
/// definitions and the like.
fn later_resources() -> Vec<Value> {
    vec![
        served("Provenance", &[("_id", "token")]),
        served("Medication", &[("_id", "token")]),
        served("MedicationDispense", &BY_PATIENT),
        served("Group", &BY_PATIENT),
        served("Task", &TASK_SEARCH),
        served(
            "QuestionnaireResponse",
            &[
                ("_id", "token"),
                ("patient", "reference"),
                ("questionnaire", "reference"),
            ],
        ),
        served("ValueSet", &[("_id", "token")]),
        served(
            "Questionnaire",
            &[
                ("_id", "token"),
                ("title", "string"),
                ("questionnaire-code", "token"),
            ],
        ),
        served(
            "Media",
            &[
                ("_id", "token"),
                ("patient", "reference"),
                ("content-type", "string"),
                ("title", "string"),
            ],
        ),
        served(
            "Person",
            &[
                ("_id", "token"),
                ("name", "string"),
                ("family", "string"),
                ("given", "string"),
                ("active", "token"),
            ],
        ),
        served(
            "PractitionerRole",
            &[
                ("_id", "token"),
                ("practitioner", "reference"),
                ("specialty", "token"),
            ],
        ),
    ]
}

/// `GET /fhir/metadata` (`FH7.24`) for the FHIR base `base`, dated `date`.
#[must_use]
pub fn capability_statement(base: &str, date: &str) -> Value {
    let capabilities: Vec<Value> = CAPABILITIES
        .iter()
        .map(|code| {
            json!({
                "url": "http://fhir-registry.smarthealthit.org/StructureDefinition/capabilities",
                "valueCode": code,
            })
        })
        .collect();
    let mut patient = served("Patient", &PATIENT_SEARCH);
    patient["supportedProfile"] = json!([
        PROFILE,
        format!("{PROFILE}|3.1.1"),
        format!("{PROFILE}|8.0.0")
    ]);
    let resources = [
        patient,
        served("Encounter", &ENCOUNTER_SEARCH),
        served("Condition", &CONDITION_SEARCH),
        served("AllergyIntolerance", &BY_PATIENT),
        served("Immunization", &BY_PATIENT),
        served("MedicationRequest", &MEDICATION_SEARCH),
        served("Observation", &OBSERVATION_SEARCH),
        served("Practitioner", &PRACTITIONER_SEARCH),
        served("Organization", &[("_id", "token"), ("name", "string")]),
        served("Location", &[("_id", "token"), ("name", "string")]),
        served("Procedure", &ENCOUNTER_SEARCH),
        served("DiagnosticReport", &REPORT_SEARCH),
        served("Goal", &BY_PATIENT),
        served("CarePlan", &CONDITION_SEARCH),
        served("CareTeam", &TEAM_SEARCH),
        served("RelatedPerson", &BY_PATIENT),
        served("Device", &BY_PATIENT),
        served("Specimen", &BY_PATIENT),
        served("ServiceRequest", &BY_PATIENT),
        served("DocumentReference", &DOCUMENT_SEARCH),
        served("Coverage", &BY_PATIENT),
        served("Appointment", &ENCOUNTER_SEARCH),
    ]
    .into_iter()
    .chain(later_resources())
    .collect::<Vec<Value>>();
    json!({
        "resourceType": "CapabilityStatement",
        "status": "draft",
        "experimental": true,
        "date": date,
        "kind": "instance",
        "software": { "name": "openemr-rust" },
        "implementation": { "description": "openemr-rust FHIR API", "url": base },
        "fhirVersion": "4.0.1",
        "format": ["application/json"],
        "rest": [{
            "mode": "server",
            "security": {
                "extension": capabilities,
                "service": [{
                    "coding": [{
                        "system": "http://terminology.hl7.org/CodeSystem/restful-security-service",
                        "code": "SMART-on-FHIR",
                        "display": "SMART-on-FHIR",
                    }],
                    "text": "OAuth2 using SMART-on-FHIR profile (see http://docs.smarthealthit.org)",
                }],
            },
            "resource": resources,
        }],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fhir_search::{Refused, search};

    #[test]
    fn every_search_parameter_named_is_built() {
        for (name, kind) in PATIENT_SEARCH {
            let value = match (name, kind) {
                (_, "date") => "1980",
                ("active", _) => "true",
                _ => "x",
            };
            let found = search(&[(name.to_owned(), value.to_owned())]);
            let built = found.is_ok_and(|s| {
                // A parameter it does not know would find no one.
                s.criteria.len() == 1 && !format!("{:?}", s.criteria).contains("Uuid([])")
            });
            assert!(built || name == "_id", "FH7.25: {name}");
        }
        assert_eq!(
            search(&[("active:missing".to_owned(), "true".to_owned())]),
            Err(Refused::NotBuilt)
        );
    }

    #[test]
    fn nothing_unbuilt_is_claimed() {
        let settings = Settings {
            site_address: "https://emr.example".to_owned(),
            apis_on: true,
            password_grant: false,
            system_scopes: false,
        };
        let smart = smart_configuration(&settings);
        assert_eq!(smart["issuer"], "https://emr.example/oauth2/default");
        let claimed = smart["capabilities"].to_string();
        for not_yet in ["launch-ehr", "context-ehr"] {
            assert!(!claimed.contains(not_yet), "{not_yet}");
        }
        let statement = capability_statement("https://emr.example/apis/default/fhir", "2026-12-07");
        assert!(statement.get("instantiates").is_none());
        let resources = statement["rest"][0]["resource"]
            .as_array()
            .expect("resources");
        assert_eq!(resources.len(), 33);
        assert_eq!(resources[0]["type"], "Patient");
    }
}
