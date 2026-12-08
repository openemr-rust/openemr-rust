//! The FHIR API's gate (`fhir:FH7.6`–`FH7.11`): the checks every request
//! passes, as OpenEMR's dispatcher makes them, and the writes it does not
//! implement. No resource is read or written yet.

use axa::AppContext;
use axa::middleware::body_limit;
use axa::routes::Routes;
use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use axum::routing::any;
use openemr_core::scope::{ConstraintValue, Groups, Scope};
use openemr_db::login::{global, php_bool};
use serde_json::json;
use sqlx::PgConnection;

use crate::api::{self, Caller, failure, server_error};
use crate::api_log::{self, Asked, Who};
use crate::auth::{Peer, client_of};
use crate::fhir_encounter::{self, Asking};
use crate::oauth::{Keys, SITE, Settings};
use crate::{
    fhir_allergy, fhir_capability, fhir_care_plan, fhir_condition, fhir_context, fhir_goal,
    fhir_immunization, fhir_location, fhir_medication_request, fhir_observation, fhir_organization,
    fhir_patient, fhir_practitioner, fhir_procedure, fhir_report, fhir_search,
};

/// The routes of `FH7.1`: method, path, and the access checks of `FH7.2`,
/// joined by `;`.
const ROUTES: [(&str, &str, &str); 136] = [
    ("GET", "/fhir/AllergyIntolerance", "patients/med"),
    ("GET", "/fhir/AllergyIntolerance/:uuid", "patients/med"),
    (
        "POST",
        "/fhir/AllergyIntolerance",
        "patients/med/write,addonly;patients/med",
    ),
    (
        "PUT",
        "/fhir/AllergyIntolerance/:uuid",
        "patients/med/write;patients/med",
    ),
    (
        "POST",
        "/fhir/Appointment",
        "patients/appt/write,addonly;patients/appt",
    ),
    ("GET", "/fhir/Appointment", "patients/appt"),
    ("GET", "/fhir/Appointment/:uuid", "patients/appt"),
    ("GET", "/fhir/CarePlan", "patients/med"),
    ("GET", "/fhir/CarePlan/:uuid", "patients/med"),
    (
        "POST",
        "/fhir/CarePlan",
        "patients/med/write,addonly;patients/med",
    ),
    (
        "PUT",
        "/fhir/CarePlan/:uuid",
        "patients/med/write;patients/med",
    ),
    ("GET", "/fhir/CareTeam", "patients/med"),
    ("GET", "/fhir/CareTeam/:uuid", "patients/med"),
    (
        "POST",
        "/fhir/CareTeam",
        "patients/demo/write,addonly;patients/demo",
    ),
    (
        "PUT",
        "/fhir/CareTeam/:uuid",
        "patients/demo/write;patients/demo",
    ),
    ("GET", "/fhir/Condition", "patients/med"),
    ("GET", "/fhir/Condition/:uuid", "patients/med"),
    (
        "POST",
        "/fhir/Condition",
        "patients/med/write,addonly;patients/med",
    ),
    (
        "PUT",
        "/fhir/Condition/:uuid",
        "patients/med/write;patients/med",
    ),
    ("GET", "/fhir/Coverage", "admin/super"),
    ("GET", "/fhir/Coverage/:uuid", "admin/super"),
    ("POST", "/fhir/Coverage", "admin/super"),
    ("PUT", "/fhir/Coverage/:uuid", "admin/super"),
    ("GET", "/fhir/Device", "admin/super"),
    ("GET", "/fhir/Device/:uuid", "admin/super"),
    ("POST", "/fhir/Device", "admin/super"),
    ("PUT", "/fhir/Device/:uuid", "admin/super"),
    ("GET", "/fhir/DiagnosticReport", "patients/med"),
    ("GET", "/fhir/DiagnosticReport/:uuid", "patients/med"),
    ("GET", "/fhir/DocumentReference", "admin/super"),
    ("POST", "/fhir/DocumentReference/$docref", "admin/super"),
    ("GET", "/fhir/DocumentReference/:uuid", "admin/super"),
    ("GET", "/fhir/Binary/:id", "admin/users"),
    ("GET", "/fhir/Encounter", "encounters/auth_a"),
    ("GET", "/fhir/Encounter/:uuid", "admin/super"),
    (
        "POST",
        "/fhir/Encounter",
        "encounters/auth_a/write,addonly;encounters/auth_a",
    ),
    (
        "PUT",
        "/fhir/Encounter/:uuid",
        "encounters/auth_a/write;encounters/auth_a",
    ),
    ("GET", "/fhir/Goal", "admin/super"),
    ("GET", "/fhir/Goal/:uuid", "admin/super"),
    ("POST", "/fhir/Goal", "admin/super"),
    ("PUT", "/fhir/Goal/:uuid", "admin/super"),
    ("GET", "/fhir/Group", "admin/users"),
    ("GET", "/fhir/Group/:uuid", "admin/users"),
    ("GET", "/fhir/Group/:id/$export", "admin/users"),
    ("POST", "/fhir/Group", ""),
    ("PUT", "/fhir/Group/:uuid", ""),
    ("GET", "/fhir/Immunization", "patients/med"),
    ("GET", "/fhir/Immunization/:uuid", "patients/med"),
    (
        "POST",
        "/fhir/Immunization",
        "patients/med/write,addonly;patients/med",
    ),
    (
        "PUT",
        "/fhir/Immunization/:uuid",
        "patients/med/write;patients/med",
    ),
    ("GET", "/fhir/Location", ""),
    ("GET", "/fhir/Location/:uuid", ""),
    ("POST", "/fhir/Location", ""),
    ("PUT", "/fhir/Location/:uuid", ""),
    ("GET", "/fhir/Media", "patients/demo"),
    ("GET", "/fhir/Media/:uuid", "patients/demo"),
    ("GET", "/fhir/Medication", "patients/med"),
    ("GET", "/fhir/Medication/:uuid", "patients/med"),
    (
        "POST",
        "/fhir/Medication",
        "admin/drugs/write,addonly;admin/drugs",
    ),
    (
        "PUT",
        "/fhir/Medication/:uuid",
        "admin/drugs/write;admin/drugs",
    ),
    ("GET", "/fhir/MedicationDispense", "patients/med"),
    ("GET", "/fhir/MedicationDispense/:uuid", "patients/med"),
    ("GET", "/fhir/MedicationRequest", "patients/med"),
    ("GET", "/fhir/MedicationRequest/:uuid", "patients/med"),
    (
        "POST",
        "/fhir/MedicationRequest",
        "patients/rx/write,addonly;patients/rx",
    ),
    (
        "PUT",
        "/fhir/MedicationRequest/:uuid",
        "patients/rx/write;patients/rx",
    ),
    ("GET", "/fhir/Observation", "patients/med"),
    ("GET", "/fhir/Observation/:uuid", "patients/med"),
    (
        "POST",
        "/fhir/Observation",
        "encounters/notes/write,addonly;encounters/notes",
    ),
    (
        "PUT",
        "/fhir/Observation/:uuid",
        "encounters/notes/write;encounters/notes",
    ),
    ("GET", "/fhir/Organization", "admin/users"),
    ("GET", "/fhir/Organization/:uuid", "admin/users"),
    ("GET", "/fhir/Specimen", "admin/super"),
    ("GET", "/fhir/Specimen/:uuid", "admin/super"),
    ("POST", "/fhir/Organization", "admin/super"),
    ("PUT", "/fhir/Organization/:uuid", "admin/super"),
    ("POST", "/fhir/Patient", "patients/demo/write,addonly"),
    ("PUT", "/fhir/Patient/:uuid", "patients/demo/write"),
    ("GET", "/fhir/Patient", "patients/demo"),
    ("GET", "/fhir/Patient/$export", "admin/users"),
    ("GET", "/fhir/Patient/:uuid", "patients/demo"),
    ("GET", "/fhir/Person", "admin/users"),
    ("GET", "/fhir/Person/:uuid", "admin/users"),
    (
        "POST",
        "/fhir/Person",
        "admin/users/write,addonly;admin/users",
    ),
    ("PUT", "/fhir/Person/:uuid", "admin/users/write;admin/users"),
    ("GET", "/fhir/Practitioner", "admin/users"),
    ("GET", "/fhir/Practitioner/:uuid", "admin/users"),
    ("POST", "/fhir/Practitioner", "admin/users/write,addonly"),
    ("PUT", "/fhir/Practitioner/:uuid", "admin/users/write"),
    ("GET", "/fhir/PractitionerRole", "admin/users"),
    ("GET", "/fhir/PractitionerRole/:uuid", "admin/users"),
    (
        "POST",
        "/fhir/PractitionerRole",
        "admin/users/write,addonly;admin/users",
    ),
    (
        "PUT",
        "/fhir/PractitionerRole/:uuid",
        "admin/users/write;admin/users",
    ),
    ("GET", "/fhir/Procedure", "patients/med"),
    ("GET", "/fhir/RelatedPerson", "patients/demo"),
    ("GET", "/fhir/RelatedPerson/:uuid", "patients/demo"),
    (
        "POST",
        "/fhir/RelatedPerson",
        "patients/demo/write,addonly;patients/demo",
    ),
    (
        "PUT",
        "/fhir/RelatedPerson/:uuid",
        "patients/demo/write;patients/demo",
    ),
    ("GET", "/fhir/ServiceRequest", "patients/med"),
    ("GET", "/fhir/ServiceRequest/:uuid", "patients/med"),
    (
        "POST",
        "/fhir/ServiceRequest",
        "patients/med/write,addonly;patients/med",
    ),
    (
        "PUT",
        "/fhir/ServiceRequest/:uuid",
        "patients/med/write;patients/med",
    ),
    ("GET", "/fhir/Task", "patients/med"),
    ("GET", "/fhir/Task/:uuid", "patients/med"),
    (
        "POST",
        "/fhir/Task",
        "patients/med/write,addonly;patients/med",
    ),
    ("PUT", "/fhir/Task/:uuid", "patients/med/write;patients/med"),
    ("GET", "/fhir/Procedure/:uuid", "patients/med"),
    ("GET", "/fhir/Provenance/:uuid", "admin/super"),
    ("POST", "/fhir/DiagnosticReport", ""),
    ("PUT", "/fhir/DiagnosticReport/:uuid", ""),
    ("POST", "/fhir/DocumentReference", ""),
    ("PUT", "/fhir/DocumentReference/:uuid", ""),
    ("POST", "/fhir/MedicationDispense", ""),
    ("PUT", "/fhir/MedicationDispense/:uuid", ""),
    ("POST", "/fhir/Procedure", ""),
    ("PUT", "/fhir/Procedure/:uuid", ""),
    ("POST", "/fhir/Provenance", ""),
    ("PUT", "/fhir/Provenance/:uuid", ""),
    ("GET", "/fhir/Provenance", "admin/super"),
    ("GET", "/fhir/Questionnaire", ""),
    ("GET", "/fhir/Questionnaire/:uuid", ""),
    ("POST", "/fhir/Questionnaire", "admin/super"),
    ("PUT", "/fhir/Questionnaire/:uuid", "admin/super"),
    ("GET", "/fhir/QuestionnaireResponse", "patients/med"),
    ("GET", "/fhir/QuestionnaireResponse/:uuid", "patients/med"),
    (
        "POST",
        "/fhir/QuestionnaireResponse",
        "patients/med/write,addonly;patients/med",
    ),
    (
        "PUT",
        "/fhir/QuestionnaireResponse/:uuid",
        "patients/med/write;patients/med",
    ),
    ("GET", "/fhir/ValueSet", "admin/super"),
    ("GET", "/fhir/ValueSet/:uuid", "admin/super"),
    ("GET", "/fhir/metadata", ""),
    ("GET", "/fhir/.well-known/smart-configuration", ""),
    ("GET", "/fhir/OperationDefinition", ""),
    ("GET", "/fhir/OperationDefinition/:operation", ""),
    ("GET", "/fhir/$export", "admin/users"),
    ("GET", "/fhir/$bulkdata-status", "admin/users"),
    ("DELETE", "/fhir/$bulkdata-status", "admin/users/write"),
];

/// The writes OpenEMR does not implement (`FH7.4`): the route's number in
/// the table, and its reason.
const NOT_SUPPORTED: [(usize, &str); 14] = [
    (
        45,
        "FHIR Group is a computed aggregation in OpenEMR (e.g. patients-by-provider); it has no persistent storage and cannot be written directly.",
    ),
    (
        46,
        "FHIR Group is a computed aggregation in OpenEMR (e.g. patients-by-provider); it has no persistent storage and cannot be written directly.",
    ),
    (
        53,
        "FHIR Location is a virtual projection over patient_data/users/facility in OpenEMR; writes are not supported. Create the underlying Patient, Practitioner, or Organization instead.",
    ),
    (
        54,
        "FHIR Location is a virtual projection over patient_data/users/facility in OpenEMR; writes are not supported. Update the underlying Patient, Practitioner, or Organization instead.",
    ),
    (
        109,
        "FHIR DiagnosticReport writes are not yet supported. The OpenEMR read path federates Laboratory and ClinicalNotes sub-services; writing requires choosing a target sub-service per request (typically via category code) which is being designed in a follow-up PR.",
    ),
    (
        110,
        "FHIR DiagnosticReport writes are not yet supported. See POST /fhir/DiagnosticReport for the rationale.",
    ),
    (
        111,
        "FHIR DocumentReference writes are not yet supported. The OpenEMR read path federates three sub-services (clinical notes, patient documents, advance care directives); writing requires routing per sub-service which is being designed in a follow-up PR. The existing $docref operation remains available.",
    ),
    (
        112,
        "FHIR DocumentReference writes are not yet supported. See POST /fhir/DocumentReference for the rationale.",
    ),
    (
        113,
        "FHIR MedicationDispense writes are not yet supported. Pharmacy dispensary persistence in OpenEMR varies by deployment (drug_inventory, pharmacy module, external dispensary integrations); writing needs a per-deployment design that is being scoped in a follow-up PR.",
    ),
    (
        114,
        "FHIR MedicationDispense writes are not yet supported. See POST /fhir/MedicationDispense for the rationale.",
    ),
    (
        115,
        "FHIR Procedure writes are not yet supported. The OpenEMR read path federates clinical procedures (procedure_order/procedure_order_code) with surgery procedures; writing overlaps with ServiceRequest writes already provided. Use POST /fhir/ServiceRequest with intent=order for procedure orders; standalone Procedure writes are being designed in a follow-up PR.",
    ),
    (
        116,
        "FHIR Procedure writes are not yet supported. See POST /fhir/Procedure for the rationale.",
    ),
    (
        117,
        "FHIR Provenance is a derived audit-trail resource; it is synthesized from other domain resources and cannot be written directly.",
    ),
    (
        118,
        "FHIR Provenance is a derived audit-trail resource; it is synthesized from other domain resources and cannot be written directly.",
    ),
];

/// The routes of the FHIR API.
#[must_use]
pub fn routes() -> Routes {
    Routes::new().prefix("/apis").add(
        "/{site}/fhir/{*rest}",
        body_limit(any(dispatch), api::BODY_LIMIT),
    )
}

/// Whether `path` needs no token (`FH7.7`).
fn public(path: &str) -> bool {
    path == "/fhir/metadata"
        || path == "/fhir/.well-known/smart-configuration"
        || path
            .strip_prefix("/fhir/OperationDefinition")
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The first route matching `method` and `path` (`FH7.9`): its number from 0
/// and its path parameters.
fn resolve<'p>(method: &str, path: &'p str) -> Option<(usize, Vec<&'p str>)> {
    ROUTES
        .iter()
        .enumerate()
        .find_map(|(index, (m, pattern, _))| {
            if *m != method {
                return None;
            }
            api::matches(pattern, path).map(|params| (index, params))
        })
}

/// The scope a route needs in `context`, and its resource (`FH7.10`).
fn needed(pattern: &str, context: &str, method: &str) -> (String, Option<Scope>) {
    let mut parts: Vec<&str> = pattern.split('/').collect();
    let mut operation = None;
    if parts.last().is_some_and(|p| p.contains('$')) {
        operation = parts.pop();
    }
    let instance = parts.last().is_some_and(|p| p.starts_with(':'));
    let resource = parts.get(2).copied().unwrap_or("*").to_owned();
    let permission = operation.unwrap_or(match method {
        "GET" if instance => "r",
        "GET" => "s",
        "POST" => "c",
        "PUT" | "PATCH" => "u",
        _ => "d",
    });
    let scope = Scope::parse(&format!("{context}/{resource}.{permission}")).ok();
    (resource, scope)
}

/// The categories every scope holding `needed` limits it to (`FH7.43`);
/// `None` when one holds it without a limit. A scope limited by anything
/// else gives no category.
fn limited_to(scopes: &[String], needed: &Scope) -> Option<Vec<String>> {
    let mut categories = Vec::new();
    for held in scopes.iter().filter_map(|s| Scope::parse(s).ok()) {
        if held.lookup_key() != needed.lookup_key() || !held.contains(needed) {
            continue;
        }
        if held.constraints().is_empty() {
            return None;
        }
        if held.constraints().keys().any(|name| name != "category") {
            continue;
        }
        match held.constraints().get("category") {
            Some(ConstraintValue::One(one)) => categories.push(one.clone()),
            Some(ConstraintValue::List(list)) => categories.extend(list.iter().cloned()),
            _ => {}
        }
    }
    Some(categories)
}

/// The context of the user's scopes, `patient` for a request in a patient's
/// context (`FH7.10`).
fn context(caller: &Caller, resource: &str) -> &'static str {
    match caller.role {
        "patient" => "patient",
        _ if api::patient_only(&caller.scopes, resource) => "patient",
        "system" => "system",
        _ => "user",
    }
}

/// A write OpenEMR does not implement (`FH7.4`).
fn not_supported(reason: &str) -> Response {
    let outcome = json!({
        "resourceType": "OperationOutcome",
        "issue": [{
            "severity": "error",
            "code": "not-supported",
            "details": { "text": reason },
        }],
    });
    (StatusCode::METHOD_NOT_ALLOWED, Json(outcome)).into_response()
}

fn not_implemented() -> Response {
    failure(StatusCode::NOT_IMPLEMENTED, "Not implemented", 0)
}

/// The answer to an accepted caller, and the resource the audit event names.
async fn answer(
    ctx: &AppContext,
    caller: &Caller,
    method: &str,
    path: &str,
    query: Option<&str>,
) -> (String, Response) {
    let Some((index, params)) = resolve(method, path) else {
        let missing = failure(StatusCode::NOT_FOUND, "Route not found", 0);
        return (String::new(), missing);
    };
    let (_, pattern, acl) = ROUTES[index];
    let resource = pattern.split('/').nth(2).unwrap_or_default();
    let context = context(caller, resource);
    let (resource, scope) = needed(pattern, context, method);
    let held =
        scope.filter(|scope| Groups::new(caller.scopes.iter().map(String::as_str)).contains(scope));
    // A limit to categories is kept where it can be, else refused (`FH7.43`).
    let only = held.as_ref().and_then(|s| limited_to(&caller.scopes, s));
    if held.is_none()
        || (only.is_some() && !["Condition", "Observation"].contains(&resource.as_str()))
    {
        let refused = failure(StatusCode::UNAUTHORIZED, "Unauthorized", 0);
        return (String::new(), refused);
    }
    let Ok(mut conn) = ctx.db.acquire().await else {
        return (resource, server_error());
    };
    let route = (method, pattern);
    let answered = if context == "patient" {
        for_patient(&mut conn, caller, route, &params, query, only.as_deref()).await
    } else {
        let route = (index, acl, route);
        for_staff(&mut conn, caller, route, &params, query, only.as_deref()).await
    };
    (resource, answered)
}

/// The answer in a patient's context (`FH7.27`, `FH7.28`): no ACL check, and
/// only the token's patient.
async fn for_patient(
    conn: &mut PgConnection,
    caller: &Caller,
    route: (&str, &str),
    params: &[&str],
    query: Option<&str>,
    only: Option<&[String]>,
) -> Response {
    let bound = match fhir_context::patient(conn, caller).await {
        Ok(Some(bound)) => bound,
        Ok(None) => return failure(StatusCode::UNAUTHORIZED, "Unauthorized", 0),
        Err(_) => return server_error(),
    };
    let answered = match route {
        ("GET", "/fhir/Patient/:uuid") => {
            if !params[0].eq_ignore_ascii_case(&bound.to_string()) {
                return failure(StatusCode::FORBIDDEN, "patient id invalid", 0);
            }
            fhir_patient::one(conn, params[0]).await
        }
        ("GET", "/fhir/Patient") => fhir_search::list(conn, SITE, query, Some(bound)).await,
        ("GET", "/fhir/CarePlan/:uuid") => {
            fhir_care_plan::one(conn, params[0], Asking::Patient(bound)).await
        }
        ("GET", "/fhir/CarePlan") => {
            let asking = Asking::Patient(bound);
            fhir_care_plan::list(conn, SITE, query, asking).await
        }
        ("GET", "/fhir/Goal/:uuid") => {
            fhir_goal::one(conn, params[0], Asking::Patient(bound)).await
        }
        ("GET", "/fhir/Goal") => {
            let asking = Asking::Patient(bound);
            fhir_goal::list(conn, SITE, query, asking).await
        }
        ("GET", "/fhir/DiagnosticReport/:uuid") => {
            fhir_report::one(conn, params[0], Asking::Patient(bound)).await
        }
        ("GET", "/fhir/DiagnosticReport") => {
            let asking = Asking::Patient(bound);
            fhir_report::list(conn, SITE, query, asking).await
        }
        ("GET", "/fhir/Procedure/:uuid") => {
            fhir_procedure::one(conn, params[0], Asking::Patient(bound)).await
        }
        ("GET", "/fhir/Procedure") => {
            let asking = Asking::Patient(bound);
            fhir_procedure::list(conn, SITE, query, asking).await
        }
        ("GET", "/fhir/Location/:uuid") => {
            fhir_location::one(conn, params[0], Asking::Patient(bound)).await
        }
        ("GET", "/fhir/Location") => {
            let asking = Asking::Patient(bound);
            fhir_location::list(conn, SITE, query, asking).await
        }
        ("GET", "/fhir/Organization/:uuid") => fhir_organization::one(conn, params[0]).await,
        ("GET", "/fhir/Organization") => fhir_organization::list(conn, SITE, query).await,
        ("GET", "/fhir/Practitioner/:uuid") => {
            fhir_practitioner::one(conn, params[0], Asking::Patient(bound)).await
        }
        ("GET", "/fhir/Practitioner") => {
            let asking = Asking::Patient(bound);
            fhir_practitioner::list(conn, SITE, query, asking).await
        }
        ("GET", "/fhir/Observation/:uuid") => {
            fhir_observation::one(conn, params[0], Asking::Patient(bound), only).await
        }
        ("GET", "/fhir/Observation") => {
            let asking = Asking::Patient(bound);
            fhir_observation::list(conn, SITE, query, asking, only).await
        }
        ("GET", "/fhir/MedicationRequest/:uuid") => {
            fhir_medication_request::one(conn, params[0], Asking::Patient(bound)).await
        }
        ("GET", "/fhir/MedicationRequest") => {
            let asking = Asking::Patient(bound);
            fhir_medication_request::list(conn, SITE, query, asking).await
        }
        ("GET", "/fhir/Immunization/:uuid") => {
            fhir_immunization::one(conn, params[0], Asking::Patient(bound)).await
        }
        ("GET", "/fhir/Immunization") => {
            fhir_immunization::list(conn, SITE, query, Asking::Patient(bound)).await
        }
        ("GET", "/fhir/AllergyIntolerance/:uuid") => {
            fhir_allergy::one(conn, params[0], Asking::Patient(bound)).await
        }
        ("GET", "/fhir/AllergyIntolerance") => {
            fhir_allergy::list(conn, SITE, query, Asking::Patient(bound)).await
        }
        ("GET", "/fhir/Encounter/:uuid") => {
            fhir_encounter::one(conn, params[0], Asking::Patient(bound)).await
        }
        ("GET", "/fhir/Encounter") => {
            fhir_encounter::list(conn, SITE, query, Asking::Patient(bound)).await
        }
        ("GET", "/fhir/Condition/:uuid") => {
            fhir_condition::one(conn, params[0], Asking::Patient(bound), only).await
        }
        ("GET", "/fhir/Condition") => {
            fhir_condition::list(conn, SITE, query, Asking::Patient(bound), only).await
        }
        _ => return not_implemented(),
    };
    answered.unwrap_or_else(|_| server_error())
}

/// The answer to a staff or system caller, once the ACL allows (`FH7.2`).
async fn for_staff(
    conn: &mut PgConnection,
    caller: &Caller,
    (index, acl, route): (usize, &str, (&str, &str)),
    params: &[&str],
    query: Option<&str>,
    only: Option<&[String]>,
) -> Response {
    if let Err(refused) = api::allowed(conn, &caller.username, acl).await {
        return refused;
    }
    let answered = match route {
        ("GET", "/fhir/Patient/:uuid") => fhir_patient::one(conn, params[0]).await,
        ("GET", "/fhir/Patient") => fhir_search::list(conn, SITE, query, None).await,
        ("GET", "/fhir/CarePlan/:uuid") => {
            fhir_care_plan::one(conn, params[0], Asking::Staff(&caller.username)).await
        }
        ("GET", "/fhir/CarePlan") => {
            let asking = Asking::Staff(&caller.username);
            fhir_care_plan::list(conn, SITE, query, asking).await
        }
        ("GET", "/fhir/Goal/:uuid") => {
            fhir_goal::one(conn, params[0], Asking::Staff(&caller.username)).await
        }
        ("GET", "/fhir/Goal") => {
            let asking = Asking::Staff(&caller.username);
            fhir_goal::list(conn, SITE, query, asking).await
        }
        ("GET", "/fhir/DiagnosticReport/:uuid") => {
            fhir_report::one(conn, params[0], Asking::Staff(&caller.username)).await
        }
        ("GET", "/fhir/DiagnosticReport") => {
            let asking = Asking::Staff(&caller.username);
            fhir_report::list(conn, SITE, query, asking).await
        }
        ("GET", "/fhir/Procedure/:uuid") => {
            fhir_procedure::one(conn, params[0], Asking::Staff(&caller.username)).await
        }
        ("GET", "/fhir/Procedure") => {
            let asking = Asking::Staff(&caller.username);
            fhir_procedure::list(conn, SITE, query, asking).await
        }
        ("GET", "/fhir/Location/:uuid") => {
            fhir_location::one(conn, params[0], Asking::Staff(&caller.username)).await
        }
        ("GET", "/fhir/Location") => {
            let asking = Asking::Staff(&caller.username);
            fhir_location::list(conn, SITE, query, asking).await
        }
        ("GET", "/fhir/Organization/:uuid") => fhir_organization::one(conn, params[0]).await,
        ("GET", "/fhir/Organization") => fhir_organization::list(conn, SITE, query).await,
        ("GET", "/fhir/Practitioner/:uuid") => {
            fhir_practitioner::one(conn, params[0], Asking::Staff(&caller.username)).await
        }
        ("GET", "/fhir/Practitioner") => {
            let asking = Asking::Staff(&caller.username);
            fhir_practitioner::list(conn, SITE, query, asking).await
        }
        ("GET", "/fhir/Observation/:uuid") => {
            fhir_observation::one(conn, params[0], Asking::Staff(&caller.username), only).await
        }
        ("GET", "/fhir/Observation") => {
            let asking = Asking::Staff(&caller.username);
            fhir_observation::list(conn, SITE, query, asking, only).await
        }
        ("GET", "/fhir/MedicationRequest/:uuid") => {
            fhir_medication_request::one(conn, params[0], Asking::Staff(&caller.username)).await
        }
        ("GET", "/fhir/MedicationRequest") => {
            let asking = Asking::Staff(&caller.username);
            fhir_medication_request::list(conn, SITE, query, asking).await
        }
        ("GET", "/fhir/Immunization/:uuid") => {
            fhir_immunization::one(conn, params[0], Asking::Staff(&caller.username)).await
        }
        ("GET", "/fhir/Immunization") => {
            fhir_immunization::list(conn, SITE, query, Asking::Staff(&caller.username)).await
        }
        ("GET", "/fhir/AllergyIntolerance/:uuid") => {
            fhir_allergy::one(conn, params[0], Asking::Staff(&caller.username)).await
        }
        ("GET", "/fhir/AllergyIntolerance") => {
            fhir_allergy::list(conn, SITE, query, Asking::Staff(&caller.username)).await
        }
        ("GET", "/fhir/Encounter/:uuid") => {
            fhir_encounter::one(conn, params[0], Asking::Staff(&caller.username)).await
        }
        ("GET", "/fhir/Encounter") => {
            fhir_encounter::list(conn, SITE, query, Asking::Staff(&caller.username)).await
        }
        ("GET", "/fhir/Condition/:uuid") => {
            fhir_condition::one(conn, params[0], Asking::Staff(&caller.username), only).await
        }
        ("GET", "/fhir/Condition") => {
            let asking = Asking::Staff(&caller.username);
            fhir_condition::list(conn, SITE, query, asking, only).await
        }
        _ => {
            return NOT_SUPPORTED
                .iter()
                .find(|(number, _)| *number == index + 1)
                .map_or_else(not_implemented, |(_, reason)| not_supported(reason));
        }
    };
    answered.unwrap_or_else(|_| server_error())
}

/// Whether the FHIR API is turned on (`FH7.6`).
async fn enabled(ctx: &AppContext) -> Result<(), Response> {
    let mut conn = ctx.db.acquire().await.map_err(|_| server_error())?;
    let setting = global(&mut conn, "rest_fhir_api", "0")
        .await
        .map_err(|_| server_error())?;
    if php_bool(&setting) {
        Ok(())
    } else {
        Err(failure(StatusCode::NOT_FOUND, "Route not found", 0))
    }
}

/// The answer of a public path (`FH7.7`): what the server says it can do
/// (`FH7.23`, `FH7.24`). `OperationDefinition` is not built.
async fn described(ctx: &AppContext, method: &str, path: &str) -> Response {
    if method != "GET" || path.starts_with("/fhir/OperationDefinition") {
        return not_implemented();
    }
    let read = async {
        let mut conn = ctx.db.acquire().await?;
        let settings = Settings::read(&mut conn).await?;
        let (now, _) = openemr_db::patients::now(&mut conn).await?;
        Ok::<_, openemr_db::Error>((settings, now))
    };
    let Ok((settings, now)) = read.await else {
        return server_error();
    };
    let document = if path == "/fhir/metadata" {
        let base = format!("{}/apis/{SITE}/fhir", settings.site_address);
        let date = now.split(' ').next().unwrap_or_default();
        fhir_capability::capability_statement(&base, date)
    } else {
        fhir_capability::smart_configuration(&settings)
    };
    Json(document).into_response()
}

async fn dispatch(
    State(ctx): State<AppContext>,
    Path((site, rest)): Path<(String, String)>,
    keys: Option<Extension<Keys>>,
    Peer(peer): Peer,
    parts: axum::http::request::Parts,
) -> Response {
    if site != SITE {
        return failure(StatusCode::BAD_REQUEST, api::SITE_ERROR, 0);
    }
    let path = format!("/fhir/{rest}");
    let asked = Asked {
        method: parts.method.clone(),
        url: parts
            .uri
            .path_and_query()
            .map_or_default(|p| p.as_str().to_owned()),
        ip: client_of(peer, &parts.headers).display(),
        content_type: parts
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned),
    };
    let accepted = async {
        enabled(&ctx).await?;
        if public(&path) {
            return Ok(None);
        }
        let Some(Extension(keys)) = keys else {
            return Err(server_error());
        };
        let remote = client_of(peer, &parts.headers).remote_addr;
        let full = format!("/{site}{path}");
        api::bearer(&ctx, &keys, &parts.headers, &full, &remote)
            .await
            .map(Some)
    };
    let (who, answered) = match accepted.await {
        Ok(Some(caller)) => {
            let (resource, answered) = answer(
                &ctx,
                &caller,
                parts.method.as_str(),
                &path,
                parts.uri.query(),
            )
            .await;
            (caller.who(resource), answered)
        }
        Ok(None) => (
            Who::default(),
            described(&ctx, parts.method.as_str(), &path).await,
        ),
        Err(refused) => (Who::default(), refused),
    };
    // No route built here changes anything, and no body is read (`AU5.20`).
    api_log::record(&ctx.db, &who, &asked, &[], answered).await
}

#[cfg(test)]
mod tests {
    use super::{NOT_SUPPORTED, ROUTES, needed, public, resolve};

    const SPEC: &str = include_str!("../../spec/fhir/index.md");

    #[test]
    fn the_routes_are_those_of_the_specification() {
        let rows: Vec<(String, String, String)> = SPEC
            .lines()
            .map(|line| line.split('|').map(str::trim).collect::<Vec<_>>())
            .filter(|cells| cells.get(1).is_some_and(|c| c.parse::<u32>().is_ok()))
            .map(|cells| {
                let code = |c: &str| c.trim_matches('`').to_owned();
                let checks: Vec<&str> = cells[4]
                    .split('`')
                    .skip(1)
                    .step_by(2)
                    .filter(|c| c.contains('/'))
                    .collect();
                (code(cells[2]), code(cells[3]), checks.join(";"))
            })
            .collect();
        let ours: Vec<(String, String, String)> = ROUTES
            .iter()
            .map(|(m, p, a)| ((*m).to_owned(), (*p).to_owned(), (*a).to_owned()))
            .collect();
        assert_eq!(ours, rows);
        for (number, _) in NOT_SUPPORTED {
            assert!(SPEC.lines().any(|l| l.starts_with(&format!("| {number} |"))
                && l.contains("answers `405`")));
        }
    }

    #[test]
    fn the_scope_names_the_second_segment() {
        let scope = |pattern, method| needed(pattern, "user", method);
        assert_eq!(scope("/fhir/Patient/:uuid", "GET").0, "Patient");
        assert_eq!(scope("/fhir/Patient", "GET").0, "Patient");
        assert_eq!(scope("/fhir/$export", "GET").0, "*");
        assert!(scope("/fhir/DocumentReference/$docref", "POST").1.is_some());
    }

    #[test]
    fn routes_match_in_table_order() {
        let found = |path| resolve("GET", path).map(|(index, _)| ROUTES[index].1);
        assert_eq!(
            found("/fhir/Patient/$export"),
            Some("/fhir/Patient/$export")
        );
        assert_eq!(found("/fhir/Patient/abc"), Some("/fhir/Patient/:uuid"));
        assert_eq!(found("/fhir/Patient/a.b"), None);
        assert!(public("/fhir/OperationDefinition/x"));
        assert!(!public("/fhir/OperationDefinitionx"));
    }
}
