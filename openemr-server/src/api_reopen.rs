//! The standard API's charge reopening routes (`AP6.111`, `AP6.112`), as
//! OpenEMR's `InsuranceReopenChargesRestController` answers them.

use axum::http::StatusCode;
use axum::response::Response;
use openemr_db::encounters::pid_of;
use openemr_db::records::{self, Table};
use openemr_db::reopen::{self, stored_id};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api_records::processing;

fn invalid(messages: Value) -> Response {
    processing(StatusCode::BAD_REQUEST, messages, json!([]), json!([]))
}

fn found(data: Value) -> Response {
    processing(StatusCode::OK, json!([]), data, json!([]))
}

/// A UUID in its written form.
fn written(text: &str) -> Option<Uuid> {
    Uuid::try_parse(text).ok().filter(|_| text.len() == 36)
}

/// The patient `puuid` names.
async fn patient(conn: &mut PgConnection, puuid: &str) -> Result<Option<i64>, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::PatientData).await?;
    let pid = match written(puuid) {
        Some(uuid) => pid_of(conn, uuid).await?,
        None => None,
    };
    Ok(pid.filter(|pid| *pid > 0))
}

fn no_patient() -> Response {
    invalid(json!({"puuid::INVALID_PUUID": "Patient uuid invalid"}))
}

/// The distinct encounter numbers a body lists, in its order; `None` when
/// it lists none properly (`AP6.112`).
fn encounters_in(body: &[u8]) -> Option<Vec<i64>> {
    let decoded: Value = serde_json::from_slice(body).ok()?;
    let listed: Vec<&Value> = match decoded.get("encounters")? {
        Value::Array(values) => values.iter().collect(),
        Value::Object(map) => map.values().collect(),
        _ => return None,
    };
    let mut out = Vec::new();
    for value in listed {
        let number = match value {
            Value::String(text) => stored_id(text),
            other => other.as_i64().filter(|n| *n > 0),
        }?;
        if !out.contains(&number) {
            out.push(number);
        }
    }
    Some(out)
}

/// `GET /api/patient/:puuid/insurance/:insuranceUuid/$reopen-charges`
/// (`AP6.111`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    puuid: &str,
    policy: &str,
) -> Result<Response, openemr_db::Error> {
    let Some(pid) = patient(conn, puuid).await? else {
        return Ok(no_patient());
    };
    let candidates = match written(policy) {
        Some(policy) => reopen::candidates(conn, pid, policy).await?,
        None => Vec::new(),
    };
    Ok(found(json!({"encounters": candidates})))
}

/// `POST` to the same path (`AP6.112`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn post(
    conn: &mut PgConnection,
    puuid: &str,
    policy: &str,
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    let Some(pid) = patient(conn, puuid).await? else {
        return Ok(no_patient());
    };
    let Some(encounters) = encounters_in(body) else {
        return Ok(invalid(
            json!({"encounters": "A list of encounter numbers is required"}),
        ));
    };
    let mut done = Vec::new();
    if let Some(policy) = written(policy) {
        for encounter in encounters {
            if reopen::reopen(conn, pid, policy, encounter).await? {
                done.push(encounter);
            }
        }
    }
    Ok(found(json!({"reopened": done})))
}
