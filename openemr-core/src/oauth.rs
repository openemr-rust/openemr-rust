//! The OAuth 2 server's scopes (`AC4.157`): the list OpenEMR 8.6.0's
//! `ServerScopeListEntity` builds, in its order.

/// The OpenID Connect scopes (`getOpenIDConnectScopes`).
pub const OPENID_CONNECT: [&str; 15] = [
    "openid",
    "profile",
    "name",
    "address",
    "given_name",
    "family_name",
    "nickname",
    "phone",
    "phone_verified",
    "email",
    "email_verified",
    "offline_access",
    "api:oemr",
    "api:fhir",
    "api:port",
];

/// The SMART scopes (`requiredSmartOnFhirScopes`), before the system
/// ones.
pub const REQUIRED_SMART: [&str; 9] = [
    "openid",
    "fhirUser",
    "online_access",
    "offline_access",
    "launch",
    "launch/patient",
    "api:oemr",
    "api:fhir",
    "api:port",
];

/// The SMART scopes added while system scopes are on.
pub const REQUIRED_SMART_SYSTEM: [&str; 4] = [
    "system/Patient.$export",
    "system/Group.$export",
    "system/*.$bulkdata-status",
    "system/*.$export",
];

/// FHIR resources with SMART 1 read scopes.
pub const FHIR_V1_READ: [&str; 32] = [
    "AllergyIntolerance",
    "Appointment",
    "CarePlan",
    "CareTeam",
    "Condition",
    "Coverage",
    "Device",
    "DiagnosticReport",
    "DocumentReference",
    "Binary",
    "Encounter",
    "Goal",
    "Group",
    "Immunization",
    "Location",
    "Medication",
    "MedicationRequest",
    "Observation",
    "Organization",
    "Patient",
    "Person",
    "Practitioner",
    "PractitionerRole",
    "Procedure",
    "Provenance",
    "Questionnaire",
    "QuestionnaireResponse",
    "RelatedPerson",
    "ServiceRequest",
    "Task",
    "ValueSet",
    "OperationDefinition",
];

/// FHIR resources with SMART 1 write scopes.
pub const FHIR_V1_WRITE: [&str; 25] = [
    "AllergyIntolerance",
    "Appointment",
    "CarePlan",
    "CareTeam",
    "Condition",
    "Coverage",
    "Device",
    "Encounter",
    "Goal",
    "Group",
    "Immunization",
    "Location",
    "Medication",
    "MedicationRequest",
    "Observation",
    "Organization",
    "Patient",
    "Person",
    "Practitioner",
    "PractitionerRole",
    "Questionnaire",
    "QuestionnaireResponse",
    "RelatedPerson",
    "ServiceRequest",
    "Task",
];

/// FHIR resources with SMART 2 `rs` scopes.
pub const FHIR_V2_READ: [&str; 27] = [
    "AllergyIntolerance",
    "CarePlan",
    "CareTeam",
    "Condition",
    "Coverage",
    "Device",
    "DiagnosticReport",
    "DocumentReference",
    "Encounter",
    "Goal",
    "Immunization",
    "Media",
    "MedicationDispense",
    "MedicationRequest",
    "Observation",
    "Organization",
    "Patient",
    "Practitioner",
    "PractitionerRole",
    "Procedure",
    "Provenance",
    "Questionnaire",
    "QuestionnaireResponse",
    "RelatedPerson",
    "ServiceRequest",
    "Specimen",
    "Task",
];

/// FHIR resources with SMART 2 `cud` scopes.
pub const FHIR_V2_WRITE: [&str; 25] = [
    "AllergyIntolerance",
    "CarePlan",
    "CareTeam",
    "Condition",
    "Coverage",
    "Device",
    "DiagnosticReport",
    "DocumentReference",
    "Encounter",
    "Goal",
    "Immunization",
    "MedicationDispense",
    "MedicationRequest",
    "Observation",
    "Organization",
    "Patient",
    "Practitioner",
    "PractitionerRole",
    "Procedure",
    "Provenance",
    "Questionnaire",
    "QuestionnaireResponse",
    "RelatedPerson",
    "ServiceRequest",
    "Task",
];

/// The category constraints offered with `.rs`, by resource.
pub const FHIR_V2_CATEGORIES: [(&str, &[&str]); 3] = [
    (
        "Condition",
        &[
            "category=http://hl7.org/fhir/us/core/CodeSystem/condition-category|health-concern",
            "category=http://terminology.hl7.org/CodeSystem/condition-category|encounter-diagnosis",
            "category=http://terminology.hl7.org/CodeSystem/condition-category|problem-list-item",
        ],
    ),
    (
        "Observation",
        &[
            "category=http://hl7.org/fhir/us/core/CodeSystem/us-core-category|sdoh",
            "category=http://terminology.hl7.org/CodeSystem/observation-category|social-history",
            "category=http://terminology.hl7.org/CodeSystem/observation-category|laboratory",
            "category=http://terminology.hl7.org/CodeSystem/observation-category|survey",
            "category=http://terminology.hl7.org/CodeSystem/observation-category|vital-signs",
        ],
    ),
    (
        "DocumentReference",
        &[
            "category=http://hl7.org/fhir/us/core/CodeSystem/us-core-documentreference-category|clinical-note",
        ],
    ),
];

/// The standard API's SMART 1 scopes (`apiScopes`).
pub const API_V1: [&str; 47] = [
    "patient/patient.read",
    "patient/appointment.read",
    "patient/encounter.read",
    "user/allergy.read",
    "user/allergy.write",
    "user/appointment.read",
    "user/appointment.write",
    "user/dental_issue.read",
    "user/dental_issue.write",
    "user/document.read",
    "user/document.write",
    "user/drug.read",
    "user/employer.read",
    "user/encounter.read",
    "user/encounter.write",
    "user/facility.read",
    "user/facility.write",
    "user/immunization.read",
    "user/insurance.read",
    "user/insurance.write",
    "user/insurance_company.read",
    "user/insurance_company.write",
    "user/insurance_type.read",
    "user/list.read",
    "user/medical_problem.read",
    "user/medical_problem.write",
    "user/medication.read",
    "user/medication.write",
    "user/message.write",
    "user/patient.read",
    "user/patient.write",
    "user/practitioner.read",
    "user/practitioner.write",
    "user/prescription.read",
    "user/prescription.write",
    "user/procedure.read",
    "user/product.read",
    "user/soap_note.read",
    "user/soap_note.write",
    "user/surgery.read",
    "user/surgery.write",
    "user/transaction.read",
    "user/transaction.write",
    "user/user.read",
    "user/version.read",
    "user/vital.read",
    "user/vital.write",
];

/// The standard API's SMART 2 `user/` resources and their letters
/// (`getV2ApiScopes`).
pub const API_V2_USER: [(&str, &str); 28] = [
    ("allergy", "cruds"),
    ("appointment", "cruds"),
    ("background_service", "rs"),
    ("dental_issue", "cruds"),
    ("document", "crs"),
    ("drug", "rs"),
    ("employer", "s"),
    ("encounter", "crus"),
    ("facility", "crus"),
    ("immunization", "rs"),
    ("insurance", "crus"),
    ("insurance_company", "crus"),
    ("insurance_type", "s"),
    ("list", "r"),
    ("medical_problem", "cruds"),
    ("medication", "cruds"),
    ("message", "cud"),
    ("patient", "crus"),
    ("practitioner", "crus"),
    ("prescription", "crds"),
    ("procedure", "rs"),
    ("product", "s"),
    ("soap_note", "crus"),
    ("surgery", "cruds"),
    ("transaction", "cuds"),
    ("user", "rs"),
    ("version", "s"),
    ("vital", "crus"),
];

/// The standard API's SMART 2 operations.
pub const API_V2_OPERATIONS: [&str; 3] = [
    "user/insurance.$swap-insurance",
    "user/insurance.$reopen-charges",
    "user/background_service.$run",
];

/// The standard API's SMART 2 `patient/` resources and their letters.
pub const API_V2_PATIENT: [(&str, &str); 3] =
    [("patient", "s"), ("encounter", "rs"), ("appointment", "rs")];

/// The SMART 1 FHIR scopes (`fhirResourceScopesV1`).
#[must_use]
pub fn fhir_v1(system: bool) -> Vec<String> {
    let mut scopes = Vec::new();
    for resource in FHIR_V1_READ {
        scopes.push(format!("patient/{resource}.read"));
        scopes.push(format!("user/{resource}.read"));
        if system {
            scopes.push(format!("system/{resource}.read"));
        }
    }
    for resource in FHIR_V1_WRITE {
        scopes.push(format!("user/{resource}.write"));
        if system {
            scopes.push(format!("system/{resource}.write"));
        }
    }
    scopes.push("patient/DocumentReference.$docref".to_owned());
    scopes.push("user/DocumentReference.$docref".to_owned());
    if system {
        scopes.push("system/DocumentReference.$docref".to_owned());
    }
    scopes
}

/// The SMART 2 FHIR scopes (`fhirResourceScopesV2`); no patient write
/// resources until `FH7` (`AC4.162`).
#[must_use]
pub fn fhir_v2(system: bool) -> Vec<String> {
    let mut scopes = Vec::new();
    for resource in FHIR_V2_READ {
        scopes.push(format!("patient/{resource}.rs"));
        scopes.push(format!("user/{resource}.rs"));
        if system {
            scopes.push(format!("system/{resource}.rs"));
        }
    }
    for resource in FHIR_V2_WRITE {
        scopes.push(format!("user/{resource}.cud"));
        if system {
            scopes.push(format!("system/{resource}.cud"));
        }
    }
    for (resource, restrictions) in FHIR_V2_CATEGORIES {
        for restriction in restrictions {
            scopes.push(format!("patient/{resource}.rs?{restriction}"));
            scopes.push(format!("user/{resource}.rs?{restriction}"));
            if system {
                scopes.push(format!("system/{resource}.rs?{restriction}"));
            }
        }
    }
    scopes
}

/// The standard API's SMART 2 scopes (`getV2ApiScopes`).
#[must_use]
pub fn api_v2() -> Vec<String> {
    let mut scopes: Vec<String> = API_V2_USER
        .iter()
        .map(|(resource, letters)| format!("user/{resource}.{letters}"))
        .collect();
    scopes.extend(API_V2_OPERATIONS.iter().map(|s| (*s).to_owned()));
    scopes.extend(
        API_V2_PATIENT
            .iter()
            .map(|(resource, letters)| format!("patient/{resource}.{letters}")),
    );
    scopes
}

/// Every scope the server knows (`getAllSupportedScopesList`): the lists in
/// OpenEMR's order, each scope once, at its first place.
#[must_use]
pub fn server_scopes(system: bool) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let required: Vec<&str> = REQUIRED_SMART
        .iter()
        .copied()
        .chain(
            system
                .then_some(REQUIRED_SMART_SYSTEM)
                .into_iter()
                .flatten(),
        )
        .collect();
    let lists = [
        OPENID_CONNECT.iter().map(|s| (*s).to_owned()).collect(),
        required.iter().map(|s| (*s).to_owned()).collect(),
        fhir_v1(system),
        fhir_v2(system),
        API_V1.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
        api_v2(),
    ];
    for list in lists {
        for scope in list {
            if !all.contains(&scope) {
                all.push(scope);
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_scope_appears_once_at_its_first_place() {
        let scopes = server_scopes(false);
        assert_eq!(scopes[0], "openid");
        assert_eq!(scopes[15], "fhirUser", "after the 15 OpenID Connect scopes");
        let mut unique = scopes.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), scopes.len());
    }

    #[test]
    fn system_scopes_appear_only_when_on() {
        assert!(
            !server_scopes(false)
                .iter()
                .any(|s| s.starts_with("system/"))
        );
        let on = server_scopes(true);
        assert!(on.contains(&"system/*.$export".to_owned()));
        assert!(on.contains(&"system/Patient.rs".to_owned()));
    }
}
