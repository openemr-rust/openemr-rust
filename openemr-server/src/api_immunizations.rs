//! The standard API's immunization routes (`AP6.77`, `AP6.78`), as
//! OpenEMR's `ImmunizationRestController` answers them
//! (`src/RestControllers/ImmunizationRestController.php`).

use axum::http::StatusCode;
use axum::response::Response;
use openemr_db::immunizations;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::failure;
use crate::api_patients::paged_links;
use crate::api_records::{processing, query_parameters, with_site};

async fn prepare(conn: &mut PgConnection) -> Result<(), openemr_db::Error> {
    for table in [Table::Immunizations, Table::PatientData] {
        records::fill_missing_uuids(conn, table).await?;
    }
    Ok(())
}

/// A row of the list: the unbound query's numbers are text, but the amount,
/// which the service casts, stays a number (`AP6.77`).
fn listed(row: Map<String, Value>) -> Value {
    Value::Object(
        row.into_iter()
            .map(|(name, value)| match value {
                Value::Number(n) if name != "amount_administered" => {
                    (name, Value::String(n.to_string()))
                }
                other => (name, other),
            })
            .collect(),
    )
}

/// `GET /api/immunization` (`AP6.77`): `base` is the site address and the
/// request's path.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    (base, site, raw_query): (&str, &str, Option<&str>),
) -> Result<Response, openemr_db::Error> {
    prepare(conn).await?;
    let rows = immunizations::rows(conn, None).await?;
    let parameters = with_site(query_parameters(raw_query), site);
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Array(rows.into_iter().map(listed).collect()),
        paged_links(base, &parameters, (0, 0, false)),
    ))
}

/// `GET /api/immunization/:uuid` (`AP6.78`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(conn: &mut PgConnection, uuid: &str) -> Result<Response, openemr_db::Error> {
    prepare(conn).await?;
    let Ok(uuid) = Uuid::parse_str(uuid) else {
        return Ok(failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "UUID columns must be a valid UUID string",
            0,
        ));
    };
    let found = immunizations::rows(conn, Some(uuid))
        .await?
        .into_iter()
        .next();
    Ok(match found {
        Some(mut row) => {
            // OpenEMR's `=== '1'` is false for a prepared query's number.
            row.insert("primarySource".to_owned(), Value::Bool(false));
            processing(StatusCode::OK, json!([]), Value::Object(row), json!([]))
        }
        None => processing(StatusCode::NOT_FOUND, json!([]), json!([]), json!([])),
    })
}
