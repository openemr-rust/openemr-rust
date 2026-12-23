//! Standalone patient selection (`AC4.171`–`AC4.173`), from OpenEMR's
//! `SMARTAuthorizationController` and `PatientContextSearchController`.

use axa::AppContext;
use axa::error::{Error, Result};
use axa_web_session::{Session, SessionPgPool};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use openemr_core::access::Wanted;
use openemr_db::patient_search::{self, Listed};
use serde::Serialize;
use sqlx::PgConnection;
use sqlx::types::Uuid;

use crate::authorize::Held;
use crate::oauth::{HELD_KEY, served};
use crate::oauth_consent::access_denied;
use crate::oauth_login::{BOUND_KEY, Bound};

/// The session key of the patient chosen for the request (`AC4.173`).
pub const PATIENT_KEY: &str = "openemr.oauth2_patient";

/// How many patients the page lists (`PATIENT_SEARCH_MAX_RESULTS`).
pub const MAX_RESULTS: usize = 100;

const LOAD_FAILED: &str = "There was a server error in loading patients.  Contact your system administrator for assistance";

/// The request and its signed-in user, when both are held.
fn signed_in(session: &Session<SessionPgPool>) -> Option<(Held, Bound)> {
    Some((
        session.get::<Held>(HELD_KEY)?,
        session.get::<Bound>(BOUND_KEY)?,
    ))
}

/// End the request: no access to patients (`AC4.172`).
fn no_access(session: &Session<SessionPgPool>, held: &Held) -> Response {
    session.remove(HELD_KEY);
    session.remove(BOUND_KEY);
    if session.get::<String>(PATIENT_KEY).is_some() {
        session.remove(PATIENT_KEY);
    }
    access_denied(
        &held.answer_to,
        None,
        "No access to patient data for this user",
    )
}

/// Whether the signed-in user is still who signed in (`AC4.190`) and has
/// access to patients (`AC4.172`).
async fn may_see_patients(conn: &mut PgConnection, bound: &Bound) -> Result<bool> {
    if !bound.still_valid(conn).await.map_err(Error::wrap)? {
        return Ok(false);
    }
    openemr_db::access::check(conn, &bound.username, "patients", "demo", Wanted::Any)
        .await
        .map_err(Error::wrap)
}

/// The front end's page (`AC4.171`).
const SELECTION_PAGE: &str = "/oauth/patient";

/// The session key of a failure the page has yet to show (`AC4.186`).
const FAILURE_KEY: &str = "openemr.oauth2_patient_failure";

/// `GET smart/patient-select` (`AC4.171`, `AC4.172`).
///
/// # Errors
///
/// A database failure.
pub async fn select(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    session: Session<SessionPgPool>,
) -> Result<Response> {
    if let Err(refused) = served(&ctx, &site).await? {
        return Ok(refused);
    }
    let Some((held, bound)) = signed_in(&session) else {
        tracing::error!("patient selection: the user has not signed in");
        return Ok(StatusCode::UNAUTHORIZED.into_response());
    };
    let mut conn = ctx.db.acquire().await?;
    if !may_see_patients(&mut conn, &bound).await? {
        tracing::error!(
            user = bound.username,
            "patient selection refused: no access to patients"
        );
        return Ok(no_access(&session, &held));
    }
    Ok((
        StatusCode::SEE_OTHER,
        [
            (header::LOCATION, SELECTION_PAGE),
            (header::CACHE_CONTROL, "no-store"),
        ],
    )
        .into_response())
}

/// A patient as the page lists one (`AC4.171`).
#[derive(Debug, Serialize)]
struct ShownPatient {
    uuid: String,
    fname: String,
    mname: String,
    lname: String,
    email: String,
    dob: String,
    sex: String,
}

fn shown_patient(patient: Listed) -> ShownPatient {
    ShownPatient {
        uuid: patient.uuid.map_or_default(|u| u.to_string()),
        fname: patient.fname.unwrap_or_default(),
        mname: patient.mname.unwrap_or_default(),
        lname: patient.lname.unwrap_or_default(),
        email: patient.email.unwrap_or_default(),
        dob: patient.dob.unwrap_or_default(),
        sex: patient.sex.unwrap_or_default(),
    }
}

/// What the page shows (`AC4.186`).
#[derive(Debug, Serialize)]
struct Shown {
    csrf_token: String,
    patients: Vec<ShownPatient>,
    more: bool,
    message: Option<String>,
}

/// `GET smart/patient-select/state` (`AC4.186`).
///
/// # Errors
///
/// A database failure, no signed-in request, or no access to patients.
pub async fn state(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    session: Session<SessionPgPool>,
    Query(query): Query<Vec<(String, String)>>,
) -> Result<Response> {
    if let Err(refused) = served(&ctx, &site).await? {
        return Ok(refused);
    }
    let Some((_, bound)) = signed_in(&session) else {
        return Err(Error::NotFound);
    };
    let mut conn = ctx.db.acquire().await?;
    if !may_see_patients(&mut conn, &bound).await? {
        return Ok(StatusCode::FORBIDDEN.into_response());
    }
    let field = |name: &str| {
        query
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    let (fname, mname, lname) = (
        field("search[fname]"),
        field("search[mname]"),
        field("search[lname]"),
    );
    let mut message = session.get::<String>(FAILURE_KEY);
    session.remove(FAILURE_KEY);
    let limit = i64::try_from(MAX_RESULTS + 1).unwrap_or(i64::MAX);
    let mut patients = match patient_search::search(&mut conn, fname, mname, lname, limit).await {
        Ok(found) => found,
        Err(failure) => {
            tracing::error!(%failure, "patient selection failed");
            message = Some(LOAD_FAILED.to_owned());
            Vec::new()
        }
    };
    let more = patients.len() > MAX_RESULTS;
    patients.truncate(MAX_RESULTS);
    let shown = Shown {
        csrf_token: axa_web_session::csrf_token(&session),
        patients: patients.into_iter().map(shown_patient).collect(),
        more,
        message,
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], axum::Json(shown)).into_response())
}

/// `POST smart/patient-select-confirm` (`AC4.173`).
///
/// # Errors
///
/// A database failure.
pub async fn confirm(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    session: Session<SessionPgPool>,
    body: Bytes,
) -> Result<Response> {
    let settings = match served(&ctx, &site).await? {
        Ok(settings) => settings,
        Err(refused) => return Ok(refused),
    };
    let Some((held, bound)) = signed_in(&session) else {
        tracing::error!("patient selection: the user has not signed in");
        return Ok(StatusCode::UNAUTHORIZED.into_response());
    };
    let fields: Vec<(String, String)> = form_urlencoded::parse(&body).into_owned().collect();
    let field = |name: &str| {
        fields
            .iter()
            .find(|(k, _)| k == name)
            .map_or("", |(_, v)| v.as_str())
    };
    if !axa_web_session::csrf_verify(&session, field("csrf_token")) {
        tracing::error!("patient selection: invalid CSRF token");
        return Ok(StatusCode::UNAUTHORIZED.into_response());
    }
    let mut conn = ctx.db.acquire().await?;
    if !may_see_patients(&mut conn, &bound).await? {
        tracing::error!(
            user = bound.username,
            "patient selection refused: no access to patients"
        );
        return Ok(no_access(&session, &held));
    }
    let base = settings.base();
    let chosen = match Uuid::parse_str(field("patient_id")) {
        Ok(uuid) => patient_search::exists(&mut conn, uuid)
            .await
            .map_err(Error::wrap)?
            .then_some(uuid),
        Err(_) => None,
    };
    let location = if let Some(uuid) = chosen {
        session.set(PATIENT_KEY, uuid.to_string());
        format!("{base}/scope-authorize-confirm")
    } else {
        tracing::error!("patient selection: no such patient");
        session.set(FAILURE_KEY, LOAD_FAILED.to_owned());
        format!("{base}/smart/patient-select")
    };
    Ok((StatusCode::SEE_OTHER, [(header::LOCATION, location)]).into_response())
}
