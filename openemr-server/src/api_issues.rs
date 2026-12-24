//! The standard API's medication, surgery and dental issue routes
//! (`AP6.71`, `AP6.72`), as OpenEMR's `ListRestController` answers them
//! (`src/RestControllers/ListRestController.php`).

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use openemr_db::issues;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::api::failure;
use crate::api_sensitivity::Sight;
use crate::api_soap::nothing;
use crate::api_validate::{Chain, Rule, body_fields, mysql_number, php_string, validate};

/// `ListService::validate` over `data` (with the path's `type` and `pid`):
/// the fields to store, or the answer: `400` with Particle's messages bare,
/// or `500` with PHP's error for an array or object.
fn checked(data: &Map<String, Value>) -> Result<[Option<String>; 4], Response> {
    use Rule::{DateTime, LengthBetween, Numeric};
    let chains = [
        Chain::required("title", vec![LengthBetween(2, 255)]),
        Chain::required("type", vec![LengthBetween(2, 255)]),
        Chain::required("pid", vec![Numeric]),
        Chain::optional("diagnosis", vec![LengthBetween(2, 255)]),
        Chain::optional("begdate", vec![DateTime]),
        Chain::optional("enddate", vec![DateTime]),
    ];
    match validate(&chains, data) {
        Err(_) => {
            let found = ["title", "diagnosis", "begdate", "enddate"]
                .iter()
                .find_map(|key| match data.get(*key) {
                    Some(Value::Array(_)) => Some((*key, "array")),
                    Some(Value::Object(_)) => Some((*key, "stdClass")),
                    _ => None,
                });
            let message = match found {
                Some(("begdate" | "enddate", kind)) => format!(
                    "date_create_from_format(): Argument #2 ($datetime) must be of type string, {kind} given"
                ),
                Some((_, kind)) => {
                    format!("strlen(): Argument #1 ($string) must be of type string, {kind} given")
                }
                None => "An error occurred".to_owned(),
            };
            Err(failure(StatusCode::INTERNAL_SERVER_ERROR, &message, 0))
        }
        Ok(messages) if !messages.is_empty() => {
            Err((StatusCode::BAD_REQUEST, Json(Value::Object(messages))).into_response())
        }
        Ok(_) => Ok(["title", "begdate", "enddate", "diagnosis"]
            .map(|key| data.get(key).and_then(php_string))),
    }
}

/// The request's fields with the path's `type` and `pid` (and `id`).
fn fields(body: &[u8], kind: &str, pid: &str, id: Option<&str>) -> Map<String, Value> {
    let mut data = body_fields(body);
    data.insert("type".to_owned(), json!(kind));
    data.insert("pid".to_owned(), json!(pid));
    if let Some(id) = id {
        data.insert("id".to_owned(), json!(id));
    }
    data
}

/// Those of `rows` the user may see (`AP6.138`). A medication is always
/// shown, as in the FHIR API: one left out could be prescribed against.
async fn seen(
    conn: &mut PgConnection,
    username: &str,
    kind: &str,
    rows: Vec<Map<String, Value>>,
) -> Result<Vec<Map<String, Value>>, openemr_db::Error> {
    if kind == "medication" {
        return Ok(rows);
    }
    Sight::of(username).seen_issues(conn, rows).await
}

/// `GET /api/patient/:pid/{medication,surgery,dental_issue}` (`AP6.71`):
/// `kind` is the `lists.type`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    username: &str,
    kind: &str,
    pid: &str,
) -> Result<Response, openemr_db::Error> {
    let rows = issues::rows(conn, mysql_number(pid), kind, None).await?;
    let rows = seen(conn, username, kind, rows).await?;
    Ok(Json(Value::Array(rows.into_iter().map(Value::Object).collect())).into_response())
}

/// `GET /api/patient/:pid/…/:id` (`AP6.71`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(
    conn: &mut PgConnection,
    username: &str,
    kind: &str,
    (pid, id): (&str, &str),
) -> Result<Response, openemr_db::Error> {
    let rows = issues::rows(conn, mysql_number(pid), kind, Some(mysql_number(id))).await?;
    let rows = seen(conn, username, kind, rows).await?;
    Ok(match rows.into_iter().next() {
        Some(row) => Json(Value::Object(row)).into_response(),
        None => nothing(),
    })
}

/// `POST /api/patient/:pid/…` (`AP6.72`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn create(
    conn: &mut PgConnection,
    kind: &str,
    pid: &str,
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    let values = match checked(&fields(body, kind, pid, None)) {
        Ok(values) => values,
        Err(answer) => return Ok(answer),
    };
    let (now, _) = openemr_db::patients::now(conn).await?;
    let id = issues::insert(conn, pid, kind, now, values).await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))).into_response())
}

/// `PUT /api/patient/:pid/…/:id` (`AP6.72`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn update(
    conn: &mut PgConnection,
    kind: &str,
    (pid, id): (&str, &str),
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    let values = match checked(&fields(body, kind, pid, Some(id))) {
        Ok(values) => values,
        Err(answer) => return Ok(answer),
    };
    let key = (mysql_number(pid), kind, mysql_number(id));
    Ok(if issues::update(conn, key, values).await? {
        Json(json!({ "id": id })).into_response()
    } else {
        nothing()
    })
}

/// `DELETE /api/patient/:pid/…/:id` (`AP6.72`): `true` whether or not a row
/// went.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn delete(
    conn: &mut PgConnection,
    kind: &str,
    pid: &str,
    id: &str,
) -> Result<Response, openemr_db::Error> {
    issues::delete(conn, mysql_number(pid), kind, mysql_number(id)).await?;
    Ok(Json(json!(true)).into_response())
}
