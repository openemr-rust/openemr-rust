//! The FHIR API's gate (`fhir:FH7.6`–`FH7.11`): the checks every request
//! passes, as OpenEMR's dispatcher makes them, and the writes it does not
//! implement. No resource is read or written yet.

use axa::AppContext;
use axa::middleware::body_limit;
use axa::routes::Routes;
use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use axum::routing::any;
use openemr_core::scope::{ConstraintValue, Groups, Scope};
use openemr_db::login::{global, php_bool};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::{self, Caller, failure, server_error};
use crate::api_log::{self, Asked, Who};
use crate::auth::{Peer, client_of};
use crate::fhir_encounter::{self, Asking};
use crate::fhir_generic_write::fhir_address;
use crate::oauth::{Keys, SITE, Settings};
use crate::work::{failed, settle, unpanicked};
use crate::{
    fhir_allergy, fhir_appointment, fhir_binary, fhir_capability, fhir_care_plan, fhir_care_team,
    fhir_compartment, fhir_condition, fhir_context, fhir_coverage, fhir_device, fhir_dispense,
    fhir_document, fhir_goal, fhir_group, fhir_immunization, fhir_location, fhir_media,
    fhir_medication, fhir_medication_request, fhir_observation, fhir_organization, fhir_patient,
    fhir_person, fhir_practitioner, fhir_procedure, fhir_provenance, fhir_questionnaire,
    fhir_questionnaire_response, fhir_related_person, fhir_report, fhir_revinclude, fhir_role,
    fhir_search, fhir_service_request, fhir_specimen, fhir_task, fhir_value_set,
};
use crate::{
    fhir_allergy_write, fhir_appointment_write, fhir_care_plan_write, fhir_care_team_write,
    fhir_condition_write, fhir_coverage_write, fhir_device_write, fhir_encounter_write,
    fhir_goal_write, fhir_immunization_write, fhir_medication_request_write, fhir_medication_write,
    fhir_observation_write, fhir_organization_write, fhir_patient_write, fhir_person_write,
    fhir_practitioner_write, fhir_related_person_write, fhir_role_write,
    fhir_service_request_write, fhir_task_write, fhir_write,
};
use openemr_db::site_keys::SiteKeys;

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

/// The scopes of a session caller (`AP6.129`): `api:fhir` and every `user/`
/// read scope a route needs, so that the ACL alone decides.
fn session_scopes() -> Vec<String> {
    let mut scopes = vec!["api:fhir".to_owned()];
    for (method, pattern, _) in ROUTES {
        if method != "GET" {
            continue;
        }
        if let (_, Some(scope)) = needed(pattern, "user", method) {
            let scope = scope.identifier().to_owned();
            if !scopes.contains(&scope) {
                scopes.push(scope);
            }
        }
    }
    scopes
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
pub(crate) fn limited_to(scopes: &[String], needed: &Scope) -> Option<Vec<String>> {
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

fn not_implemented() -> Response {
    failure(StatusCode::NOT_IMPLEMENTED, "Not implemented", 0)
}

/// The answer to an accepted caller, and the resource the audit event names.
async fn answer(
    ctx: &AppContext,
    (caller, keys): (&Caller, &SiteKeys),
    (method, path, query): (&str, &str, Option<&str>),
    (headers, body): (&HeaderMap, Body),
) -> (String, Response, Bytes) {
    let Some((index, params)) = resolve(method, path) else {
        let missing = failure(StatusCode::NOT_FOUND, "Route not found", 0);
        return (String::new(), missing, Bytes::new());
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
        return (String::new(), refused, Bytes::new());
    }
    if let Some(declined) = crate::fhir_unsupported::declined(method, pattern) {
        return (resource, declined, Bytes::new());
    }
    if method != "GET" && writes_built(pattern) {
        if context != "patient" {
            let (answered, read) =
                built_write(ctx, caller, (pattern, acl, &params), (headers, body)).await;
            return (resource, answered, read);
        }
        if fhir_compartment::refuses_patients(pattern) {
            return (resource, fhir_compartment::refused(), Bytes::new());
        }
    }
    if crate::fhir_export::is_route(pattern) {
        let asked = (method, path, query);
        let answered = export(ctx, (caller, keys), acl, asked, (context, &params), headers).await;
        return (resource, answered, Bytes::new());
    }
    let kind = pattern.split('/').nth(2).unwrap_or_default();
    let untyped = query.and_then(fhir_search::without_types);
    let query = untyped.as_deref().or(query);
    let revinclude = revinclude_of(caller, context, (method, kind, &params), query);
    let query = revinclude
        .as_ref()
        .map_or(query, |r| Some(r.query.as_str()));
    let unsorted = (kind != "Patient")
        .then(|| query.and_then(fhir_revinclude::without_sort))
        .flatten();
    let query = unsorted.as_deref().or(query);
    let Ok(mut conn) = ctx.db.acquire().await else {
        return (resource, server_error(), Bytes::new());
    };
    // A user may read provenance by its route's ACL (`FH7.308`).
    let provenance = revinclude.as_ref().is_some_and(|r| r.provenance)
        && (context == "patient"
            || api::allowed(&mut conn, &caller.username, "admin/super")
                .await
                .is_ok());
    let wanted = Wanted {
        route: (method, pattern),
        params: &params,
        query,
        only: only.as_deref(),
        keys,
        grant: (&caller.scopes, context),
        entry: caller.entry,
    };
    let mut answered = if context == "patient" {
        for_patient(&mut conn, caller, wanted).await
    } else {
        for_staff(&mut conn, caller, acl, wanted).await
    };
    if let Some(asked) = revinclude.as_ref().filter(|_| provenance) {
        answered = fhir_revinclude::include(&mut conn, kind, &asked.query, answered)
            .await
            .unwrap_or_else(failed);
    }
    (resource, answered, Bytes::new())
}

/// A bulk data export's routes (`FH7.332`): the ACL, then the export. A token
/// in a patient's context is refused.
async fn export(
    ctx: &AppContext,
    (caller, keys): (&Caller, &SiteKeys),
    acl: &str,
    asked: (&str, &str, Option<&str>),
    (context, params): (&str, &[&str]),
    headers: &HeaderMap,
) -> Response {
    if context == "patient" {
        return failure(StatusCode::UNAUTHORIZED, "Unauthorized", 0);
    }
    let checked = async {
        let mut conn = ctx.db.acquire().await.map_err(failed)?;
        api::allowed(&mut conn, &caller.username, acl).await
    };
    if let Err(refused) = checked.await {
        return refused;
    }
    Box::pin(crate::fhir_export::answer(
        ctx,
        (caller, keys),
        asked,
        params,
        headers,
    ))
    .await
}

/// The search `query` of `kind` by the staff or system user `username`, for
/// an export (`FH7.336`); `homes` are the patients whose homes a search of
/// locations is limited to. `None` when it failed.
pub(crate) async fn search_for_export(
    conn: &mut PgConnection,
    keys: &SiteKeys,
    (username, scopes): (&str, &[String]),
    (kind, query): (&str, &str),
    homes: Option<&[String]>,
) -> Option<Response> {
    let asking = Asking::Staff(username);
    let answered = match (kind, homes) {
        ("Patient", _) => fhir_search::list(conn, SITE, Some(query), None).await,
        ("Location", Some(patients)) => {
            fhir_location::of_patients(conn, SITE, query, asking, patients).await
        }
        _ => {
            let pattern = format!("/fhir/{kind}");
            let wanted = Wanted {
                route: ("GET", &pattern),
                params: &[],
                query: Some(query),
                only: None,
                keys,
                grant: (scopes, "system"),
                entry: None,
            };
            built(conn, wanted, asking).await?
        }
    };
    match answered {
        Ok(answer) => Some(answer),
        Err(error) => {
            failed::<openemr_db::Error>(error);
            None
        }
    }
}

/// Whether the writes of `pattern` are built.
pub(crate) fn writes_built(pattern: &str) -> bool {
    matches!(
        pattern,
        "/fhir/Patient"
            | "/fhir/Patient/:uuid"
            | "/fhir/AllergyIntolerance"
            | "/fhir/Appointment"
            | "/fhir/Coverage"
            | "/fhir/Coverage/:uuid"
            | "/fhir/Task"
            | "/fhir/Task/:uuid"
            | "/fhir/MedicationRequest"
            | "/fhir/MedicationRequest/:uuid"
            | "/fhir/Observation"
            | "/fhir/Observation/:uuid"
            | "/fhir/Encounter"
            | "/fhir/Encounter/:uuid"
            | "/fhir/ServiceRequest"
            | "/fhir/ServiceRequest/:uuid"
            | "/fhir/RelatedPerson"
            | "/fhir/RelatedPerson/:uuid"
            | "/fhir/Device"
            | "/fhir/Device/:uuid"
            | "/fhir/Medication"
            | "/fhir/Medication/:uuid"
            | "/fhir/Person"
            | "/fhir/Person/:uuid"
            | "/fhir/PractitionerRole"
            | "/fhir/PractitionerRole/:uuid"
            | "/fhir/CareTeam"
            | "/fhir/CareTeam/:uuid"
            | "/fhir/CarePlan"
            | "/fhir/CarePlan/:uuid"
            | "/fhir/Goal"
            | "/fhir/Goal/:uuid"
            | "/fhir/Immunization"
            | "/fhir/Immunization/:uuid"
            | "/fhir/Condition"
            | "/fhir/Condition/:uuid"
            | "/fhir/Practitioner"
            | "/fhir/Practitioner/:uuid"
            | "/fhir/Organization"
            | "/fhir/Organization/:uuid"
    )
}

/// The `_revinclude` of a search of `kind` (`FH7.307`), its provenance
/// wanted only by a caller who may read it (`FH7.308`).
fn revinclude_of(
    caller: &Caller,
    context: &str,
    (method, kind, params): (&str, &str, &[&str]),
    query: Option<&str>,
) -> Option<fhir_revinclude::Revinclude> {
    if method != "GET" || !params.is_empty() || kind == "Provenance" {
        return None;
    }
    let mut asked = fhir_revinclude::asked(query)?;
    asked.provenance &= needed("/fhir/Provenance", context, "GET")
        .1
        .is_some_and(|s| Groups::new(caller.scopes.iter().map(String::as_str)).contains(&s));
    Some(asked)
}

/// The writes built: `Patient` (`FH7.200`–`FH7.207`) and `Practitioner`
/// (`FH7.208`–`FH7.212`): the ACL, then the body, read with no connection
/// held, then the write. The answer, and the body as read, for the audit.
async fn built_write(
    ctx: &AppContext,
    caller: &Caller,
    (pattern, acl, params): (&str, &str, &[&str]),
    (headers, body): (&HeaderMap, Body),
) -> (Response, Bytes) {
    let bound = match may_write(ctx, caller, pattern, acl).await {
        Ok(bound) => bound,
        Err(refused) => return (refused, Bytes::new()),
    };
    let read = match fhir_write::read(headers, body).await {
        Ok(read) => read,
        Err(refused) => return (refused, Bytes::new()),
    };
    let members = match fhir_write::decode(&read) {
        Ok(members) => members,
        Err(refused) => return (refused, read),
    };
    if let Some((bound, fhir)) = &bound
        && let Some(refused) = fhir_compartment::problem(pattern, &members, (*bound, fhir))
    {
        return (refused, read);
    }
    let bound = bound.map(|(bound, _)| bound);
    let mut tx = match ctx.db.begin().await {
        Ok(tx) => tx,
        Err(error) => return (failed(error), read),
    };
    let written = unpanicked(async {
        let conn = &mut *tx;
        let user = caller.username.as_str();
        match (pattern, params) {
            ("/fhir/Patient", []) => fhir_patient_write::create(conn, user, &members).await,
            ("/fhir/Patient/:uuid", [uuid]) => {
                fhir_patient_write::update(conn, user, uuid, &members).await
            }
            ("/fhir/AllergyIntolerance", []) => {
                fhir_allergy_write::create(conn, user, &members).await
            }
            ("/fhir/Condition", []) => fhir_condition_write::create(conn, &members).await,
            ("/fhir/Medication", []) => fhir_medication_write::create(conn, &members).await,
            ("/fhir/Medication/:uuid", [uuid]) => {
                fhir_medication_write::update(conn, user, uuid, &members).await
            }
            ("/fhir/Person", []) => fhir_person_write::create(conn, &members).await,
            ("/fhir/Person/:uuid", [uuid]) => {
                fhir_person_write::update(conn, user, uuid, &members).await
            }
            ("/fhir/PractitionerRole", []) => fhir_role_write::create(conn, &members).await,
            ("/fhir/PractitionerRole/:uuid", [uuid]) => {
                fhir_role_write::update(conn, user, uuid, &members).await
            }
            ("/fhir/CareTeam", []) => fhir_care_team_write::create(conn, user, &members).await,
            ("/fhir/CareTeam/:uuid", [uuid]) => {
                fhir_care_team_write::update(conn, user, uuid, &members).await
            }
            ("/fhir/CarePlan", []) => fhir_care_plan_write::create(conn, user, &members).await,
            ("/fhir/CarePlan/:uuid", [uuid]) => {
                fhir_care_plan_write::update(conn, user, uuid, &members).await
            }
            ("/fhir/Goal", []) => fhir_goal_write::create(conn, user, &members).await,
            ("/fhir/Goal/:uuid", [uuid]) => {
                fhir_goal_write::update(conn, user, uuid, &members).await
            }
            ("/fhir/Immunization", []) => {
                fhir_immunization_write::create(conn, user, &members).await
            }
            ("/fhir/Immunization/:uuid", [uuid]) => {
                fhir_immunization_write::update(conn, user, uuid, &members).await
            }
            ("/fhir/Condition/:uuid", [uuid]) => {
                fhir_condition_write::update(conn, uuid, &members).await
            }
            ("/fhir/Practitioner", []) => fhir_practitioner_write::create(conn, &members).await,
            ("/fhir/Practitioner/:uuid", [uuid]) => {
                fhir_practitioner_write::update(conn, user, uuid, &members).await
            }
            ("/fhir/Organization", []) => fhir_organization_write::create(conn, &members).await,
            ("/fhir/Organization/:uuid", [uuid]) => {
                fhir_organization_write::update(conn, uuid, &members).await
            }
            _ => {
                later_write(
                    conn,
                    (user, caller.entry, bound),
                    (pattern, params),
                    (headers, &members),
                )
                .await
            }
        }
    });
    let answered = match written.await {
        Some(Ok(answered)) => answered,
        Some(Err(error)) => failed::<openemr_db::Error>(error),
        None => server_error(),
    };
    (settle(tx, answered).await, read)
}

/// The ACL of a write, and the patient the token is bound to when the write
/// is limited to that one (`FH7.347`).
async fn may_write(
    ctx: &AppContext,
    caller: &Caller,
    pattern: &str,
    acl: &str,
) -> Result<Option<(Uuid, String)>, Response> {
    let mut conn = ctx.db.acquire().await.map_err(failed)?;
    api::allowed(&mut conn, &caller.username, acl).await?;
    if !fhir_compartment::is_patients(pattern) {
        return Ok(None);
    }
    let Some(bound) = fhir_context::patient(&mut conn, caller)
        .await
        .map_err(failed)?
    else {
        // A limit that cannot be applied is no leave to write for anyone.
        return if fhir_context::lost(&mut conn, caller)
            .await
            .map_err(failed)?
        {
            Err(fhir_compartment::lost())
        } else {
            Ok(None)
        };
    };
    let fhir = fhir_address(&mut conn).await.map_err(failed)?;
    Ok(Some((bound, fhir)))
}

/// The writes built since the dispatch in [`built_write`] grew long.
async fn later_write(
    conn: &mut PgConnection,
    (user, entry, bound): (&str, Option<Uuid>, Option<Uuid>),
    (pattern, params): (&str, &[&str]),
    (headers, members): (&HeaderMap, &serde_json::Map<String, serde_json::Value>),
) -> Result<Response, openemr_db::Error> {
    match (pattern, params) {
        ("/fhir/Task", []) => fhir_task_write::create(conn, user, members).await,
        ("/fhir/Task/:uuid", [uuid]) => {
            fhir_task_write::update(conn, (user, entry), uuid, headers, members).await
        }
        ("/fhir/MedicationRequest", []) => {
            fhir_medication_request_write::create(conn, user, members).await
        }
        ("/fhir/MedicationRequest/:uuid", [uuid]) => {
            fhir_medication_request_write::update(conn, user, uuid, members).await
        }
        ("/fhir/Observation", []) => fhir_observation_write::write(conn, user, None, members).await,
        ("/fhir/Observation/:uuid", [uuid]) => {
            fhir_observation_write::write(conn, user, Some(uuid), members).await
        }
        ("/fhir/Encounter", []) => fhir_encounter_write::create(conn, user, members).await,
        ("/fhir/Encounter/:uuid", [uuid]) => {
            fhir_encounter_write::update(conn, user, uuid, members).await
        }
        ("/fhir/ServiceRequest", []) => {
            fhir_service_request_write::create(conn, user, members).await
        }
        ("/fhir/ServiceRequest/:uuid", [uuid]) => {
            fhir_service_request_write::update(conn, user, uuid, members).await
        }
        ("/fhir/Coverage", []) => fhir_coverage_write::create(conn, members).await,
        ("/fhir/Coverage/:uuid", [uuid]) => {
            fhir_coverage_write::update(conn, user, uuid, members).await
        }
        ("/fhir/Appointment", []) => fhir_appointment_write::create(conn, user, members).await,
        ("/fhir/RelatedPerson", []) => fhir_related_person_write::create(conn, user, members).await,
        ("/fhir/RelatedPerson/:uuid", [uuid]) => {
            fhir_related_person_write::update(conn, user, uuid, members).await
        }
        ("/fhir/Device", []) => fhir_device_write::create(conn, members).await,
        ("/fhir/Device/:uuid", [uuid]) => {
            fhir_device_write::update(conn, (user, bound), uuid, members).await
        }
        _ => Ok(not_implemented()),
    }
}

/// What a request asks for: its method and the route's path, the path's
/// parameters, the query, and the categories its scopes are limited to.
#[derive(Clone, Copy)]
pub(crate) struct Wanted<'a> {
    pub(crate) route: (&'a str, &'a str),
    pub(crate) params: &'a [&'a str],
    pub(crate) query: Option<&'a str>,
    only: Option<&'a [String]>,
    /// What decrypts a filed document.
    keys: &'a SiteKeys,
    /// The caller's scopes and their context.
    grant: (&'a [String], &'a str),
    /// The address book entry the client is limited to (`FH7.344`).
    entry: Option<Uuid>,
}

/// The read or search of a resource that is built, `Patient` apart, as
/// `asking` may have it; `None` for any other route.
async fn built(
    conn: &mut PgConnection,
    wanted: Wanted<'_>,
    asking: Asking<'_>,
) -> Option<Result<Response, openemr_db::Error>> {
    let (method, pattern) = wanted.route;
    if let (("GET", "/fhir/Binary/:id"), [id]) = (wanted.route, wanted.params) {
        return Some(fhir_binary::one(conn, wanted.keys, id, asking).await);
    }
    let rest = pattern.strip_prefix("/fhir/")?;
    let (resource, one) = match rest.split_once('/') {
        None => (rest, false),
        Some((resource, ":uuid")) => (resource, true),
        Some(_) => return None,
    };
    let id = match wanted.params {
        [id] if one => Some(*id),
        [] if !one => None,
        _ => return None,
    };
    if method != "GET" {
        return None;
    }
    let (query, only) = (wanted.query, wanted.only);
    // A read when the path names an id, else a search.
    macro_rules! serve {
        ($module:ident $(, $more:expr)?) => {
            match id {
                Some(id) => $module::one(conn, id, asking $(, $more)?).await,
                None => $module::list(conn, SITE, query, asking $(, $more)?).await,
            }
        };
    }
    Some(match resource {
        "AllergyIntolerance" => serve!(fhir_allergy),
        "Appointment" => serve!(fhir_appointment),
        "CarePlan" => serve!(fhir_care_plan),
        "CareTeam" => serve!(fhir_care_team),
        "RelatedPerson" => serve!(fhir_related_person),
        "Condition" => serve!(fhir_condition, only),
        "Coverage" => serve!(fhir_coverage),
        "Device" => serve!(fhir_device),
        "DiagnosticReport" => serve!(fhir_report),
        "DocumentReference" => serve!(fhir_document),
        "Encounter" => serve!(fhir_encounter),
        "Goal" => serve!(fhir_goal),
        "Immunization" => serve!(fhir_immunization),
        "Location" => serve!(fhir_location),
        "PractitionerRole" => serve!(fhir_role),
        "Person" => serve!(fhir_person),
        "Group" => serve!(fhir_group),
        "Task" => serve!(fhir_task, wanted.entry),
        "Media" => serve!(fhir_media),
        "Questionnaire" => serve!(fhir_questionnaire),
        "ValueSet" => serve!(fhir_value_set),
        "QuestionnaireResponse" => serve!(fhir_questionnaire_response),
        "Medication" => serve!(fhir_medication),
        "MedicationDispense" => serve!(fhir_dispense),
        "MedicationRequest" => serve!(fhir_medication_request),
        "Observation" => serve!(fhir_observation, only),
        // Anyone allowed the route may have any organization.
        "Organization" => match id {
            Some(id) => fhir_organization::one(conn, id).await,
            None => fhir_organization::list(conn, SITE, query).await,
        },
        "Practitioner" => serve!(fhir_practitioner),
        "Procedure" => serve!(fhir_procedure),
        "ServiceRequest" => serve!(fhir_service_request, wanted.entry),
        "Specimen" => serve!(fhir_specimen),
        _ => return None,
    })
}

/// The resource `kind`/`id` as the caller would read it: with their scope for
/// it, and the same limits (`FH7.167`). `None` when they would be answered
/// nothing.
///
/// # Errors
///
/// The refusal when the caller holds no scope to read it.
pub(crate) async fn read_as_caller(
    conn: &mut PgConnection,
    wanted: Wanted<'_>,
    asking: Asking<'_>,
    (kind, id): (&str, &str),
) -> Result<Option<serde_json::Value>, Response> {
    let (scopes, context) = wanted.grant;
    let pattern = format!("/fhir/{kind}/:uuid");
    let (resource, scope) = needed(&pattern, context, "GET");
    let held = scope.filter(|s| Groups::new(scopes.iter().map(String::as_str)).contains(s));
    let only = held.as_ref().and_then(|s| limited_to(scopes, s));
    if held.is_none()
        || (only.is_some() && !["Condition", "Observation"].contains(&resource.as_str()))
    {
        return Err(failure(StatusCode::UNAUTHORIZED, "Unauthorized", 0));
    }
    let answered = match (kind, asking) {
        ("Patient", Asking::Patient(bound)) if !id.eq_ignore_ascii_case(&bound.to_string()) => {
            return Ok(None);
        }
        ("Patient", _) => fhir_patient::one(conn, id).await,
        _ => {
            let params = [id];
            let target = Wanted {
                route: ("GET", &pattern),
                params: &params,
                query: None,
                only: only.as_deref(),
                ..wanted
            };
            match built(conn, target, asking).await {
                Some(answered) => answered,
                None => return Ok(None),
            }
        }
    };
    let response = answered.map_err(failed)?;
    if response.status() != StatusCode::OK {
        return Ok(None);
    }
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .map_err(failed)?;
    Ok(serde_json::from_slice(&body).ok())
}

/// The answer in a patient's context (`FH7.27`, `FH7.28`): no ACL check, and
/// only the token's patient.
async fn for_patient(conn: &mut PgConnection, caller: &Caller, wanted: Wanted<'_>) -> Response {
    let bound = match fhir_context::patient(conn, caller).await {
        Ok(Some(bound)) => bound,
        Ok(None) => return failure(StatusCode::UNAUTHORIZED, "Unauthorized", 0),
        Err(_) => return server_error(),
    };
    let answered = match (wanted.route, wanted.params) {
        (("GET", "/fhir/Patient/:uuid"), [id]) => {
            if !id.eq_ignore_ascii_case(&bound.to_string()) {
                return failure(StatusCode::FORBIDDEN, "patient id invalid", 0);
            }
            fhir_patient::one(conn, id).await
        }
        (("GET", "/fhir/Patient"), _) => {
            fhir_search::list(conn, SITE, wanted.query, Some(bound)).await
        }
        (("GET", "/fhir/Provenance" | "/fhir/Provenance/:uuid"), _) => {
            fhir_provenance::answer(conn, wanted, Asking::Patient(bound)).await
        }
        _ => match built(conn, wanted, Asking::Patient(bound)).await {
            Some(answered) => answered,
            None => return not_implemented(),
        },
    };
    answered.unwrap_or_else(failed)
}

/// The answer to a staff or system caller, once the ACL allows (`FH7.2`).
async fn for_staff(
    conn: &mut PgConnection,
    caller: &Caller,
    acl: &str,
    wanted: Wanted<'_>,
) -> Response {
    // One's own `Person` needs no directory right (`FH7.178`).
    let own = caller.role == "users"
        && wanted.route == ("GET", "/fhir/Person/:uuid")
        && matches!(wanted.params, [id] if id.eq_ignore_ascii_case(&caller.subject));
    if !own && let Err(refused) = api::allowed(conn, &caller.username, acl).await {
        return refused;
    }
    let answered = match (wanted.route, wanted.params) {
        (("GET", "/fhir/Patient/:uuid"), [id]) => fhir_patient::one(conn, id).await,
        (("GET", "/fhir/Patient"), _) => fhir_search::list(conn, SITE, wanted.query, None).await,
        (("GET", "/fhir/Provenance" | "/fhir/Provenance/:uuid"), _) => {
            fhir_provenance::answer(conn, wanted, Asking::Staff(&caller.username)).await
        }
        _ => match built(conn, wanted, Asking::Staff(&caller.username)).await {
            Some(answered) => answered,
            None => return not_implemented(),
        },
    };
    answered.unwrap_or_else(failed)
}

/// Whether the FHIR API is turned on (`FH7.6`).
async fn enabled(ctx: &AppContext) -> Result<(), Response> {
    let mut conn = ctx.db.acquire().await.map_err(failed)?;
    let setting = global(&mut conn, "rest_fhir_api", "0")
        .await
        .map_err(failed)?;
    if php_bool(&setting) {
        Ok(())
    } else {
        Err(failure(StatusCode::NOT_FOUND, "Route not found", 0))
    }
}

/// `GET /fhir/OperationDefinition` and `/:operation` (`FH7.199`): the
/// operations this installation defines, none while bulk data is off
/// (`FH7.332`).
async fn operations(ctx: &AppContext, rest: &str) -> Response {
    if !rest.is_empty() && (!rest.starts_with('/') || rest[1..].contains('/')) {
        return failure(StatusCode::NOT_FOUND, "Route not found", 0);
    }
    let Ok(mut conn) = ctx.db.acquire().await else {
        return server_error();
    };
    let Ok(settings) = Settings::read(&mut conn).await else {
        return server_error();
    };
    let defined = fhir_capability::operation_definitions(settings.system_scopes);
    if let Some(name) = rest.strip_prefix('/') {
        // Its id, or as OpenEMR names it, with a `$`.
        let name = name.strip_prefix('$').unwrap_or(name);
        let found = defined.into_iter().find(|d| d["id"] == name);
        return found.map_or_else(
            || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
            |definition| Json(definition).into_response(),
        );
    }
    fhir_search::bundle(&mut conn, SITE, "OperationDefinition", defined)
        .await
        .unwrap_or_else(failed)
}

/// The answer of a public path (`FH7.7`): what the server says it can do
/// (`FH7.23`, `FH7.24`, `FH7.199`).
async fn described(ctx: &AppContext, method: &str, path: &str) -> Response {
    if method == "GET"
        && let Some(rest) = path.strip_prefix("/fhir/OperationDefinition")
    {
        return operations(ctx, rest).await;
    }
    if method != "GET" {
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
        fhir_capability::capability_statement(&base, date, settings.system_scopes)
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
    mut parts: axum::http::request::Parts,
    body: Body,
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
        let scopes = session_scopes();
        let caller = match api::session_caller(&ctx, &mut parts, &scopes).await? {
            Some(caller) => caller,
            None => {
                api::bearer(
                    &ctx,
                    &keys,
                    &parts.headers,
                    (parts.method.as_str(), &full),
                    &remote,
                )
                .await?
            }
        };
        Ok(Some((keys, caller)))
    };
    let (keys, caller) = match accepted.await {
        Ok(Some(accepted)) => accepted,
        Ok(None) => {
            let answered = described(&ctx, parts.method.as_str(), &path).await;
            return api_log::record(&ctx.db, &Who::default(), &asked, &[], answered).await;
        }
        Err(refused) => {
            // A refused request's body is not read (`AU5.20`).
            return api_log::record(&ctx.db, &Who::default(), &asked, &[], refused).await;
        }
    };
    // A task of its own, so that a write is audited even when the caller has
    // gone (`AU5.19`).
    let work = tokio::spawn(async move {
        let (resource, answered, read) = unpanicked(Box::pin(answer(
            &ctx,
            (&caller, keys.site()),
            (parts.method.as_str(), &path, parts.uri.query()),
            (&parts.headers, body),
        )))
        .await
        .unwrap_or_else(|| (String::new(), server_error(), Bytes::new()));
        api_log::record(&ctx.db, &caller.who(resource), &asked, &read, answered).await
    });
    work.await.unwrap_or_else(failed)
}

#[cfg(test)]
mod tests {
    use super::{ROUTES, needed, public, resolve};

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
        for (method, path, _) in crate::fhir_unsupported::DECLINED {
            let number = ROUTES
                .iter()
                .position(|(m, p, _)| (*m, *p) == (method, path))
                .expect("declined route in FH7.1")
                + 1;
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
