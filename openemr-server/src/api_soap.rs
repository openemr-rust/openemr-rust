//! The standard API's SOAP note routes (`AP6.56`–`AP6.58`), as OpenEMR's
//! `EncounterRestController` answers them
//! (`src/RestControllers/EncounterRestController.php`).

use axum::Json;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use openemr_db::soap_notes::{self, Fields};
use serde_json::{Value, json};
use sqlx::PgConnection;

use crate::api::{failure, server_error};
use crate::api_sensitivity::Sight;
use crate::api_validate::{Chain, Rule, body_fields, mysql_number, php_string, validate};

/// The four note fields, in their order.
const FIELDS: [&str; 4] = ["subjective", "objective", "assessment", "plan"];

/// `responseHandler`'s answer for nothing: `404` with an empty HTML body.
pub(crate) fn nothing() -> Response {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, "text/html;charset=utf-8")],
        "",
    )
        .into_response()
}

/// `GET /api/patient/:pid/encounter/:eid/soap_note` (`AP6.56`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    username: &str,
    (pid, eid): (&str, &str),
) -> Result<Response, openemr_db::Error> {
    if !Sight::of(username)
        .sees_number(conn, mysql_number(eid))
        .await?
    {
        return Ok(nothing());
    }
    let rows = soap_notes::notes(conn, mysql_number(pid), mysql_number(eid), None).await?;
    Ok(if rows.is_empty() {
        nothing()
    } else {
        Json(Value::Array(rows.into_iter().map(Value::Object).collect())).into_response()
    })
}

/// `GET /api/patient/:pid/encounter/:eid/soap_note/:sid` (`AP6.56`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(
    conn: &mut PgConnection,
    username: &str,
    (pid, eid, sid): (&str, &str, &str),
) -> Result<Response, openemr_db::Error> {
    if !Sight::of(username)
        .sees_number(conn, mysql_number(eid))
        .await?
    {
        return Ok(nothing());
    }
    let found = soap_notes::notes(
        conn,
        mysql_number(pid),
        mysql_number(eid),
        Some(mysql_number(sid)),
    )
    .await?
    .into_iter()
    .next();
    Ok(found.map_or_else(nothing, |row| Json(Value::Object(row)).into_response()))
}

/// `validateSoapNote` (`AP6.57`): the note's fields, or the answer: `400`
/// with the messages alone, or `500` as PHP's `strlen` refuses an array or
/// object.
fn checked(body: &[u8]) -> Result<Fields, Response> {
    let data = body_fields(body);
    let chains: Vec<Chain> = FIELDS
        .iter()
        .map(|key| Chain::optional(key, vec![Rule::LengthBetween(2, 65_535)]))
        .collect();
    let Ok(messages) = validate(&chains, &data) else {
        let kind = FIELDS
            .iter()
            .find_map(|key| match data.get(*key) {
                Some(Value::Array(a)) if !a.is_empty() => Some("array"),
                Some(Value::Object(_)) => Some("stdClass"),
                _ => None,
            })
            .unwrap_or("array");
        return Err(failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("strlen(): Argument #1 ($string) must be of type string, {kind} given"),
            0,
        ));
    };
    if !messages.is_empty() {
        return Err((StatusCode::BAD_REQUEST, Json(Value::Object(messages))).into_response());
    }
    let mut fields: Fields = Default::default();
    for (slot, key) in fields.iter_mut().zip(FIELDS) {
        *slot = match data.get(key) {
            None | Some(Value::Null) => None,
            Some(Value::Array(_) | Value::Object(_)) => return Err(server_error()),
            Some(value) => php_string(value),
        };
    }
    Ok(fields)
}

/// The integer MySQL stores from the path value `text`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the cast saturates at i64's limit, as MySQL at the column's"
)]
pub(crate) fn stored_int(text: &str) -> i64 {
    mysql_number(text).trunc() as i64
}

/// `POST /api/patient/:pid/encounter/:eid/soap_note` (`AP6.57`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn create(
    conn: &mut PgConnection,
    pid: &str,
    eid: &str,
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    let fields = match checked(body) {
        Ok(fields) => fields,
        Err(answer) => return Ok(answer),
    };
    let (sid, fid) = soap_notes::insert(conn, stored_int(pid), stored_int(eid), fields).await?;
    Ok((StatusCode::CREATED, Json(json!({ "sid": sid, "fid": fid }))).into_response())
}

/// `PUT /api/patient/:pid/encounter/:eid/soap_note/:sid` (`AP6.58`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn update(
    conn: &mut PgConnection,
    (pid, eid, sid): (&str, &str, &str),
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    let fields = match checked(body) {
        Ok(fields) => fields,
        Err(answer) => return Ok(answer),
    };
    let ids = (mysql_number(pid), mysql_number(eid), mysql_number(sid));
    Ok(if soap_notes::update(conn, ids, fields).await? {
        Json(json!({ "sid": sid })).into_response()
    } else {
        nothing()
    })
}

#[cfg(test)]
mod tests {
    use super::{checked, stored_int};
    use axum::http::StatusCode;

    #[test]
    fn path_numbers_are_read_as_mysql_reads_them() {
        assert_eq!(stored_int("9801"), 9801);
        assert_eq!(stored_int("9801abc"), 9801);
        assert_eq!(stored_int("abc"), 0);
    }

    #[test]
    fn note_fields_are_checked_as_openemr_checks_them() {
        let fields =
            checked(br#"{"subjective": "ok", "plan": 12, "objective": null}"#).expect("valid");
        assert_eq!(fields, [Some("ok".into()), None, None, Some("12".into())]);
        let refused = |body: &[u8]| checked(body).expect_err("refused").status();
        assert_eq!(refused(br#"{"objective": "y"}"#), StatusCode::BAD_REQUEST);
        assert_eq!(
            refused(br#"{"plan": ["a"]}"#),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert!(checked(b"nope").is_ok());
    }
}
