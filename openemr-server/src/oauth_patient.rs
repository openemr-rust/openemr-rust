//! Standalone patient selection (`AC4.171`–`AC4.173`), from OpenEMR's
//! `SMARTAuthorizationController` and `PatientContextSearchController`.

use std::fmt::Write as _;

use axa::AppContext;
use axa::error::{Error, Result};
use axa_web_session::{Session, SessionPgPool};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use openemr_core::access::Wanted;
use openemr_db::patient_search::{self, Listed};
use openemr_db::translation::xl;
use sqlx::PgConnection;
use sqlx::types::Uuid;

use crate::auth::session_language;
use crate::authorize::{Held, form_encode};
use crate::oauth::{HELD_KEY, SITE, served};
use crate::oauth_consent::access_denied;
use crate::oauth_login::{BOUND_KEY, Bound, escape, html};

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

async fn may_see_patients(conn: &mut PgConnection, bound: &Bound) -> Result<bool> {
    openemr_db::access::check(conn, &bound.username, "patients", "demo", Wanted::Any)
        .await
        .map_err(Error::wrap)
}

/// `GET smart/patient-select` (`AC4.171`, `AC4.172`).
///
/// # Errors
///
/// A database failure before the page is begun.
pub async fn select(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    session: Session<SessionPgPool>,
    Query(query): Query<Vec<(String, String)>>,
) -> Result<Response> {
    if let Err(refused) = served(&ctx, &site).await? {
        return Ok(refused);
    }
    let Some((held, bound)) = signed_in(&session) else {
        tracing::error!("patient selection: the user has not signed in");
        return Ok(StatusCode::UNAUTHORIZED.into_response());
    };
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
    let mut conn = ctx.db.acquire().await?;
    if !may_see_patients(&mut conn, &bound).await? {
        tracing::error!(
            user = bound.username,
            "patient selection refused: no access to patients"
        );
        return Ok(no_access(&session, &held));
    }
    let limit = i64::try_from(MAX_RESULTS + 1).unwrap_or(i64::MAX);
    let (mut patients, mut error) =
        match patient_search::search(&mut conn, fname, mname, lname, limit).await {
            Ok(found) => (found, field("error").unwrap_or_default().to_owned()),
            Err(failure) => {
                tracing::error!(%failure, "patient selection failed");
                (Vec::new(), LOAD_FAILED.to_owned())
            }
        };
    let more = patients.len() > MAX_RESULTS;
    patients.truncate(MAX_RESULTS);
    if !error.is_empty() {
        error = escape(&error);
    }
    let lang = session_language(&session);
    let csrf = escape(&axa_web_session::csrf_token(&session));
    let page = Page {
        fname,
        mname,
        lname,
        more,
        error: &error,
        csrf: &csrf,
    };
    let body = page.render(&mut conn, lang, &patients).await?;
    Ok(html(StatusCode::OK, body))
}

/// The page's values.
struct Page<'a> {
    fname: Option<&'a str>,
    mname: Option<&'a str>,
    lname: Option<&'a str>,
    more: bool,
    error: &'a str,
    csrf: &'a str,
}

impl Page<'_> {
    async fn render(
        &self,
        conn: &mut PgConnection,
        lang: i32,
        patients: &[Listed],
    ) -> Result<String> {
        let mut t = async |s: &str| -> Result<String> {
            Ok(escape(&xl(conn, lang, s).await.map_err(Error::wrap)?))
        };
        let title = t("OpenEMR Authorization").await?;
        let heading = t("Patient Selection").await?;
        let mut body = String::new();
        if !self.error.is_empty() {
            let _ = writeln!(body, "<p role=\"alert\">{}</p>", self.error);
        }
        let _ = writeln!(
            body,
            "<form method=\"get\" action=\"/oauth2/{SITE}/smart/patient-select\">\n\
             <label>{} <input name=\"search[fname]\" value=\"{}\"></label>\n\
             <label>{} <input name=\"search[mname]\" value=\"{}\"></label>\n\
             <label>{} <input name=\"search[lname]\" value=\"{}\"></label>\n\
             <button type=\"submit\">{}</button>\n</form>",
            t("First Name").await?,
            escape(self.fname.unwrap_or_default()),
            t("Middle Name").await?,
            escape(self.mname.unwrap_or_default()),
            t("Last Name").await?,
            escape(self.lname.unwrap_or_default()),
            t("Search").await?,
        );
        if patients.is_empty() {
            let _ = writeln!(body, "<p>{}</p>", t("No patients to select").await?);
        } else {
            if self.more {
                let _ = writeln!(
                    body,
                    "<p>{}</p>",
                    t("Too many search results found. Displaying a limited set of patients. Narrow your search results through the filters above.").await?
                );
            }
            let _ = writeln!(
                body,
                "<table>\n<thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th></th></tr></thead>\n<tbody>",
                t("Name").await?,
                t("DOB").await?,
                t("Sex").await?,
                t("Email").await?,
            );
            let choose = t("Select patient").await?;
            for patient in patients {
                let text = |v: &Option<String>| escape(v.as_deref().unwrap_or_default());
                let middle = patient
                    .mname
                    .as_deref()
                    .filter(|m| !m.is_empty())
                    .map_or_else(String::new, |m| format!(" {}", escape(m)));
                let _ = writeln!(
                    body,
                    "<tr><td>{}{middle} {}</td><td>{}</td><td>{}</td><td>{}</td><td>\
                     <form method=\"post\" action=\"/oauth2/{SITE}/smart/patient-select-confirm\">\
                     <input type=\"hidden\" name=\"csrf_token\" value=\"{}\">\
                     <button type=\"submit\" name=\"patient_id\" value=\"{}\">{choose}</button></form></td></tr>",
                    text(&patient.fname),
                    text(&patient.lname),
                    text(&patient.dob),
                    text(&patient.sex),
                    text(&patient.email),
                    self.csrf,
                    patient.uuid.map_or_default(|u| u.to_string()),
                );
            }
            body.push_str("</tbody>\n</table>\n");
        }
        Ok(format!(
            "<!doctype html>\n<html lang=\"en\">\n<head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{title}</title></head>\n<body>\n<main>\n<h1>{heading}</h1>\n{body}</main>\n</body>\n</html>\n"
        ))
    }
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
        format!(
            "{base}/smart/patient-select?error={}",
            form_encode(LOAD_FAILED)
        )
    };
    Ok((
        StatusCode::TEMPORARY_REDIRECT,
        [(header::LOCATION, location)],
    )
        .into_response())
}
