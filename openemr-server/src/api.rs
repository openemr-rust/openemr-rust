//! The standard REST API under `/apis/<site>/api/` (`spec/api`, `AP6`):
//! the bearer check every route shares, and the routes implemented so far.

use std::time::{SystemTime, UNIX_EPOCH};

use axa::AppContext;
use axa::routes::Routes;
use axum::Json;
use axum::extract::{Extension, Path, State};

use crate::{
    api_appointments, api_conditions, api_documents, api_drugs, api_employers, api_encounters,
    api_immunizations, api_insurance_companies, api_insurance_policies, api_issues, api_notes,
    api_patients, api_prescriptions, api_procedures, api_records, api_reopen, api_services,
    api_soap, api_vitals,
};
use axa::middleware::body_limit;
use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use axum::routing::any;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use openemr_core::access::Wanted;
use openemr_core::scope::{Groups, Scope};
use openemr_db::api_access::{self, Account};
use openemr_db::conditions::Issue;
use openemr_db::login::{global, php_bool};
use openemr_db::oauth_keys::OauthKeys;
use openemr_db::site_keys::SiteKeys;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api_log::{self, Asked, Who};
use crate::auth::{Peer, SignedIn, client_of, require_csrf};
use crate::oauth::{Keys, SITE};
use crate::work::{failed, settle, unpanicked};
use axa_web_session::Session;
use axa_web_session::SessionPgPool;
use axum::extract::FromRequestParts as _;

/// The standard API's 100 routes in OpenEMR's order: method, path, and
/// ACL checks (`AP6.9`): `section/value` or `section/value/r1,r2`, several
/// joined by `;`, none empty.
pub const ROUTES: [(&str, &str, &str); 101] = [
    ("GET", "/api/facility", "admin/users"),
    ("GET", "/api/facility/:fuuid", "admin/users"),
    ("POST", "/api/facility", "admin/super"),
    ("PUT", "/api/facility/:fuuid", "admin/super"),
    ("GET", "/api/patient", "patients/demo"),
    ("POST", "/api/patient", "patients/demo/write,addonly"),
    ("PUT", "/api/patient/:puuid", "patients/demo/write"),
    ("GET", "/api/patient/:puuid", "patients/demo"),
    ("GET", "/api/patient/:puuid/encounter", "encounters/auth_a"),
    (
        "POST",
        "/api/patient/:puuid/encounter",
        "encounters/auth_a/write,addonly",
    ),
    (
        "PUT",
        "/api/patient/:puuid/encounter/:euuid",
        "encounters/auth_a/write",
    ),
    (
        "GET",
        "/api/patient/:puuid/encounter/:euuid",
        "encounters/auth_a",
    ),
    (
        "GET",
        "/api/patient/:pid/encounter/:eid/soap_note",
        "encounters/notes",
    ),
    (
        "POST",
        "/api/patient/:pid/encounter/:eid/vital",
        "encounters/notes/write,addonly",
    ),
    (
        "PUT",
        "/api/patient/:pid/encounter/:eid/vital/:vid",
        "encounters/notes/write",
    ),
    (
        "GET",
        "/api/patient/:pid/encounter/:eid/vital",
        "encounters/notes",
    ),
    (
        "GET",
        "/api/patient/:pid/encounter/:eid/vital/:vid",
        "encounters/notes",
    ),
    (
        "GET",
        "/api/patient/:pid/encounter/:eid/soap_note/:sid",
        "encounters/notes",
    ),
    (
        "POST",
        "/api/patient/:pid/encounter/:eid/soap_note",
        "encounters/notes/write,addonly",
    ),
    (
        "PUT",
        "/api/patient/:pid/encounter/:eid/soap_note/:sid",
        "encounters/notes/write",
    ),
    ("GET", "/api/practitioner", "admin/users"),
    ("GET", "/api/practitioner/:pruuid", "admin/users"),
    ("POST", "/api/practitioner", "admin/users/write,addonly"),
    ("PUT", "/api/practitioner/:pruuid", "admin/users/write"),
    ("GET", "/api/medical_problem", "encounters/notes"),
    ("GET", "/api/medical_problem/:muuid", "encounters/notes"),
    (
        "GET",
        "/api/patient/:puuid/medical_problem",
        "encounters/notes",
    ),
    (
        "GET",
        "/api/patient/:puuid/medical_problem/:muuid",
        "patients/med",
    ),
    (
        "POST",
        "/api/patient/:puuid/medical_problem",
        "patients/med/write,addonly",
    ),
    (
        "PUT",
        "/api/patient/:puuid/medical_problem/:muuid",
        "patients/med/write",
    ),
    (
        "DELETE",
        "/api/patient/:puuid/medical_problem/:muuid",
        "patients/med/write",
    ),
    ("GET", "/api/allergy", "patients/med"),
    ("GET", "/api/allergy/:auuid", "patients/med"),
    ("GET", "/api/patient/:puuid/allergy", "patients/med"),
    ("GET", "/api/patient/:puuid/allergy/:auuid", "patients/med"),
    (
        "POST",
        "/api/patient/:puuid/allergy",
        "patients/med/write,addonly",
    ),
    (
        "PUT",
        "/api/patient/:puuid/allergy/:auuid",
        "patients/med/write",
    ),
    (
        "DELETE",
        "/api/patient/:puuid/allergy/:auuid",
        "patients/med/write",
    ),
    ("GET", "/api/patient/:pid/medication", "patients/med"),
    (
        "POST",
        "/api/patient/:pid/medication",
        "patients/med/write,addonly",
    ),
    (
        "PUT",
        "/api/patient/:pid/medication/:mid",
        "patients/med/write",
    ),
    ("GET", "/api/patient/:pid/medication/:mid", "patients/med"),
    (
        "DELETE",
        "/api/patient/:pid/medication/:mid",
        "patients/med/write",
    ),
    ("GET", "/api/patient/:pid/surgery", "patients/med"),
    ("GET", "/api/patient/:pid/surgery/:sid", "patients/med"),
    (
        "DELETE",
        "/api/patient/:pid/surgery/:sid",
        "patients/med/write",
    ),
    (
        "POST",
        "/api/patient/:pid/surgery",
        "patients/med/write,addonly",
    ),
    (
        "PUT",
        "/api/patient/:pid/surgery/:sid",
        "patients/med/write",
    ),
    ("GET", "/api/patient/:pid/dental_issue", "patients/med"),
    ("GET", "/api/patient/:pid/dental_issue/:did", "patients/med"),
    (
        "DELETE",
        "/api/patient/:pid/dental_issue/:did",
        "patients/med/write",
    ),
    (
        "POST",
        "/api/patient/:pid/dental_issue",
        "patients/med/write,addonly",
    ),
    (
        "PUT",
        "/api/patient/:pid/dental_issue/:did",
        "patients/med/write",
    ),
    ("GET", "/api/patient/:pid/appointment", "patients/appt"),
    (
        "POST",
        "/api/patient/:pid/appointment",
        "patients/appt/write,addonly",
    ),
    ("GET", "/api/appointment", "patients/appt"),
    ("GET", "/api/appointment/:eid", "patients/appt"),
    (
        "DELETE",
        "/api/patient/:pid/appointment/:eid",
        "patients/appt/write",
    ),
    ("GET", "/api/patient/:pid/appointment/:eid", "patients/appt"),
    ("GET", "/api/list/:list_name", "lists/default"),
    ("GET", "/api/user", "admin/users"),
    ("GET", "/api/user/:uuid", "admin/users"),
    ("GET", "/api/version", ""),
    ("GET", "/api/product", ""),
    ("GET", "/api/insurance_company", "acct/bill"),
    ("GET", "/api/insurance_company/:iid", "acct/bill"),
    ("GET", "/api/insurance_type", "acct/bill"),
    ("POST", "/api/insurance_company", "acct/bill/write"),
    ("PUT", "/api/insurance_company/:iid", "acct/bill/write"),
    (
        "POST",
        "/api/patient/:pid/document",
        "patients/docs/write,addonly",
    ),
    ("GET", "/api/patient/:pid/document", "patients/docs"),
    ("GET", "/api/patient/:pid/document/:did", "patients/docs"),
    ("GET", "/api/patient/:puuid/employer", "patients/demo"),
    ("GET", "/api/patient/:puuid/insurance", "patients/demo"),
    (
        "GET",
        "/api/patient/:puuid/insurance/$swap-insurance",
        "patients/demo/write",
    ),
    (
        "GET",
        "/api/patient/:puuid/insurance/:uuid",
        "patients/demo",
    ),
    (
        "GET",
        "/api/patient/:puuid/insurance/:insuranceUuid/$reopen-charges",
        "patients/demo;acct/bill/write",
    ),
    (
        "POST",
        "/api/patient/:puuid/insurance/:insuranceUuid/$reopen-charges",
        "patients/demo;acct/bill/write",
    ),
    (
        "PUT",
        "/api/patient/:puuid/insurance/:insuranceUuid",
        "patients/demo/write",
    ),
    (
        "POST",
        "/api/patient/:puuid/insurance",
        "patients/demo/write,addonly",
    ),
    (
        "POST",
        "/api/patient/:pid/message",
        "patients/notes/write,addonly",
    ),
    ("GET", "/api/patient/:pid/transaction", "patients/trans"),
    (
        "POST",
        "/api/patient/:pid/transaction",
        "patients/trans/write,addonly",
    ),
    ("PUT", "/api/transaction/:tid", "patients/trans/write"),
    (
        "PUT",
        "/api/patient/:pid/message/:mid",
        "patients/notes/write",
    ),
    (
        "DELETE",
        "/api/patient/:pid/message/:mid",
        "patients/notes/write",
    ),
    ("GET", "/api/immunization", "patients/med"),
    ("GET", "/api/immunization/:uuid", "patients/med"),
    ("GET", "/api/procedure", "patients/med"),
    ("GET", "/api/procedure/:uuid", "patients/med"),
    ("GET", "/api/drug", "patients/med"),
    ("GET", "/api/drug/:uuid", "patients/med"),
    ("GET", "/api/prescription", "patients/rx"),
    ("GET", "/api/prescription/:uuid", "patients/rx"),
    ("POST", "/api/prescription", "patients/rx/write,addonly"),
    ("DELETE", "/api/prescription/:uuid", "patients/rx/write"),
    ("GET", "/api/background_service", "admin/super"),
    ("GET", "/api/background_service/:name", "admin/super"),
    ("POST", "/api/background_service/:name/$run", "admin/super"),
    ("POST", "/api/background_service/$run", ""),
    // Not in OpenEMR (`AP6.131`).
    (
        "GET",
        "/api/visit_category",
        "encounters/auth_a/write,addonly",
    ),
];

/// league's `access_denied` message (`AP6.12`).
pub const DENIED: &str = "The resource owner or authorization server denied the request.";

pub(crate) const SITE_ERROR: &str = "OpenEMR Error: api site error, so forced exit.  Please ensure that the site is set up correctly in the OpenEMR configuration.";
const NO_ATTRIBUTES: &str = "OpenEMR Error: userid or tokenid not available, so forced exit. Please ensure that the access token is valid and contains the necessary attributes.";
const ADDRESS_BOOK: &str = "This client is limited to its own Tasks and referrals.";
const NOT_TRUSTED: &str = "Refresh Token revoked or logged out";
const EXPIRED: &str = "OpenEMR Error: API call failed due to invalid token or expired token.";
/// The refusal of a session request that changes something without the form
/// token (`AP6.126`).
const CSRF: &str = "The form token is missing or wrong";

const NO_PERMISSION: &str =
    "OpenEMR Error: API call failed due to insufficient permissions for the requested resource.";
/// The clock skew a token's times are allowed (`AP6.12`).
const LEEWAY: f64 = 60.0;

/// The largest document upload: OpenEMR's image takes 30 MiB (`AP6.95`).
pub(crate) const BODY_LIMIT: usize = 30 << 20;

/// The API's routes.
#[must_use]
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/apis")
        .add("/{site}/api/{*rest}", body_limit(any(dispatch), BODY_LIMIT))
}

/// An OpenEMR error body (`AP6.5`).
#[must_use]
pub fn failure(status: StatusCode, message: &str, code: u32) -> Response {
    (
        status,
        Json(json!({ "error": "An error occurred", "message": message, "code": code })),
    )
        .into_response()
}

/// An internal failure, as OpenEMR's error handler answers one.
pub(crate) fn server_error() -> Response {
    failure(StatusCode::INTERNAL_SERVER_ERROR, "Server Error", 0)
}

/// Whether `site` names a site this server serves (`AP6.10`).
fn site_served(site: &str) -> bool {
    !site.is_empty()
        && site
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        && site == SITE
}

async fn dispatch(
    State(ctx): State<AppContext>,
    Path((site, rest)): Path<(String, String)>,
    keys: Option<Extension<Keys>>,
    Peer(peer): Peer,
    mut parts: axum::http::request::Parts,
    body: axum::body::Body,
) -> Response {
    if !site_served(&site) {
        return failure(StatusCode::BAD_REQUEST, SITE_ERROR, 0);
    }
    let path = format!("/api/{rest}");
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
        let Some(Extension(keys)) = keys else {
            return Err(server_error());
        };
        let remote = client_of(peer, &parts.headers).remote_addr;
        let session = session_caller(&ctx, &mut parts, session_scopes()).await?;
        let caller = accept(
            &ctx,
            &keys,
            &parts.headers,
            (parts.method.as_str(), &format!("/{site}{path}")),
            &remote,
            session,
        )
        .await?;
        // The body is read only for an accepted token (`AP6.95`), and with no
        // database connection held while the client sends it.
        let limit = body_allowed(&parts.method, &path, ctx.config.http.body_limit);
        let body = axum::body::to_bytes(body, limit)
            .await
            .map_err(|_| failure(StatusCode::PAYLOAD_TOO_LARGE, "Payload Too Large", 0));
        Ok((keys, caller, body))
    };
    let (keys, caller, body) = match accepted.await {
        Ok(accepted) => accepted,
        Err(refused) => {
            return api_log::record(&ctx.db, &Who::default(), &asked, &[], refused).await;
        }
    };
    // A task of its own, so that what is done is audited even when the
    // caller has gone (`AU5.19`).
    let work = tokio::spawn(async move {
        let who = Who {
            user_id: caller.user_id,
            username: caller.username.clone(),
            group: caller.group.clone(),
            client_id: caller.client_id.clone(),
            resource: logged_resource(&caller.scopes, asked.method.as_str(), &path),
        };
        let (body, answer) = match body {
            Ok(body) => {
                let run = std::sync::OnceLock::new();
                let call = Call {
                    method: &asked.method,
                    path: &path,
                    site: &site,
                    query: parts.uri.query(),
                    body: &body,
                    username: &caller.username,
                    content_type: asked.content_type.as_deref(),
                    site_keys: keys.site(),
                    run: &run,
                };
                let answer = unpanicked(perform(&ctx.db, &caller, &call))
                    .await
                    .unwrap_or_else(server_error);
                (body, answer)
            }
            Err(refused) => (axum::body::Bytes::new(), refused),
        };
        api_log::record(&ctx.db, &who, &asked, &body, answer).await
    });
    work.await.unwrap_or_else(failed)
}

/// The answer to `call`. A write is one transaction, kept only when it
/// answers a success (`AP6.132`); a service run starts once the request's
/// own connection is given back (`AP6.120`).
async fn perform(pool: &sqlx::PgPool, caller: &Caller, call: &Call<'_>) -> Response {
    if call.method == Method::GET {
        return match pool.acquire().await {
            Ok(mut conn) => route(&mut conn, caller, call)
                .await
                .unwrap_or_else(|refused| refused),
            Err(error) => failed(error),
        };
    }
    let answer = match pool.begin().await {
        Ok(mut tx) => {
            let answer = route(&mut tx, caller, call)
                .await
                .unwrap_or_else(|refused| refused);
            settle(tx, answer).await
        }
        Err(error) => failed(error),
    };
    match call.run.get() {
        Some(run) if answer.status().is_success() => api_services::start(pool, call.site_keys, run)
            .await
            .unwrap_or_else(failed),
        _ => answer,
    }
}

/// The caller, when the API is on and the bearer check passes.
async fn accept(
    ctx: &AppContext,
    keys: &Keys,
    headers: &axum::http::HeaderMap,
    asked: (&str, &str),
    ip: &str,
    session: Option<Caller>,
) -> Result<Caller, Response> {
    let mut conn = ctx.db.acquire().await.map_err(failed)?;
    let rest_api = global(&mut conn, "rest_api", "0").await.map_err(failed)?;
    if !php_bool(&rest_api) {
        return Err(failure(StatusCode::NOT_FOUND, "Route not found", 0));
    }
    drop(conn);
    if let Some(caller) = session {
        return Ok(caller);
    }
    bearer(ctx, keys, headers, asked, ip).await
}

/// Methods that change nothing, which need no form token (`AP6.126`).
fn safe(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// The scopes of a session caller (`AP6.127`): `api:oemr` and every
/// `user/` scope any route needs, so that the ACL alone decides.
fn session_scopes() -> &'static [String] {
    static SCOPES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    SCOPES.get_or_init(|| {
        let mut scopes = vec!["api:oemr".to_owned()];
        for (_, pattern, _) in ROUTES {
            for method in ["GET", "POST", "PUT", "DELETE"] {
                for params in [&[""][..], &["x"][..]] {
                    let scope = needed_scope(pattern, params, method)
                        .identifier()
                        .to_owned();
                    if !scopes.contains(&scope) {
                        scopes.push(scope);
                    }
                }
            }
        }
        scopes
    })
}

/// The caller of a request that carries no `Authorization` header but the
/// cookie of a signed-in session (`AP6.124`–`AP6.129`); `None` for any
/// other request, which goes on to the bearer check.
pub(crate) async fn session_caller(
    ctx: &AppContext,
    parts: &mut axum::http::request::Parts,
    scopes: &[String],
) -> Result<Option<Caller>, Response> {
    if parts.headers.contains_key(header::AUTHORIZATION) {
        return Ok(None);
    }
    let Ok(session) = Session::<SessionPgPool>::from_request_parts(parts, ctx).await else {
        return Ok(None);
    };
    let Ok(user) = SignedIn::from_request_parts(parts, ctx).await else {
        return Ok(None);
    };
    if !safe(&parts.method) && require_csrf(&session, &parts.headers).is_err() {
        return Err(failure(StatusCode::FORBIDDEN, CSRF, 0));
    }
    let denied = || failure(StatusCode::UNAUTHORIZED, DENIED, 0);
    let mut conn = ctx.db.acquire().await.map_err(failed)?;
    let (user_id, uuid, active) = api_access::staff_by_name(&mut conn, &user.username)
        .await
        .map_err(failed)?
        .ok_or_else(denied)?;
    if !active || user.username == "oe-system" {
        return Err(denied());
    }
    Ok(Some(Caller {
        user_id,
        role: "users",
        username: user.username,
        group: user.group,
        client_id: String::new(),
        token_id: String::new(),
        subject: uuid.map_or_default(|u| u.to_string()),
        scopes: scopes.to_vec(),
        entry: None,
    }))
}

/// The caller of a request to `path`, when its bearer token passes.
pub(crate) async fn bearer(
    ctx: &AppContext,
    keys: &Keys,
    headers: &axum::http::HeaderMap,
    (method, path): (&str, &str),
    ip: &str,
) -> Result<Caller, Response> {
    let signing = keys.get(ctx).await.map_err(failed)?;
    let mut conn = ctx.db.acquire().await.map_err(failed)?;
    let request = Bearer {
        method,
        header: headers
            .get(header::AUTHORIZATION)
            .map(|v| v.to_str().unwrap_or("")),
        path,
        ip,
    };
    authorize(&mut conn, &signing, &request).await
}

/// The resource an accepted request's event names (`AU5.17`): the matched
/// route's, empty when none matches or the scope check refuses.
fn logged_resource(scopes: &[String], method: &str, path: &str) -> String {
    match (method, path) {
        ("GET", "/api/version") => return "version".to_owned(),
        ("GET", "/api/product") => return "product".to_owned(),
        _ => {}
    }
    let Some((index, params)) = resolve(method, path) else {
        return String::new();
    };
    let needed = needed_scope(ROUTES[index].1, &params, method);
    let resource = needed.resource().unwrap_or_default();
    if patient_only(scopes, resource)
        || !Groups::new(scopes.iter().map(String::as_str)).contains(&needed)
    {
        return String::new();
    }
    resource.to_owned()
}

/// The largest body for `method` and `path`: a document upload's own limit,
/// else the service's (`usual`).
fn body_allowed(method: &Method, path: &str, usual: usize) -> usize {
    let upload = method == Method::POST
        && resolve(method.as_str(), path)
            .is_some_and(|(index, _)| ROUTES[index].1 == "/api/patient/:pid/document");
    if upload { BODY_LIMIT } else { usual }
}

/// The route for `method` and `path` (`AP6.21`, `AP6.24`–`AP6.27`).
async fn route(
    conn: &mut PgConnection,
    caller: &Caller,
    call: &Call<'_>,
) -> Result<Response, Response> {
    let (method, path) = (call.method, call.path);
    let db = failed;
    match (method.as_str(), path) {
        ("GET", "/api/version") => return version(conn).await,
        ("GET", "/api/product") => {
            let status = api_access::registration_status(conn).await.map_err(db)?;
            return Ok(Json(json!({ "status": status })).into_response());
        }
        _ => {}
    }
    let Some((index, params)) = resolve(method.as_str(), path) else {
        return Ok(failure(StatusCode::NOT_FOUND, "Route not found", 0));
    };
    let (_, pattern, acl) = ROUTES[index];
    let needed = needed_scope(pattern, &params, method.as_str());
    let unauthorized = || failure(StatusCode::UNAUTHORIZED, "Unauthorized", 0);
    let resource = needed.resource().unwrap_or_default();
    if patient_only(&caller.scopes, resource) {
        return Err(unauthorized());
    }
    if !Groups::new(caller.scopes.iter().map(String::as_str)).contains(&needed) {
        return Err(unauthorized());
    }
    allowed(conn, &caller.username, acl).await?;
    answer(conn, call, pattern, &params).await
}

/// Each ACL check of `acl`, joined by `;`, for `username` (`AP6.27`).
pub(crate) async fn allowed(
    conn: &mut PgConnection,
    username: &str,
    acl: &str,
) -> Result<(), Response> {
    let db = failed;
    for check in acl.split(';').filter(|c| !c.is_empty()) {
        let mut parts = check.splitn(3, '/');
        let (section, value) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let values: Vec<&str> = parts
            .next()
            .map_or_else(Vec::new, |v| v.split(',').collect());
        let wanted = if values.is_empty() {
            Wanted::Any
        } else {
            Wanted::OneOf(&values)
        };
        if !openemr_db::access::check(conn, username, section, value, wanted)
            .await
            .map_err(db)?
        {
            return Err(failure(
                StatusCode::FORBIDDEN,
                "Organization policy does not have permit access resource",
                0,
            ));
        }
    }
    Ok(())
}

/// The answer of the route `pattern` with path parameters `params`, once
/// its checks pass.
async fn answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    pattern: &str,
    params: &[&str],
) -> Result<Response, Response> {
    let (method, path) = (call.method, call.path);
    let db = failed;
    match pattern {
        "/api/list/:list_name" => list(conn, params[0]).await,
        "/api/visit_category" => api_appointments::visit_categories(conn, call.username)
            .await
            .map_err(db),
        "/api/facility" if method == Method::POST => api_records::create_facility(conn, call.body)
            .await
            .map_err(db),
        "/api/facility" => {
            let site_address = global(conn, "site_addr_oath", "").await.map_err(db)?;
            let full = format!("/apis/{}{path}", call.site);
            api_records::list(conn, &site_address, &full, call.query)
                .await
                .map_err(db)
        }
        "/api/facility/:fuuid" if method == Method::PUT => {
            api_records::update_facility(conn, params[0], call.body)
                .await
                .map_err(db)
        }
        "/api/facility/:fuuid" => api_records::one(conn, params[0]).await.map_err(db),
        "/api/practitioner" if method == Method::POST => {
            api_records::create_practitioner(conn, call.body)
                .await
                .map_err(db)
        }
        "/api/practitioner" => {
            let site_address = global(conn, "site_addr_oath", "").await.map_err(db)?;
            let full = format!("/apis/{}{path}", call.site);
            api_records::practitioners(conn, &site_address, &full, call.query)
                .await
                .map_err(db)
        }
        "/api/user" => {
            let site_address = global(conn, "site_addr_oath", "").await.map_err(db)?;
            let full = format!("/apis/{}{path}", call.site);
            api_records::users(conn, &site_address, call.site, &full, call.query)
                .await
                .map_err(db)
        }
        "/api/user/:uuid" => api_records::user(conn, params[0]).await.map_err(db),
        "/api/patient" if method == Method::POST => {
            api_patients::create(conn, call.username, call.body)
                .await
                .map_err(db)
        }
        "/api/patient" => {
            let site_address = global(conn, "site_addr_oath", "").await.map_err(db)?;
            let base = format!("{site_address}/apis/{}{path}", call.site);
            api_patients::list(conn, &base, call.query)
                .await
                .map_err(db)
        }
        "/api/patient/:puuid" if method == Method::PUT => {
            api_patients::update(conn, call.username, params[0], call.body)
                .await
                .map_err(db)
        }
        "/api/patient/:puuid" => api_patients::one(conn, params[0]).await.map_err(db),
        "/api/practitioner/:pruuid" if method == Method::PUT => {
            api_records::update_practitioner(conn, params[0], call.body)
                .await
                .map_err(db)
        }
        "/api/practitioner/:pruuid" => api_records::practitioner(conn, params[0]).await.map_err(db),
        p if p.starts_with("/api/patient/:p") && p.contains("/encounter") => {
            encounter_answer(conn, call, pattern, params).await
        }
        p if p.contains("/medication") || p.contains("/surgery") || p.contains("/dental_issue") => {
            issue_answer(conn, call, pattern, params).await
        }
        p if p.contains("/medical_problem") || p.contains("/allergy") => {
            problem_answer(conn, call, pattern, params).await
        }
        p if p.contains("/appointment") => appointment_answer(conn, call, pattern, params).await,
        p if p.starts_with("/api/immunization") => immunization_answer(conn, call, params).await,
        p if p.starts_with("/api/drug") => drug_answer(conn, call, params).await,
        p if p.contains("/document") => document_answer(conn, call, params).await,
        p if p.ends_with("/employer") => employer_answer(conn, call, params).await,
        p if p.contains("/message") || p.contains("/transaction") => {
            note_answer(conn, call, pattern, params).await
        }
        p if p.contains("/insurance") && p.starts_with("/api/patient/") => {
            policy_answer(conn, call, pattern, params).await
        }
        p if p.starts_with("/api/insurance_") => {
            insurance_answer(conn, call, pattern, params).await
        }
        p if p.starts_with("/api/prescription") => prescription_answer(conn, call, params).await,
        p if p.starts_with("/api/procedure") => procedure_answer(conn, call, params).await,
        p if p.starts_with("/api/background_service") => {
            service_answer(conn, call, pattern, params).await
        }
        _ => Ok(failure(StatusCode::NOT_IMPLEMENTED, "Not implemented", 0)),
    }
}

/// The answer of an encounter route (`AP6.50`–`AP6.58`), as [`answer`].
async fn encounter_answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    pattern: &str,
    params: &[&str],
) -> Result<Response, Response> {
    let (method, path) = (call.method, call.path);
    let db = failed;
    match pattern {
        "/api/patient/:puuid/encounter" if method == Method::GET => {
            let site_address = global(conn, "site_addr_oath", "").await.map_err(db)?;
            let base = format!("{site_address}/apis/{}{path}", call.site);
            let page = (base.as_str(), call.site, call.query);
            api_encounters::list(conn, call.username, page, params[0])
                .await
                .map_err(db)
        }
        "/api/patient/:puuid/encounter" if method == Method::POST => {
            api_encounters::create(conn, call.username, params[0], call.body)
                .await
                .map_err(db)
        }
        "/api/patient/:puuid/encounter/:euuid" if method == Method::PUT => {
            api_encounters::update(conn, call.username, (params[0], params[1]), call.body)
                .await
                .map_err(db)
        }
        "/api/patient/:pid/encounter/:eid/vital" if method == Method::GET => {
            api_vitals::list(conn, call.username, (params[0], params[1]))
                .await
                .map_err(db)
        }
        "/api/patient/:pid/encounter/:eid/vital" if method == Method::POST => {
            api_vitals::create(conn, call.username, (params[0], params[1]), call.body)
                .await
                .map_err(db)
        }
        "/api/patient/:pid/encounter/:eid/vital/:vid" if method == Method::PUT => {
            api_vitals::update(conn, (params[0], params[1], params[2]), call.body)
                .await
                .map_err(db)
        }
        "/api/patient/:pid/encounter/:eid/vital/:vid" if method == Method::GET => {
            api_vitals::one(conn, call.username, (params[0], params[1], params[2]))
                .await
                .map_err(db)
        }
        "/api/patient/:pid/encounter/:eid/soap_note" if method == Method::GET => {
            api_soap::list(conn, call.username, (params[0], params[1]))
                .await
                .map_err(db)
        }
        "/api/patient/:pid/encounter/:eid/soap_note" if method == Method::POST => {
            api_soap::create(conn, params[0], params[1], call.body)
                .await
                .map_err(db)
        }
        "/api/patient/:pid/encounter/:eid/soap_note/:sid" if method == Method::GET => {
            api_soap::one(conn, call.username, (params[0], params[1], params[2]))
                .await
                .map_err(db)
        }
        "/api/patient/:pid/encounter/:eid/soap_note/:sid" if method == Method::PUT => {
            api_soap::update(conn, (params[0], params[1], params[2]), call.body)
                .await
                .map_err(db)
        }
        "/api/patient/:puuid/encounter/:euuid" if method == Method::GET => {
            api_encounters::one(conn, call.username, params[0], params[1])
                .await
                .map_err(db)
        }
        _ => Ok(failure(StatusCode::NOT_IMPLEMENTED, "Not implemented", 0)),
    }
}

/// The answer of a medication, surgery or dental issue route (`AP6.71`,
/// `AP6.72`), as [`answer`].
async fn issue_answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    pattern: &str,
    params: &[&str],
) -> Result<Response, Response> {
    let kind = if pattern.contains("/medication") {
        "medication"
    } else if pattern.contains("/surgery") {
        "surgery"
    } else {
        "dental"
    };
    let (pid, id) = (params[0], params.get(1).copied());
    match (call.method.as_str(), id) {
        ("GET", None) => api_issues::list(conn, call.username, kind, pid).await,
        ("GET", Some(id)) => api_issues::one(conn, call.username, kind, (pid, id)).await,
        ("POST", None) => api_issues::create(conn, kind, pid, call.body).await,
        ("PUT", Some(id)) => api_issues::update(conn, kind, (pid, id), call.body).await,
        ("DELETE", Some(id)) => api_issues::delete(conn, kind, pid, id).await,
        _ => return Ok(failure(StatusCode::NOT_IMPLEMENTED, "Not implemented", 0)),
    }
    .map_err(failed)
}

/// The answer of a drug route (`AP6.79`, `AP6.80`), as [`answer`].
async fn drug_answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    params: &[&str],
) -> Result<Response, Response> {
    let db = failed;
    if let Some(uuid) = params.first() {
        return api_drugs::one(conn, uuid).await.map_err(db);
    }
    let site_address = global(conn, "site_addr_oath", "").await.map_err(db)?;
    let base = format!("{site_address}/apis/{}{}", call.site, call.path);
    api_drugs::list(conn, (&base, call.site, call.query))
        .await
        .map_err(db)
}

/// The answer of a prescription route (`AP6.81`–`AP6.84`), as [`answer`].
async fn prescription_answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    params: &[&str],
) -> Result<Response, Response> {
    let db = failed;
    let user = call.username;
    match (call.method.as_str(), params.first()) {
        ("GET", Some(uuid)) => api_prescriptions::one(conn, user, uuid).await,
        ("DELETE", Some(uuid)) => api_prescriptions::delete(conn, user, uuid, call.query).await,
        ("POST", None) => api_prescriptions::create(conn, user, call.body).await,
        _ => {
            let site_address = global(conn, "site_addr_oath", "").await.map_err(db)?;
            let base = format!("{site_address}/apis/{}{}", call.site, call.path);
            api_prescriptions::list(conn, user, &base, call.query).await
        }
    }
    .map_err(db)
}

/// The answer of a procedure route (`AP6.85`, `AP6.86`), as [`answer`].
async fn procedure_answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    params: &[&str],
) -> Result<Response, Response> {
    let db = failed;
    if let Some(uuid) = params.first() {
        return api_procedures::one(conn, call.username, uuid)
            .await
            .map_err(db);
    }
    let site_address = global(conn, "site_addr_oath", "").await.map_err(db)?;
    let base = format!("{site_address}/apis/{}{}", call.site, call.path);
    api_procedures::list(conn, call.username, (&base, call.site, call.query))
        .await
        .map_err(db)
}

/// The answer of a document route (`AP6.92`–`AP6.97`), as [`answer`].
async fn document_answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    params: &[&str],
) -> Result<Response, Response> {
    let answer = if call.method == Method::POST {
        let upload = api_documents::Upload {
            query: call.query,
            content_type: call.content_type,
            body: call.body,
            username: call.username,
        };
        api_documents::create(conn, call.site_keys, params[0], &upload).await
    } else if let [pid, did] = params {
        api_documents::one(conn, call.site_keys, call.username, (pid, did)).await
    } else {
        api_documents::list(conn, call.username, params[0], call.query).await
    };
    answer.map_err(failed)
}

/// The answer of an insurance company route (`AP6.87`–`AP6.91`), as
/// [`answer`].
async fn insurance_answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    pattern: &str,
    params: &[&str],
) -> Result<Response, Response> {
    use api_insurance_companies as companies;
    let db = failed;
    if pattern == "/api/insurance_type" {
        return companies::types(conn).await.map_err(db);
    }
    match (call.method.as_str(), params.first()) {
        ("GET", Some(iid)) => companies::one(conn, iid).await,
        ("PUT", Some(iid)) => companies::update(conn, iid, call.body).await,
        ("POST", None) => companies::create(conn, call.body).await,
        _ => {
            let site_address = global(conn, "site_addr_oath", "").await.map_err(db)?;
            let base = format!("{site_address}/apis/{}{}", call.site, call.path);
            companies::list(conn, &base, call.query).await
        }
    }
    .map_err(db)
}

/// The answer of the employer route (`AP6.98`), as [`answer`].
async fn employer_answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    params: &[&str],
) -> Result<Response, Response> {
    let db = failed;
    let site_address = global(conn, "site_addr_oath", "").await.map_err(db)?;
    let base = format!("{site_address}/apis/{}{}", call.site, call.path);
    api_employers::list(conn, &base, params[0], call.query)
        .await
        .map_err(db)
}

/// The answer of a patient insurance route (`AP6.102`–`AP6.112`), as
/// [`answer`].
async fn policy_answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    pattern: &str,
    params: &[&str],
) -> Result<Response, Response> {
    use api_insurance_policies as policies;
    if pattern.ends_with("/$reopen-charges") {
        let answered = if call.method == Method::POST {
            api_reopen::post(conn, params[0], params[1], call.body).await
        } else {
            api_reopen::list(conn, params[0], params[1]).await
        };
        return answered.map_err(failed);
    }
    if pattern.ends_with("/$swap-insurance") {
        return policies::swap(conn, params[0], call.query).await;
    }
    match (call.method.as_str(), params) {
        ("GET", [puuid, uuid]) => policies::one(conn, puuid, uuid).await,
        ("PUT", [puuid, uuid]) => policies::update(conn, puuid, uuid, call.body).await,
        ("POST", [puuid]) => policies::create(conn, puuid, call.body).await,
        _ => {
            let db = failed;
            let site_address = global(conn, "site_addr_oath", "").await.map_err(db)?;
            let base = format!("{site_address}/apis/{}{}", call.site, call.path);
            policies::list(conn, &base, params[0], call.query).await
        }
    }
}

/// The answer of a background service route (`AP6.119`–`AP6.122`), as
/// [`answer`].
async fn service_answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    pattern: &str,
    params: &[&str],
) -> Result<Response, Response> {
    use api_services as services;
    let answered = match (call.method.as_str(), params) {
        ("POST", _) => match services::wanted(conn, params.first().copied(), call.body).await {
            Ok(Ok(run)) => {
                let _ = call.run.set(run);
                Ok(StatusCode::OK.into_response())
            }
            Ok(Err(refused)) => Ok(refused),
            Err(error) => Err(error),
        },
        _ if pattern.ends_with("/:name") => services::one(conn, params[0]).await,
        _ => services::list(conn).await,
    };
    answered.map_err(failed)
}

/// The answer of a message or transaction route (`AP6.113`–`AP6.117`), as
/// [`answer`].
async fn note_answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    pattern: &str,
    params: &[&str],
) -> Result<Response, Response> {
    use api_notes as notes;
    if pattern.contains("/message") {
        return match (call.method.as_str(), params) {
            ("POST", [pid]) => notes::add_message(conn, pid, call.body).await,
            ("PUT", [pid, mid]) => notes::change_message(conn, pid, mid, call.body).await,
            ("DELETE", [pid, mid]) => notes::delete_message(conn, pid, mid).await,
            _ => Ok(failure(StatusCode::NOT_FOUND, "Route not found", 0)),
        };
    }
    if call.method == Method::PUT {
        return notes::change_transaction(conn, (params[0], call.username), call.body).await;
    }
    let db = failed;
    let site_address = global(conn, "site_addr_oath", "").await.map_err(db)?;
    let path = format!("/apis/{}{}", call.site, call.path);
    let links = notes::Links {
        site_address: &site_address,
        site: call.site,
        path: &path,
        query: call.query,
    };
    if call.method == Method::POST {
        notes::add_transaction(conn, (params[0], call.username), call.body, &links).await
    } else {
        notes::transactions(conn, params[0], &links).await
    }
}

/// The answer of an immunization route (`AP6.77`, `AP6.78`), as [`answer`].
async fn immunization_answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    params: &[&str],
) -> Result<Response, Response> {
    let db = failed;
    if let Some(uuid) = params.first() {
        return api_immunizations::one(conn, uuid).await.map_err(db);
    }
    let site_address = global(conn, "site_addr_oath", "").await.map_err(db)?;
    let base = format!("{site_address}/apis/{}{}", call.site, call.path);
    api_immunizations::list(conn, (&base, call.site, call.query))
        .await
        .map_err(db)
}

/// The answer of an appointment route (`AP6.73`–`AP6.76`), as [`answer`].
async fn appointment_answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    pattern: &str,
    params: &[&str],
) -> Result<Response, Response> {
    match (call.method.as_str(), pattern) {
        ("GET", "/api/appointment") => api_appointments::list(conn, None, call.query).await,
        ("GET", "/api/appointment/:eid") => api_appointments::one(conn, params[0]).await,
        ("GET", "/api/patient/:pid/appointment") => {
            api_appointments::list(conn, Some(params[0]), call.query).await
        }
        ("POST", "/api/patient/:pid/appointment") => {
            api_appointments::create(conn, call.username, params[0], call.body).await
        }
        ("GET", "/api/patient/:pid/appointment/:eid") => {
            api_appointments::patient_one(conn, params[0], params[1]).await
        }
        ("DELETE", "/api/patient/:pid/appointment/:eid") => {
            api_appointments::delete(conn, params[0], params[1]).await
        }
        _ => return Ok(failure(StatusCode::NOT_IMPLEMENTED, "Not implemented", 0)),
    }
    .map_err(failed)
}

/// The answer of a medical problem or allergy route (`AP6.62`–`AP6.70`), as
/// [`answer`].
async fn problem_answer(
    conn: &mut PgConnection,
    call: &Call<'_>,
    pattern: &str,
    params: &[&str],
) -> Result<Response, Response> {
    let (method, path) = (call.method, call.path);
    let db = failed;
    let issue = if pattern.contains("/allergy") {
        Issue::Allergy
    } else {
        Issue::MedicalProblem
    };
    let site_address = global(conn, "site_addr_oath", "").await.map_err(db)?;
    let base = format!("{site_address}/apis/{}{path}", call.site);
    let page = (base.as_str(), call.site, call.query);
    let user = call.username;
    let patient = pattern.starts_with("/api/patient/");
    match (method.as_str(), patient, params.len()) {
        ("GET", false, 0) => api_conditions::list(conn, user, issue, page, (None, None)).await,
        ("GET", false, _) => api_conditions::one(conn, user, issue, params[0]).await,
        ("GET", true, 1) => {
            api_conditions::list(conn, user, issue, page, (Some(params[0]), None)).await
        }
        ("GET", true, _) => {
            let of = (Some(params[0]), Some(params[1]));
            api_conditions::list(conn, user, issue, page, of).await
        }
        ("POST", true, 1) => api_conditions::create(conn, issue, params[0], call.body).await,
        ("PUT", true, 2) => {
            let of = (params[0], params[1]);
            api_conditions::update(conn, user, issue, of, call.body).await
        }
        ("DELETE", true, 2) => api_conditions::delete(conn, issue, params[0], params[1]).await,
        _ => return Ok(failure(StatusCode::NOT_IMPLEMENTED, "Not implemented", 0)),
    }
    .map_err(db)
}

/// `GET /api/list/:list_name` (`AP6.28`).
async fn list(conn: &mut PgConnection, name: &str) -> Result<Response, Response> {
    let options = openemr_db::lists::options(conn, name)
        .await
        .map_err(failed)?;
    if options.is_empty() {
        return Ok(no_result());
    }
    Ok(Json(options).into_response())
}

/// A service that found nothing: `404` with an empty body, as
/// `RestControllerHelper::responseHandler` answers (`AP6.28`).
/// OpenEMR labels the empty body `text/html`; here it is `application/json`,
/// as the back end answers no HTML (`W0.42`), and a bare `404` would be
/// made a problem document by Axa.
fn no_result() -> Response {
    (
        StatusCode::NOT_FOUND,
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        "",
    )
        .into_response()
}

/// `GET /api/version` (`AP6.22`).
async fn version(conn: &mut PgConnection) -> Result<Response, Response> {
    let Some(v) = api_access::version(conn).await.map_err(failed)? else {
        return Err(failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Missing version entry in database",
            0,
        ));
    };
    // The struct keeps AP6.22's member order.
    Ok(Json(v).into_response())
}

/// The first route of [`ROUTES`] for `method` and `path`, and the values of
/// its parameters (`AP6.24`).
#[must_use]
pub fn resolve<'a>(method: &str, path: &'a str) -> Option<(usize, Vec<&'a str>)> {
    ROUTES
        .iter()
        .enumerate()
        .find_map(|(index, (m, pattern, _))| {
            if *m != method {
                return None;
            }
            matches(pattern, path).map(|params| (index, params))
        })
}

/// The parameter values when `path` matches the route `pattern` (`AP6.24`).
#[must_use]
pub fn matches<'a>(pattern: &str, path: &'a str) -> Option<Vec<&'a str>> {
    let (mut want, mut have) = (pattern.split('/'), path.split('/'));
    let mut params = Vec::new();
    loop {
        match (want.next(), have.next()) {
            (None, None) => return Some(params),
            (Some(w), Some(h))
                if w.starts_with(':')
                    && !h.is_empty()
                    && h.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "-_$:".contains(c)) =>
            {
                params.push(h);
            }
            (Some(w), Some(h)) if w == h && !w.starts_with(':') => {}
            _ => return None,
        }
    }
}

/// The scope a route needs (`AP6.25`, `AP6.26`).
///
/// # Panics
///
/// Never: the scope built is always well formed.
#[must_use]
pub fn needed_scope(pattern: &str, params: &[&str], method: &str) -> Scope {
    let mut parts: Vec<&str> = pattern.split('/').collect();
    let mut operation = None;
    if parts.last().is_some_and(|p| p.contains('$')) {
        operation = parts.pop();
    }
    let mut instance = None;
    if parts.last().is_some_and(|p| p.starts_with(':')) {
        instance = params.last().copied();
        parts.pop();
    }
    let resource = parts
        .last()
        .filter(|p| !p.is_empty() && **p != "api")
        .copied()
        .unwrap_or("*");
    let permission = operation.unwrap_or(match method {
        "GET" if instance.is_some_and(|i| !i.is_empty() && i != "0") => "r",
        "GET" => "s",
        "POST" => "c",
        "PUT" | "PATCH" => "u",
        _ => "d",
    });
    Scope::parse(&format!("user/{resource}.{permission}")).expect("a well-formed scope")
}

/// Whether the token's scopes name `resource` only in the `patient`
/// context (`HttpRestRequest::buildResourceScopeContexts`, `AP6.26`).
#[must_use]
pub fn patient_only(scopes: &[String], resource: &str) -> bool {
    let contexts: Vec<String> = scopes
        .iter()
        .filter_map(|s| Scope::parse(s).ok())
        .filter(|s| s.resource() == Some(resource) && !resource.is_empty())
        .map(|s| s.context().to_owned())
        .filter(|c| ["patient", "user", "system"].contains(&c.as_str()))
        .collect();
    !contexts.is_empty() && contexts.iter().all(|c| c == "patient")
}

/// A standard API request as the routes read it.
struct Call<'a> {
    /// The method.
    method: &'a Method,
    /// The path from `/api`.
    path: &'a str,
    /// The site.
    site: &'a str,
    /// The raw query string.
    query: Option<&'a str>,
    /// The body.
    body: &'a [u8],
    /// The token's user.
    username: &'a str,
    /// The `Content-Type` header.
    content_type: Option<&'a str>,
    /// The site's keys and directory.
    site_keys: &'a SiteKeys,
    /// The service run asked for, started after the request's transaction.
    run: &'a std::sync::OnceLock<api_services::Run>,
}

/// The token's user and scopes, once the bearer check passes.
#[derive(Debug, Clone)]
pub(crate) struct Caller {
    /// `users.id`.
    user_id: i64,
    /// `users`, `system`, or `patient`.
    pub(crate) role: &'static str,
    /// The staff user's username, for the ACL.
    pub(crate) username: String,
    /// The user's group.
    group: String,
    /// The token's client.
    client_id: String,
    /// The token's id, `jti`.
    pub(crate) token_id: String,
    /// The token's user, `sub`: a uuid.
    pub(crate) subject: String,
    /// The token's scopes.
    pub(crate) scopes: Vec<String>,
    /// The address book entry the client is limited to (`AP6.15`).
    pub(crate) entry: Option<Uuid>,
}

impl Caller {
    /// The token's client.
    pub(crate) fn client(&self) -> &str {
        &self.client_id
    }

    /// The caller as the audit event of a request for `resource` names them.
    pub(crate) fn who(&self, resource: String) -> Who {
        Who {
            user_id: self.user_id,
            username: self.username.clone(),
            group: self.group.clone(),
            client_id: self.client_id.clone(),
            resource,
        }
    }
}

/// A request as the bearer check reads it.
struct Bearer<'a> {
    /// The method.
    method: &'a str,
    /// The `Authorization` header, if sent.
    header: Option<&'a str>,
    /// The path after `/apis`, the site first.
    path: &'a str,
    /// The caller's address, for the audit log.
    ip: &'a str,
}

/// PHP's `\s`.
fn php_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0B' | '\x0C' | '\r')
}

/// The token in an `Authorization` header (`AP6.12`).
#[must_use]
pub fn bearer_token(header: &str) -> &str {
    let rest = header.trim_start_matches(php_space);
    let token = rest
        .strip_prefix("Bearer")
        .and_then(|after| {
            let c = after.chars().next().filter(|c| php_space(*c))?;
            Some(&after[c.len_utf8()..])
        })
        .unwrap_or(header);
    token.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\0' | '\x0B'))
}

/// A claim as a number of seconds: a JSON number, or a numeric string.
fn seconds(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// The claims of `jwt`, when it is a JWT this server signed whose times
/// hold at `now` within the leeway (`AP6.12`).
#[must_use]
pub fn bearer_claims(keys: &OauthKeys, jwt: &str, now: f64) -> Option<Map<String, Value>> {
    let mut parts = jwt.split('.');
    let (Some(head), Some(payload), Some(signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let header: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(head).ok()?).ok()?;
    if header.get("alg").and_then(Value::as_str) != Some("RS256") {
        return None;
    }
    let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
    if !keys
        .verifier
        .verify_rs256(format!("{head}.{payload}").as_bytes(), &signature)
    {
        return None;
    }
    let Value::Object(claims) =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?
    else {
        return None;
    };
    for name in ["iat", "nbf"] {
        if let Some(value) = claims.get(name)
            && seconds(value)? > now + LEEWAY
        {
            return None;
        }
    }
    if let Some(value) = claims.get("exp")
        && seconds(value)? <= now - LEEWAY
    {
        return None;
    }
    Some(claims)
}

/// A claim as PHP reads it into a string; empty when missing.
fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// The client claim: `aud`, a one-element list read as its element.
fn audience(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(Value::Array(list)) if list.len() == 1 => match &list[0] {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            _ => None,
        },
        _ => None,
    }
}

fn unix_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// `addressBookClientMayCall` (`AP6.15`): whether a client limited to an
/// address book entry may ask for `path`, the site first.
fn entry_may_call(method: &str, path: &str) -> bool {
    let mut parts = path.split('/').skip(2);
    let asked = (parts.next(), parts.next(), parts.next(), parts.next());
    match (method, asked) {
        ("GET", (Some("fhir"), Some("Task" | "ServiceRequest"), None, None)) => true,
        ("GET", (Some("fhir"), Some("Task" | "ServiceRequest"), Some(id), None))
        | ("PUT", (Some("fhir"), Some("Task"), Some(id), None)) => !id.is_empty(),
        _ => false,
    }
}

/// The bearer check (`AP6.12`–`AP6.20`): `Ok` when the request may go on
/// to its route, else the refusal.
async fn authorize(
    conn: &mut PgConnection,
    keys: &OauthKeys,
    request: &Bearer<'_>,
) -> Result<Caller, Response> {
    let db = failed;
    let denied = |code| failure(StatusCode::UNAUTHORIZED, DENIED, code);
    let jwt = request.header.map(bearer_token).ok_or_else(|| denied(0))?;
    let claims = bearer_claims(keys, jwt, unix_now()).ok_or_else(|| denied(0))?;
    let (token_id, user) = (text(claims.get("jti")), text(claims.get("sub")));
    if token_id.is_empty() || token_id == "0" || user.is_empty() || user == "0" {
        return Err(failure(StatusCode::BAD_REQUEST, NO_ATTRIBUTES, 0));
    }
    if api_access::revoked(conn, &token_id).await.map_err(db)? {
        return Err(denied(9));
    }
    let client_id = audience(claims.get("aud")).ok_or_else(|| denied(9))?;
    let client = api_access::client(conn, &client_id)
        .await
        .map_err(db)?
        .filter(|c| c.enabled)
        .ok_or_else(|| denied(9))?;
    if client.address_book.is_some() && !entry_may_call(request.method, request.path) {
        return Err(failure(StatusCode::FORBIDDEN, ADDRESS_BOOK, 0));
    }
    if !openemr_db::oauth_tokens::trusted(conn, &client_id, &user)
        .await
        .map_err(db)?
    {
        return Err(failure(StatusCode::BAD_REQUEST, NOT_TRUSTED, 0));
    }
    current(conn, request, &token_id, &client_id, &user).await?;
    let account = match Uuid::parse_str(&user) {
        Ok(uuid) => api_access::account(conn, uuid).await.map_err(db)?,
        Err(_) => None,
    };
    let account = account.ok_or_else(|| failure(StatusCode::BAD_REQUEST, "", 0))?;
    if let Account::Staff { active: false, .. } = &account
        && account.role() == "users"
    {
        return Err(denied(9));
    }
    let scopes: Vec<&str> = claims
        .get("scopes")
        .and_then(Value::as_array)
        .map_or_default(|list| list.iter().filter_map(Value::as_str).collect());
    let api = request.path.contains("/api/");
    if (api && !scopes.contains(&"api:oemr"))
        || (request.path.contains("/portal/") && !scopes.contains(&"api:port"))
        || (api && account.role() != "users")
    {
        return Err(failure(StatusCode::FORBIDDEN, NO_PERMISSION, 0));
    }
    if let Account::Staff { username, .. } = &account
        && account.role() == "users"
        && api_access::group(conn, username)
            .await
            .map_err(db)?
            .is_none()
    {
        return Err(failure(StatusCode::UNAUTHORIZED, "", 0));
    }
    let (user_id, username) = match &account {
        Account::Staff { id, username, .. } => (*id, username.clone()),
        Account::Patient { .. } => (0, String::new()),
    };
    let group = api_access::group(conn, &username).await.map_err(db)?;
    Ok(Caller {
        user_id,
        role: account.role(),
        username,
        group: group.unwrap_or_default(),
        client_id,
        token_id,
        subject: user,
        scopes: scopes.iter().map(|s| (*s).to_owned()).collect(),
        entry: client.address_book,
    })
}

/// The token's row exists and has not expired, audited either way (`AP6.17`).
async fn current(
    conn: &mut PgConnection,
    request: &Bearer<'_>,
    token_id: &str,
    client_id: &str,
    user: &str,
) -> Result<(), Response> {
    let db = failed;
    let ip = request.ip;
    let (success, comments) = match api_access::expired(conn, token_id, client_id, user)
        .await
        .map_err(db)?
    {
        None => (
            false,
            format!("API failure: {ip}. Token not found for client[{client_id}] and user {user}."),
        ),
        Some(true) => (
            false,
            format!("API failure: {ip}. Token expired for client[{client_id}] and user {user}."),
        ),
        Some(false) => (
            true,
            format!(
                "API success: {ip}. Token successfully used for client[{client_id}] and user {user}."
            ),
        ),
    };
    openemr_db::audit::new_event(conn, "api", "", "", success, &comments)
        .await
        .map_err(db)?;
    if success {
        return Ok(());
    }
    let mut refused = failure(StatusCode::UNAUTHORIZED, EXPIRED, 0);
    refused.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        header::HeaderValue::from_static("Bearer"),
    );
    Err(refused)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bearer_prefix_is_removed_as_league_does() {
        assert_eq!(bearer_token("Bearer abc"), "abc");
        assert_eq!(bearer_token("  Bearer\tabc  "), "abc");
        assert_eq!(bearer_token("Bearerabc"), "Bearerabc");
        assert_eq!(bearer_token("Basic abc"), "Basic abc");
        assert_eq!(bearer_token("abc"), "abc");
    }

    #[test]
    fn route_patterns_match_one_segment_per_parameter() {
        assert_eq!(
            matches("/api/patient/:puuid", "/api/patient/x"),
            Some(vec!["x"])
        );
        assert_eq!(matches("/api/patient/:puuid", "/api/patient/"), None);
        assert_eq!(matches("/api/patient/:puuid", "/api/patient/x/y"), None);
        assert_eq!(
            matches("/api/patient/:puuid", "/api/patient/a.b"),
            None,
            "AP6.24"
        );
        assert_eq!(matches("/api/version", "/api/versions"), None);
        assert_eq!(matches("/api/version", "/api/:version"), None);
    }

    #[test]
    fn routes_resolve_in_table_order() {
        let swap = "/api/patient/p/insurance/$swap-insurance";
        let (index, params) = resolve("GET", swap).expect("a route");
        assert_eq!(
            (ROUTES[index].1, params),
            ("/api/patient/:puuid/insurance/$swap-insurance", vec!["p"])
        );
        assert!(resolve("PATCH", "/api/facility/f").is_none());
        let (index, _) = resolve("POST", "/api/background_service/$run").expect("route 100");
        assert_eq!(ROUTES[index].1, "/api/background_service/$run");
    }

    #[test]
    fn the_scope_a_route_needs() {
        let needed = |method, path: &str| {
            let (index, params) = resolve(method, path).expect(path);
            needed_scope(ROUTES[index].1, &params, method)
                .identifier()
                .to_owned()
        };
        assert_eq!(needed("GET", "/api/patient"), "user/patient.s");
        assert_eq!(needed("GET", "/api/patient/p1"), "user/patient.r");
        assert_eq!(
            needed("GET", "/api/patient/0"),
            "user/patient.s",
            "\"0\" is empty to PHP"
        );
        assert_eq!(needed("POST", "/api/patient"), "user/patient.c");
        assert_eq!(needed("PUT", "/api/patient/p1"), "user/patient.u");
        assert_eq!(
            needed("GET", "/api/patient/p/encounter/e"),
            "user/encounter.r"
        );
        assert_eq!(
            needed("DELETE", "/api/patient/p/allergy/a"),
            "user/allergy.d"
        );
        assert_eq!(
            needed("GET", "/api/patient/p/insurance/$swap-insurance"),
            "user/insurance.$swap-insurance"
        );
        assert_eq!(
            needed("GET", "/api/patient/p/insurance/i/$reopen-charges"),
            "user/insurance.$reopen-charges"
        );
        assert_eq!(
            needed("POST", "/api/background_service/$run"),
            "user/background_service.$run"
        );
        assert_eq!(needed("GET", "/api/list/races"), "user/list.r");
    }

    #[test]
    fn patient_only_resources_are_patient_requests() {
        let scopes = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(patient_only(&scopes(&["patient/patient.read"]), "patient"));
        assert!(!patient_only(
            &scopes(&["patient/patient.read", "user/patient.read"]),
            "patient"
        ));
        assert!(!patient_only(&scopes(&["user/patient.read"]), "patient"));
        assert!(!patient_only(&scopes(&["openid", "api:oemr"]), "patient"));
        assert!(!patient_only(
            &scopes(&["patient/encounter.read"]),
            "patient"
        ));
    }

    /// AP6.6: what these routes do for a patient's request is never reached,
    /// as no scope makes one.
    #[test]
    fn no_patient_scope_reaches_the_patient_scope_routes() {
        let marked: Vec<&str> = include_str!("../../spec/api/index.md")
            .lines()
            .filter(|line| line.starts_with("| ") && line.contains("patient scope (`AP6.6`)"))
            .map(|line| line.split('`').nth(3).expect("path"))
            .collect();
        assert_eq!(marked.len(), 4, "{marked:?}");
        let offered = openemr_core::oauth::server_scopes(true);
        for path in marked {
            assert!(ROUTES.iter().any(|(_, p, _)| *p == path), "{path}");
            let needed = needed_scope(path, &["1", "1"], "GET");
            let resource = needed.resource().expect("resource");
            let of_patients = format!("patient/{resource}.");
            assert!(
                !offered.iter().any(|s| s.starts_with(&of_patients)),
                "{path}"
            );
            assert!(offered.contains(&format!("user/{resource}.read")), "{path}");
        }
    }

    #[test]
    fn sites_are_checked_before_tokens() {
        assert!(site_served("default"));
        assert!(!site_served(""));
        assert!(!site_served("nosite"));
        assert!(!site_served("de fault"));
    }

    #[test]
    fn the_client_claim_is_a_string_or_a_list_of_one() {
        assert_eq!(audience(Some(&json!("c"))).as_deref(), Some("c"));
        assert_eq!(audience(Some(&json!(["c"]))).as_deref(), Some("c"));
        assert_eq!(audience(Some(&json!(["c", "d"]))), None);
        assert_eq!(audience(Some(&json!(""))), None);
        assert_eq!(audience(None), None);
    }

    #[test]
    fn the_route_table_is_the_specs() {
        let spec = include_str!("../../spec/api/index.md");
        let rows: Vec<(String, String, String)> = spec
            .lines()
            .filter_map(|line| {
                let cells: Vec<&str> = line.split(" | ").collect();
                (line.starts_with("| ") && cells.len() > 3 && cells[0][2..].parse::<u32>().is_ok())
                    .then(|| {
                        let acl = if cells[3].starts_with("none") {
                            String::new()
                        } else {
                            cells[3]
                                .split(" and ")
                                .map(|c| c.trim_matches('`'))
                                .collect::<Vec<_>>()
                                .join(";")
                        };
                        (
                            cells[1].trim_matches('`').to_owned(),
                            cells[2].trim_matches('`').to_owned(),
                            acl,
                        )
                    })
            })
            .collect();
        let ours: Vec<(String, String, String)> = ROUTES
            .iter()
            .map(|(m, p, a)| ((*m).to_owned(), (*p).to_owned(), (*a).to_owned()))
            .collect();
        assert_eq!(rows, ours);
    }
}

/// Properties over random input (the `tasks.md` "Fuzzing" item): a bearer
/// token comes from anyone, and only one this server signed, in its time,
/// may pass (`AP6.12`, `AC4.139`).
#[cfg(test)]
mod properties {
    use super::bearer_claims;
    use crate::oauth_introspect::verified;
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use openemr_auth::oauth_keys::{Signer, Verifier, new_key_pair};
    use openemr_db::oauth_keys::OauthKeys;
    use proptest::prelude::*;
    use serde_json::{Value, json};
    use std::sync::LazyLock;

    const NOW: u64 = 1_800_000_000;

    static KEYS: LazyLock<OauthKeys> = LazyLock::new(|| {
        let (private, public) = new_key_pair("synthetic passphrase").expect("pair");
        OauthKeys {
            signer: Signer::from_encrypted_pem(&private, "synthetic passphrase").expect("signer"),
            verifier: Verifier::from_pem(&public).expect("verifier"),
            encryption_key: String::new(),
        }
    });

    fn signed(header: &str, claims: &Value) -> String {
        let head = URL_SAFE_NO_PAD.encode(header);
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims).expect("json"));
        let input = format!("{head}.{payload}");
        let signature = URL_SAFE_NO_PAD.encode(KEYS.signer.sign_rs256(input.as_bytes()));
        format!("{input}.{signature}")
    }

    fn now() -> f64 {
        f64::from(u32::try_from(NOW).expect("fits"))
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn no_made_up_token_passes(token in ".{0,64}|[A-Za-z0-9_-]{0,40}\\.[A-Za-z0-9_-]{0,40}\\.[A-Za-z0-9_-]{0,40}") {
            prop_assert!(bearer_claims(&KEYS, &token, now()).is_none());
            prop_assert!(verified(&KEYS, &token, NOW).is_none());
        }

        #[test]
        fn a_signed_token_passes_in_its_time(jti in "[a-f0-9]{8,40}", ahead in 61u64..100_000) {
            let claims = json!({"jti": jti, "sub": "u", "iat": NOW, "exp": NOW + ahead});
            let token = signed(r#"{"typ":"JWT","alg":"RS256"}"#, &claims);
            let read = bearer_claims(&KEYS, &token, now()).expect("signed and current");
            prop_assert_eq!(Value::Object(read), claims.clone());
            prop_assert!(verified(&KEYS, &token, NOW).is_some());
        }

        #[test]
        fn an_expired_token_is_refused(ago in 61u64..100_000) {
            let claims = json!({"jti": "j", "sub": "u", "exp": NOW - ago});
            let token = signed(r#"{"alg":"RS256"}"#, &claims);
            prop_assert!(bearer_claims(&KEYS, &token, now()).is_none());
            prop_assert!(verified(&KEYS, &token, NOW).is_none());
        }

        #[test]
        fn any_change_to_a_signed_token_is_refused(at in any::<prop::sample::Index>(), to in "[A-Za-z0-9_.-]") {
            let token = signed(r#"{"alg":"RS256"}"#, &json!({"jti": "j", "sub": "u", "exp": NOW + 3600}));
            let i = at.index(token.len());
            prop_assume!(token[i..=i] != to);
            let changed = format!("{}{to}{}", &token[..i], &token[i + 1..]);
            prop_assert!(bearer_claims(&KEYS, &changed, now()).is_none());
            prop_assert!(verified(&KEYS, &changed, NOW).is_none());
        }

        #[test]
        fn only_rs256_is_accepted(alg in "none|HS256|RS384|RS512|ES256|rs256|") {
            let header = json!({"alg": alg}).to_string();
            let token = signed(&header, &json!({"jti": "j", "sub": "u", "exp": NOW + 3600}));
            prop_assert!(bearer_claims(&KEYS, &token, now()).is_none());
            prop_assert!(verified(&KEYS, &token, NOW).is_none());
        }
    }

    /// `AP6.15`: of every route, a client limited to an address book entry
    /// may read Tasks and referrals and update a Task.
    #[test]
    fn an_address_book_client_has_five_routes() {
        let may = |method: &str, path: &str| super::entry_may_call(method, path);
        for method in ["GET", "PUT", "POST", "DELETE", "HEAD", "PATCH"] {
            for kind in ["Task", "ServiceRequest", "Patient", "$export", "Binary"] {
                let own = ["Task", "ServiceRequest"].contains(&kind);
                let all = format!("/default/fhir/{kind}");
                assert_eq!(may(method, &all), method == "GET" && own, "{method} {all}");
                let one = format!("{all}/x");
                let allowed = method == "GET" && own || method == "PUT" && kind == "Task";
                assert_eq!(may(method, &one), allowed, "{method} {one}");
                assert!(!may(method, &format!("{one}/$export")), "{method} {one}");
            }
        }
        for path in [
            "/default/api/Task",
            "/default/fhir/Task/",
            "/default/fhir",
            "/fhir/Task",
            "",
        ] {
            assert!(!may("GET", path), "{path}");
        }
    }
}
