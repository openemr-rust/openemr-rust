//! The standard API's drug routes (`AP6.79`, `AP6.80`), as OpenEMR's
//! `DrugRestController` answers them
//! (`src/RestControllers/DrugRestController.php`).

use axum::http::StatusCode;
use axum::response::Response;
use openemr_db::drugs;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api_conditions::coding;
use crate::api_patients::paged_links;
use crate::api_records::{processing, query_parameters, with_site};

/// `createResultRecordFromDatabaseResult`: `drug_code` becomes the coding
/// of a non-empty `rxnorm_drugcode`, a code without a description taking
/// the drug's name (`AP6.79`).
async fn coded(
    conn: &mut PgConnection,
    mut row: Map<String, Value>,
) -> Result<Map<String, Value>, openemr_db::Error> {
    let text = |key: &str| {
        row.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let (rxnorm, own, name) = (text("rxnorm_drugcode"), text("drug_code"), text("name"));
    if rxnorm.is_empty() {
        return Ok(row);
    }
    let source = if own == rxnorm && !own.contains(':') {
        format!("RXCUI:{own}")
    } else {
        rxnorm
    };
    let mut codes = coding(conn, &source).await?;
    let entries: Box<dyn Iterator<Item = &mut Value> + Send> = match &mut codes {
        Value::Object(map) => Box::new(map.values_mut()),
        Value::Array(list) => Box::new(list.iter_mut()),
        _ => Box::new(std::iter::empty()),
    };
    for entry in entries {
        if entry["description"].as_str().is_none_or(str::is_empty) {
            entry["description"] = Value::String(name.clone());
        }
    }
    row.insert("drug_code".to_owned(), codes);
    Ok(row)
}

/// The unbound query's numbers as text (`AP6.29`).
fn as_text(row: Map<String, Value>) -> Map<String, Value> {
    row.into_iter()
        .map(|(name, value)| match value {
            Value::Number(n) => (name, Value::String(n.to_string())),
            other => (name, other),
        })
        .collect()
}

/// `GET /api/drug` (`AP6.79`): `base` is the site address and the
/// request's path.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    (base, site, raw_query): (&str, &str, Option<&str>),
) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Drugs).await?;
    let mut data = Vec::new();
    for row in drugs::rows(conn, None).await? {
        data.push(Value::Object(coded(conn, as_text(row)).await?));
    }
    let parameters = with_site(query_parameters(raw_query), site);
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Array(data),
        paged_links(base, &parameters, (0, 0, false)),
    ))
}

/// `GET /api/drug/:uuid` (`AP6.80`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(conn: &mut PgConnection, uuid: &str) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Drugs).await?;
    let found = match Uuid::parse_str(uuid) {
        Ok(uuid) => drugs::rows(conn, Some(uuid)).await?.into_iter().next(),
        Err(_) => None,
    };
    Ok(match found {
        Some(row) => {
            let row = coded(conn, row).await?;
            processing(StatusCode::OK, json!([]), Value::Object(row), json!([]))
        }
        None => processing(StatusCode::NOT_FOUND, json!([]), json!([]), json!([])),
    })
}
