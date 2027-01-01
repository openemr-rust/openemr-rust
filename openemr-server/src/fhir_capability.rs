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

/// Every resource but `Patient`, in the order the statement names them, with
/// the search parameters built for it (`FH7.25`): those of its section and
/// `_lastUpdated` where `FH7.313`–`FH7.317` take it.
const SEARCHES: [(&str, &[(&str, &str)]); 32] = [
    (
        "Encounter",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("date", "date"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "Condition",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("category", "token"),
            ("code", "token"),
            ("clinical-status", "token"),
            ("verification-status", "token"),
            ("onset-date", "date"),
            ("encounter", "reference"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "AllergyIntolerance",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "Immunization",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "MedicationRequest",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("intent", "token"),
            ("status", "token"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "Observation",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("category", "token"),
            ("code", "token"),
            ("date", "date"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "Practitioner",
        &[
            ("_id", "token"),
            ("active", "token"),
            ("family", "string"),
            ("given", "string"),
            ("name", "string"),
            ("email", "token"),
            ("phone", "token"),
            ("telecom", "token"),
            ("address", "string"),
            ("address-city", "string"),
            ("address-postalcode", "string"),
            ("address-state", "string"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "Organization",
        &[
            ("_id", "token"),
            ("name", "string"),
            ("email", "token"),
            ("phone", "token"),
            ("telecom", "token"),
            ("address", "string"),
            ("address-city", "string"),
            ("address-postalcode", "string"),
            ("address-state", "string"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "Location",
        &[
            ("_id", "token"),
            ("name", "string"),
            ("address", "string"),
            ("address-city", "string"),
            ("address-postalcode", "string"),
            ("address-state", "string"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "Procedure",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("date", "date"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "DiagnosticReport",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("date", "date"),
            ("category", "token"),
            ("_lastUpdated", "date"),
            ("code", "token"),
        ],
    ),
    (
        "Goal",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("_lastUpdated", "date"),
            ("target-date", "date"),
            ("description", "token"),
            ("lifecycle-status", "token"),
        ],
    ),
    (
        "CarePlan",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("category", "token"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "CareTeam",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("status", "token"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "RelatedPerson",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "Device",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "Specimen",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("identifier", "token"),
            ("accession", "token"),
            ("type", "token"),
            ("collected", "date"),
            ("status", "token"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "ServiceRequest",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("category", "token"),
            ("code", "token"),
            ("authored", "date"),
            ("status", "token"),
            ("intent", "token"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "DocumentReference",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("date", "date"),
            ("category", "token"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "Coverage",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("payor", "token"),
            ("type", "token"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "Appointment",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("date", "date"),
            ("_lastUpdated", "date"),
        ],
    ),
    ("Provenance", &[("_id", "token")]),
    ("Medication", &[("_id", "token"), ("_lastUpdated", "date")]),
    (
        "MedicationDispense",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "Group",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "Task",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("subject", "reference"),
            ("status", "token"),
            ("code", "token"),
            ("focus", "reference"),
            ("owner", "reference"),
            ("requester", "reference"),
            ("part-of", "reference"),
            ("_lastUpdated", "date"),
            ("authored-on", "date"),
        ],
    ),
    (
        "QuestionnaireResponse",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("questionnaire", "reference"),
            ("authored", "date"),
        ],
    ),
    ("ValueSet", &[("_id", "token"), ("_lastUpdated", "date")]),
    (
        "Questionnaire",
        &[
            ("_id", "token"),
            ("title", "string"),
            ("questionnaire-code", "token"),
        ],
    ),
    (
        "Media",
        &[
            ("_id", "token"),
            ("patient", "reference"),
            ("content-type", "string"),
            ("title", "string"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "Person",
        &[
            ("_id", "token"),
            ("active", "token"),
            ("family", "string"),
            ("given", "string"),
            ("name", "string"),
            ("email", "token"),
            ("phone", "token"),
            ("telecom", "token"),
            ("address", "string"),
            ("address-city", "string"),
            ("address-postalcode", "string"),
            ("address-state", "string"),
            ("_lastUpdated", "date"),
        ],
    ),
    (
        "PractitionerRole",
        &[
            ("_id", "token"),
            ("specialty", "token"),
            ("practitioner", "reference"),
            ("_lastUpdated", "date"),
        ],
    ),
];

const PROFILE: &str = "http://hl7.org/fhir/us/core/StructureDefinition/us-core-patient";

/// `GET /fhir/.well-known/smart-configuration` (`FH7.23`): what the sign-in
/// discovery document says, with SMART's capabilities.
#[must_use]
pub fn smart_configuration(settings: &Settings) -> Value {
    let discovery = discovery_document(settings);
    let mut out = json!({
        "capabilities": CAPABILITIES,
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
        "token_endpoint_auth_methods_supported",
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
    let route = format!("/fhir/{kind}");
    let interactions = [
        ("read", true),
        ("search-type", true),
        ("create", crate::fhir::writes_built(&route)),
        (
            "update",
            crate::fhir::writes_built(&format!("{route}/:uuid")),
        ),
    ];
    let interactions: Vec<Value> = interactions
        .iter()
        .filter(|(_, built)| *built)
        .map(|(code, _)| json!({ "code": code }))
        .collect();
    json!({
        "type": kind,
        "profile": format!("http://hl7.org/fhir/StructureDefinition/{kind}"),
        "interaction": interactions,
        "searchParam": search,
    })
}

/// The Bulk Data specification's canonical address.
const BULK: &str = "http://hl7.org/fhir/uv/bulkdata";

/// The export operation `definition` of the Bulk Data specification.
fn export_operation(definition: &str) -> Value {
    json!([{
        "name": "export",
        "definition": format!("{BULK}/OperationDefinition/{definition}"),
    }])
}

/// The operations defined here (`FH7.199`), which exist while bulk data is
/// on: that of a job's status.
#[must_use]
pub fn operation_definitions(bulk: bool) -> Vec<Value> {
    if !bulk {
        return Vec::new();
    }
    vec![json!({
        "resourceType": "OperationDefinition",
        "id": "bulkdata-status",
        "name": "BulkdataStatus",
        "status": "active",
        "kind": "operation",
        "code": "bulkdata-status",
        "system": true,
        "type": false,
        "instance": false,
        "parameter": [{
            "name": "job",
            "use": "in",
            "min": 1,
            "max": "1",
            "type": "string",
        }],
    })]
}

/// `GET /fhir/metadata` (`FH7.24`) for the FHIR base `base`, dated `date`;
/// `bulk` says whether bulk data is on (`FH7.332`).
#[must_use]
pub fn capability_statement(base: &str, date: &str, bulk: bool) -> Value {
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
    let mut resources: Vec<Value> = std::iter::once(patient)
        .chain(SEARCHES.iter().map(|(kind, search)| served(kind, search)))
        .collect();
    if bulk {
        for (kind, definition) in [("Patient", "patient-export"), ("Group", "group-export")] {
            if let Some(resource) = resources.iter_mut().find(|r| r["type"] == kind) {
                resource["operation"] = export_operation(definition);
            }
        }
    }
    let mut statement = json!({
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
    });
    if bulk {
        statement["instantiates"] = json!([format!("{BULK}/CapabilityStatement/bulk-data")]);
        statement["rest"][0]["operation"] = export_operation("export");
    }
    statement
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
            search(&[("email:x".to_owned(), "a".to_owned())]),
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
        let statement =
            capability_statement("https://emr.example/apis/default/fhir", "2026-12-07", false);
        assert!(statement.get("instantiates").is_none());
        assert!(!statement.to_string().contains("export"), "FH7.332");
        assert_eq!(operation_definitions(false), Vec::<Value>::new());
        let with_bulk = capability_statement("https://emr.example", "2026-12-07", true);
        assert_eq!(with_bulk["rest"][0]["operation"][0]["name"], "export");
        let exporting = with_bulk["rest"][0]["resource"].as_array().expect("some");
        let exporting = exporting.iter().filter(|r| r.get("operation").is_some());
        assert_eq!(exporting.count(), 2, "Patient and Group");
        let resources = statement["rest"][0]["resource"]
            .as_array()
            .expect("resources");
        assert_eq!(resources.len(), 33);
        assert_eq!(resources[0]["type"], "Patient");
        let does = |kind: &str| {
            let found = resources.iter().find(|r| r["type"] == kind);
            found.expect(kind)["interaction"].to_string()
        };
        assert!(does("Patient").contains("create") && does("Patient").contains("update"));
        assert!(!does("AllergyIntolerance").contains("update"));
        assert!(!does("Location").contains("create"));
    }
}
