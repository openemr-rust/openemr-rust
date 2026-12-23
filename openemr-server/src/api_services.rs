//! The standard API's background service routes (`AP6.119`–`AP6.123`), as
//! OpenEMR's `BackgroundServiceRestController` answers them.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::background::{self, Refused, Service};
use openemr_db::site_keys::SiteKeys;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::mail;

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The work was done.
    Executed,
    /// The service is off, or runs only when forced.
    Skipped,
    /// Another lease is live.
    AlreadyRunning,
    /// Its next run is still ahead.
    NotDue,
    /// It failed, or this server cannot do its work.
    Error,
}

impl Status {
    fn name(self) -> &'static str {
        match self {
            Self::Executed => "executed",
            Self::Skipped => "skipped",
            Self::AlreadyRunning => "already_running",
            Self::NotDue => "not_due",
            Self::Error => "error",
        }
    }

    fn code(self) -> StatusCode {
        match self {
            Self::Executed => StatusCode::OK,
            Self::Error => StatusCode::INTERNAL_SERVER_ERROR,
            Self::Skipped | Self::AlreadyRunning | Self::NotDue => StatusCode::CONFLICT,
        }
    }
}

fn shown(service: &Service) -> Value {
    json!({
        "name": service.name,
        "title": service.title,
        "active": service.active,
        "running": service.running,
        "execute_interval": service.execute_interval,
        "next_run": service.next_run,
    })
}

fn not_found() -> Response {
    let body = json!({"error": "Service not found"});
    (StatusCode::NOT_FOUND, Json(body)).into_response()
}

/// `GET /api/background_service` (`AP6.119`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(conn: &mut PgConnection) -> Result<Response, openemr_db::Error> {
    let all = background::services(conn, None).await?;
    Ok(Json(all.iter().map(shown).collect::<Vec<_>>()).into_response())
}

/// `GET /api/background_service/:name` (`AP6.119`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(conn: &mut PgConnection, name: &str) -> Result<Response, openemr_db::Error> {
    let found = background::services(conn, Some(name)).await?;
    Ok(found
        .first()
        .map_or_else(not_found, |service| Json(shown(service)).into_response()))
}

/// Do the work of the PHP function `function`; false when it fails or this
/// server cannot do it (`AP6.123`).
async fn work(function: &str, pool: &PgPool, site: &SiteKeys) -> bool {
    match function {
        "emailServiceRun" => match mail::run(pool, site).await {
            Ok(run) => {
                // By id only: the address and text may be patient information.
                if let Some((id, _)) = run.failed {
                    tracing::error!(
                        email_queue_id = id,
                        "email not sent; see email_queue.error_message"
                    );
                }
                true
            }
            Err(error) => {
                tracing::error!(%error, "email queue run failed");
                false
            }
        },
        _ => false,
    }
}

/// Run `service` if it may run now (`AP6.120`, `AP6.121`).
async fn run_one(pool: &PgPool, site: &SiteKeys, service: &Service, force: bool) -> Status {
    if !service.active || (service.execute_interval == 0 && !force) {
        return Status::Skipped;
    }
    let taken = async {
        let mut conn = pool.acquire().await?;
        background::acquire(&mut conn, service, force).await
    };
    match taken.await {
        Ok(Ok(())) => {}
        Ok(Err(Refused::AlreadyRunning)) => return Status::AlreadyRunning,
        Ok(Err(Refused::NotDue)) => return Status::NotDue,
        Err(error) => {
            tracing::error!(%error, "background service lease failed");
            return Status::Error;
        }
    }
    let done = work(&service.function, pool, site).await;
    let released = async {
        let mut conn = pool.acquire().await?;
        background::release(&mut conn, &service.name).await
    };
    if let Err(error) = released.await {
        tracing::error!(%error, "background service lease not released");
    }
    if done {
        Status::Executed
    } else {
        Status::Error
    }
}

/// Run the service `name` as the server's own loop does, unforced; `None`
/// when there is no such service.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn run_if_due(
    pool: &PgPool,
    site: &SiteKeys,
    name: &str,
) -> Result<Option<Status>, openemr_db::Error> {
    let mut conn = pool.acquire().await?;
    let found = background::services(&mut conn, Some(name)).await?.pop();
    drop(conn);
    Ok(match found {
        Some(service) => Some(run_one(pool, site, &service, false).await),
        None => None,
    })
}

/// A run asked for (`AP6.120`, `AP6.122`).
#[derive(Debug)]
pub enum Run {
    /// One service, and whether it is forced.
    One(Service, bool),
    /// Every due service.
    Due,
}

/// The run that `POST /api/background_service/:name/$run`, or without a
/// name `POST /api/background_service/$run`, asks for; or its refusal.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn wanted(
    conn: &mut PgConnection,
    name: Option<&str>,
    body: &[u8],
) -> Result<Result<Run, Response>, openemr_db::Error> {
    let Some(name) = name else {
        return Ok(Ok(Run::Due));
    };
    let data = if body.is_empty() {
        Value::Null
    } else if let Ok(data) = serde_json::from_slice(body) {
        data
    } else {
        let body = json!({"error": "Invalid JSON payload"});
        return Ok(Err((StatusCode::BAD_REQUEST, Json(body)).into_response()));
    };
    let force = data.get("force") == Some(&Value::Bool(true));
    Ok(match background::services(conn, Some(name)).await?.pop() {
        Some(service) => Ok(Run::One(service, force)),
        None => Err(not_found()),
    })
}

/// Do `run` and answer how it ended. It takes its own connections, so the
/// caller must hold none (`AP6.120`), and is its own task, so that a caller
/// who goes away does not leave the lease taken.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn start(
    pool: &PgPool,
    site: &SiteKeys,
    run: &Run,
) -> Result<Response, openemr_db::Error> {
    let Run::One(service, force) = run else {
        return run_due(pool, site).await;
    };
    let (pool, site, service, force) = (pool.clone(), site.clone(), service.clone(), *force);
    let named = service.name.clone();
    let status = tokio::spawn(async move { run_one(&pool, &site, &service, force).await })
        .await
        .unwrap_or(Status::Error);
    let body = json!({"service": named, "status": status.name()});
    Ok((status.code(), Json(body)).into_response())
}

/// Each due service's name and status; the orchestrator alone when another
/// request is already at work (`AP6.122`).
async fn run_all(
    pool: &PgPool,
    site: &SiteKeys,
) -> Result<Vec<(String, Status)>, openemr_db::Error> {
    let mut lock = pool.begin().await?;
    if !background::lock_all(&mut lock).await? {
        return Ok(vec![("orchestrator".to_owned(), Status::AlreadyRunning)]);
    }
    let all = background::services(&mut lock, None).await?;
    let mut results = Vec::new();
    for service in all.into_iter().filter(|s| s.execute_interval > 0) {
        let status = run_one(pool, site, &service, false).await;
        results.push((service.name, status));
    }
    lock.commit().await?;
    Ok(results)
}

/// Every due service's run (`AP6.122`).
async fn run_due(pool: &PgPool, site: &SiteKeys) -> Result<Response, openemr_db::Error> {
    let (pool, site) = (pool.clone(), site.clone());
    let results = tokio::spawn(async move { run_all(&pool, &site).await })
        .await
        .map_err(|error| {
            openemr_db::Error::Sqlx(sqlx::Error::Io(std::io::Error::other(error)))
        })??;
    let results: Vec<Value> = results
        .iter()
        .map(|(name, status)| json!({"name": name, "status": status.name()}))
        .collect();
    Ok(Json(json!({"results": results})).into_response())
}
