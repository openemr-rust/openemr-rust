//! The standard API's facility routes (`spec/api`, `AP6.29`–`AP6.33`).

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use openemr_db::records::{self, Filter, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::authorize::form_encode;

/// The search fields `GET /api/facility` takes
/// (`FacilityRestController::WHITELISTED_FIELDS`, `AP6.31`).
pub const FACILITY_FIELDS: [&str; 17] = [
    "name",
    "phone",
    "fax",
    "street",
    "city",
    "state",
    "postal_code",
    "country_code",
    "federal_ein",
    "website",
    "email",
    "domain_identifier",
    "facility_npi",
    "facility_taxonomy",
    "facility_code",
    "billing_location",
    "accepts_assignment",
];

/// A service's answer (`RestControllerHelper::createProcessingResultResponse`,
/// `AP6.29`).
#[must_use]
pub fn processing(status: StatusCode, validation: Value, data: Value, links: Value) -> Response {
    (
        status,
        Json(Value::Object(Map::from_iter([
            ("validationErrors".to_owned(), validation),
            ("internalErrors".to_owned(), json!([])),
            ("data".to_owned(), data),
            ("links".to_owned(), links),
        ]))),
    )
        .into_response()
}

/// A query string's parameters as PHP reads them: decoded, a repeated name
/// keeping its first place and its last value (`AP6.30`).
#[must_use]
pub fn query_parameters(raw: Option<&str>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, value) in form_urlencoded::parse(raw.unwrap_or("").as_bytes()) {
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = value.into_owned(),
            None => out.push((name.into_owned(), value.into_owned())),
        }
    }
    out
}

/// A collection's `links` (`QueryPagination::getLinks`, `AP6.30`).
#[must_use]
pub fn collection_links(site_address: &str, path: &str, parameters: &[(String, String)]) -> Value {
    let query: Vec<String> = parameters
        .iter()
        .filter(|(name, _)| name != "_limit" && name != "_offset")
        .map(|(name, value)| format!("{}={}", form_encode(name), form_encode(value)))
        .collect();
    json!({ "first": format!("{site_address}{path}?{}&_offset=0&_count=0", query.join("&")) })
}

/// Every number in `row` as a string, as MySQL's text protocol returns an
/// unbound query's values (`AP6.29`).
fn as_text(mut row: Map<String, Value>) -> Map<String, Value> {
    for value in row.values_mut() {
        if let Value::Number(n) = value {
            *value = Value::String(n.to_string());
        }
    }
    row
}

/// `GET /api/facility` (`AP6.31`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    site_address: &str,
    path: &str,
    raw_query: Option<&str>,
) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Facility).await?;
    let parameters = query_parameters(raw_query);
    let mut filter = Filter::default();
    for field in FACILITY_FIELDS {
        if let Some((_, value)) = parameters.iter().find(|(name, _)| name == field) {
            filter.equal.push((field, value.clone()));
        }
    }
    let bound = !filter.equal.is_empty();
    let rows = records::rows(conn, Table::Facility, &filter).await?;
    let data: Vec<Value> = rows
        .into_iter()
        .map(|row| Value::Object(if bound { row } else { as_text(row) }))
        .collect();
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Array(data),
        collection_links(site_address, path, &parameters),
    ))
}

/// `GET /api/facility/:fuuid` (`AP6.32`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(conn: &mut PgConnection, fuuid: &str) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Facility).await?;
    let invalid = || {
        processing(
            StatusCode::BAD_REQUEST,
            json!({ "uuid": { "invalid or nonexisting value": format!("value {fuuid}") } }),
            json!([]),
            json!([]),
        )
    };
    let Ok(uuid) = uuid::Uuid::parse_str(fuuid) else {
        return Ok(invalid());
    };
    let filter = Filter {
        equal: Vec::new(),
        uuid: Some(uuid),
    };
    let Some(row) = records::rows(conn, Table::Facility, &filter)
        .await?
        .into_iter()
        .next()
    else {
        return Ok(invalid());
    };
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Object(row),
        json!([]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_parameters_are_read_as_php_reads_them() {
        let read = query_parameters(Some("name=a+b&city=x&name=c%20d&empty="));
        assert_eq!(
            read,
            vec![
                ("name".to_owned(), "c d".to_owned()),
                ("city".to_owned(), "x".to_owned()),
                ("empty".to_owned(), String::new()),
            ]
        );
        assert_eq!(query_parameters(None), Vec::new());
    }

    #[test]
    fn links_drop_limit_and_offset_and_keep_count() {
        let parameters = query_parameters(Some("name=Your Clinic&_count=5&_offset=1&_limit=1"));
        assert_eq!(
            collection_links(
                "https://emr.example",
                "/apis/default/api/facility",
                &parameters
            ),
            json!({"first": "https://emr.example/apis/default/api/facility?name=Your+Clinic&_count=5&_offset=0&_count=0"})
        );
        assert_eq!(
            collection_links("", "/apis/default/api/facility", &[]),
            json!({"first": "/apis/default/api/facility?&_offset=0&_count=0"})
        );
    }

    #[test]
    fn an_unbound_query_answers_text() {
        let row = as_text(
            json!({"id": 3, "name": "a", "website": null})
                .as_object()
                .cloned()
                .unwrap_or_default(),
        );
        assert_eq!(
            Value::Object(row),
            json!({"id": "3", "name": "a", "website": null})
        );
    }
}
