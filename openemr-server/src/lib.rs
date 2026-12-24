//! The openemr-rust HTTP service.
//!
//! An Axa application (`W0.18`): Axa supplies the middleware stack, the
//! `/_health/live`, `/_health/ready`, and `/_health/startup` probes
//! (`OS1.2`), and RFC 9457 problem documents for every error. With a web
//! directory, it also serves the `openemr-web` build (`OS1.8`).
//!
//! `src/main.rs` assembles the service: configuration from the
//! environment, the database checked and migrated, sessions, then
//! [`router`]. The web build never answers under a path the service owns:
//!
//! ```
//! use openemr_server::is_reserved;
//!
//! assert!(is_reserved("/apis/default/api/patient"));
//! assert!(is_reserved("/_health"));
//! assert!(!is_reserved("/patients"));
//! assert!(!is_reserved("/apiserver")); // a prefix counts only as a whole segment
//! ```

pub mod api;
pub mod api_appointments;
pub mod api_conditions;
pub mod api_documents;
pub mod api_drugs;
pub mod api_employers;
pub mod api_encounters;
pub mod api_immunizations;
pub mod api_insurance_companies;
pub mod api_insurance_policies;
pub mod api_issues;
pub mod api_log;
pub mod api_log_redact;
pub mod api_notes;
pub mod api_patients;
pub mod api_prescriptions;
pub mod api_procedures;
pub mod api_records;
pub mod api_reopen;
pub mod api_sensitivity;
pub mod api_services;
pub mod api_soap;
pub mod api_validate;
pub mod api_vitals;
pub mod assertion;
pub mod audit;
pub mod auth;
pub mod authorize;
mod care_plan_forms;
mod client_keys;
pub mod fhir;
mod fhir_allergy;
mod fhir_allergy_write;
mod fhir_appointment;
mod fhir_appointment_write;
mod fhir_binary;
pub mod fhir_capability;
mod fhir_care_plan;
mod fhir_care_plan_write;
mod fhir_care_team;
mod fhir_care_team_write;
mod fhir_condition;
mod fhir_condition_write;
mod fhir_context;
mod fhir_coverage;
mod fhir_coverage_write;
mod fhir_device;
mod fhir_device_write;
mod fhir_dispense;
mod fhir_document;
mod fhir_encounter;
mod fhir_encounter_write;
mod fhir_generic_write;
mod fhir_goal;
mod fhir_goal_write;
mod fhir_group;
mod fhir_immunization;
mod fhir_immunization_write;
mod fhir_location;
mod fhir_media;
mod fhir_medication;
mod fhir_medication_request;
mod fhir_medication_request_write;
mod fhir_medication_write;
mod fhir_observation;
mod fhir_observation_write;
mod fhir_organization;
mod fhir_organization_write;
pub mod fhir_patient;
mod fhir_patient_write;
mod fhir_person;
mod fhir_person_write;
mod fhir_practitioner;
mod fhir_practitioner_write;
mod fhir_procedure;
mod fhir_provenance;
mod fhir_questionnaire;
mod fhir_questionnaire_response;
mod fhir_related_person;
mod fhir_related_person_write;
mod fhir_report;
mod fhir_revinclude;
mod fhir_role;
mod fhir_role_write;
pub mod fhir_search;
mod fhir_service_request;
mod fhir_service_request_write;
mod fhir_specimen;
mod fhir_task;
mod fhir_task_write;
mod fhir_unsupported;
mod fhir_value_set;
mod fhir_vitals_write;
mod fhir_write;
pub mod jwks_fetch;
pub mod launch;
pub mod mail;
mod media_type;
pub mod mfa;
pub mod oauth;
pub mod oauth_consent;
pub mod oauth_introspect;
pub mod oauth_login;
pub mod oauth_logout;
pub mod oauth_patient;
pub mod oauth_token;
pub mod registration;
mod search_values;
pub mod smart_style;
mod turns;
mod work;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use axa::config::Defaults;
use axa::routes::AppRoutes;
use axa::{AppContext, Result};
use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse as _, Response};
use tower::ServiceExt as _;
use tower_http::services::{ServeDir, ServeFile};

/// The database name stem Axa uses when `DB_URL` is unset: `openemr` in
/// development, `openemr_test` under test.
pub const DATABASE_STEM: &str = "openemr";

/// The environment variable naming the `openemr-web` build directory
/// (`OS1.8`).
pub const WEB_DIR_VAR: &str = "OPENEMR_WEB_DIR";

/// The single-page fallback file the `openemr-web` build writes.
pub const SPA_FALLBACK: &str = "200.html";

/// Path prefixes that belong to the service, never to the web app
/// (`OS1.8`).
pub const RESERVED_PREFIXES: [&str; 5] = ["/apis", "/oauth2", "/_health", "/auth", "/audit"];

/// This service's Axa defaults.
#[must_use]
pub fn defaults() -> Defaults {
    Defaults {
        database: DATABASE_STEM,
        ..Defaults::default()
    }
}

/// The service's router: Axa's health probes, the API routes as they are
/// specified, sign-in under `/auth` when `sessions` is given (`AC4.41`),
/// and, when `web_dir` is given, the web app (`OS1.8`).
///
/// # Errors
///
/// When Axa cannot assemble the application from `ctx`'s configuration.
pub fn router(
    ctx: AppContext,
    web_dir: Option<&Path>,
    sessions: Option<&auth::Sessions>,
) -> Result<Router> {
    let web = web_dir.map(|dir| {
        ServeDir::new(dir)
            .append_index_html_on_directories(true)
            .fallback(ServeFile::new(dir.join(SPA_FALLBACK)))
    });
    let mut app_routes = AppRoutes::with_default_routes()
        .add_route(oauth::routes())
        .add_route(api::routes())
        .add_route(fhir::routes());
    if sessions.is_some() {
        app_routes = app_routes.add_route(auth::routes());
        app_routes = app_routes.add_route(audit::routes());
    }
    let sessions = sessions.cloned();
    let audit_ctx = ctx.clone();
    app_routes.into_app_with(ctx, move |router| {
        // Under the session layer, so that its `AU5.13` row comes first.
        let router = router.layer(axum::middleware::from_fn_with_state(
            audit_ctx.clone(),
            api_log::oauth,
        ));
        let router = match &sessions {
            Some(sessions) => auth::layer(router, sessions, audit_ctx.clone())
                .layer(axum::Extension(oauth::Keys::new(sessions.site.clone()))),
            None => router,
        };
        Ok(match web {
            None => router,
            Some(web) => router.fallback(move |request: Request| {
                let web = web.clone();
                async move { serve_web(web, request).await }
            }),
        })
    })
}

async fn serve_web(web: ServeDir<ServeFile>, request: Request) -> Response {
    if is_reserved(request.uri().path()) {
        return axa::Error::NotFound.into_response();
    }
    let mut response = match web.oneshot(request).await {
        Ok(response) => response.map(Body::new),
        Err(never) => match never {},
    };
    // No page of the interface is shown in another site's frame (`OS1.11`).
    let headers = response.headers_mut();
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("frame-ancestors 'none'"),
    );
    response
}

/// Whether `path` is under a reserved prefix: equal to it, or below it.
#[must_use]
pub fn is_reserved(path: &str) -> bool {
    RESERVED_PREFIXES.iter().any(|prefix| {
        path.strip_prefix(prefix)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// Read [`WEB_DIR_VAR`] through `lookup` and check it (`OS1.8`).
///
/// Unset is `None`. Set, it must name a directory holding
/// [`SPA_FALLBACK`].
///
/// # Errors
///
/// A message naming the variable, never its value, when it is set but empty,
/// names no directory, or the directory has no [`SPA_FALLBACK`].
pub fn web_dir_from(
    lookup: &impl Fn(&str) -> Option<OsString>,
) -> std::result::Result<Option<PathBuf>, String> {
    let Some(raw) = lookup(WEB_DIR_VAR) else {
        return Ok(None);
    };
    if raw.is_empty() {
        return Err(format!(
            "{WEB_DIR_VAR} is set but empty; give it the openemr-web build directory, or unset it"
        ));
    }
    let dir = PathBuf::from(raw);
    if !dir.is_dir() {
        return Err(format!("{WEB_DIR_VAR} does not name a directory"));
    }
    if !dir.join(SPA_FALLBACK).is_file() {
        return Err(format!(
            "{WEB_DIR_VAR} names a directory without {SPA_FALLBACK}; build openemr-web first"
        ));
    }
    Ok(Some(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_prefixes_match_whole_segments_only() {
        for path in [
            "/apis",
            "/apis/default/api/patient",
            "/oauth2/default/token",
            "/_health/live",
            "/audit/tamper",
        ] {
            assert!(is_reserved(path), "{path}");
        }
        for path in [
            "/",
            "/apisx",
            "/patients/1",
            "/oauth2x",
            "/_healthy",
            "/auditx",
            "/reports/audit-tamper",
        ] {
            assert!(!is_reserved(path), "{path}");
        }
    }

    #[test]
    fn unset_serves_no_interface() {
        assert_eq!(web_dir_from(&|_| None), Ok(None));
    }

    #[test]
    fn empty_missing_and_unbuilt_directories_are_refused_by_name() {
        let empty = web_dir_from(&|_| Some(OsString::new())).unwrap_err();
        assert!(empty.contains(WEB_DIR_VAR), "{empty}");

        let missing =
            web_dir_from(&|_| Some(OsString::from("/no/such/openemr-web/build"))).unwrap_err();
        assert!(missing.contains(WEB_DIR_VAR), "{missing}");
        assert!(
            !missing.contains("/no/such"),
            "never quotes the value: {missing}"
        );

        let unbuilt = tempfile::tempdir().expect("tempdir");
        let path = unbuilt.path().as_os_str().to_owned();
        let error = web_dir_from(&|_| Some(path.clone())).unwrap_err();
        assert!(error.contains(SPA_FALLBACK), "{error}");
    }

    #[test]
    fn a_built_directory_is_accepted() {
        let built = tempfile::tempdir().expect("tempdir");
        std::fs::write(built.path().join(SPA_FALLBACK), "<!doctype html>").expect("write");
        let path = built.path().as_os_str().to_owned();
        assert_eq!(
            web_dir_from(&|_| Some(path.clone())),
            Ok(Some(built.path().to_path_buf()))
        );
    }
}
