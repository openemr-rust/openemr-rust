//! The FHIR `Person` resource (`fhir:FH7.178`–`FH7.180`), a user of the
//! system, as OpenEMR's `FhirPersonService` builds it. Not for patients'
//! tokens.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_practitioners;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::{Asking, given, instant};
use crate::fhir_practitioner::{Search, address, meets, name, search, telecom};
use crate::fhir_search::{ByPatient, bundle, full_uuid, not_a_uuid, refused};

/// The resource of a user (`FH7.179`).
fn resource(record: &Map<String, Value>, offset: &str) -> Value {
    let (name, text) = name(record);
    let mut out = json!({
        "resourceType": "Person",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1" },
        "active": given(record, "active") == Some("1"),
        "name": [name],
    });
    if let Some(changed) = given(record, "last_updated") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    if let Some(text) = text {
        out["text"] = text;
    }
    if let Some(mut address) = address(record, offset) {
        // When the user moved there is not recorded.
        if let Some(members) = address.as_object_mut() {
            members.remove("period");
        }
        out["address"] = json!([address]);
    }
    let telecom = telecom(record);
    if !telecom.is_empty() {
        out["telecom"] = Value::Array(telecom);
    }
    out
}

async fn found(conn: &mut PgConnection, search: Search) -> Result<Vec<Value>, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Users).await?;
    let rows = fhir_practitioners::people(conn, &search.by.ids).await?;
    let mut rows = search.by.changed(conn, rows, "last_updated").await?;
    rows.retain(|row| meets(&search, row));
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(search
        .by
        .page(rows)
        .iter()
        .map(|row| resource(row, &offset))
        .collect())
}

fn not_for_patients() -> Response {
    crate::api::failure(StatusCode::UNAUTHORIZED, "Unauthorized", 0)
}

/// `GET /fhir/Person/:uuid` (`FH7.178`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn one(
    conn: &mut PgConnection,
    id: &str,
    asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    if matches!(asking, Asking::Patient(_)) {
        return Ok(not_for_patients());
    }
    let Some(uuid) = full_uuid(id) else {
        return Ok(not_a_uuid());
    };
    let by_id = Search {
        by: ByPatient::one(uuid),
        ..Search::default()
    };
    let mut resources = found(conn, by_id).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/Person` (`FH7.178`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn list(
    conn: &mut PgConnection,
    site: &str,
    query: Option<&str>,
    asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    if matches!(asking, Asking::Patient(_)) {
        return Ok(not_for_patients());
    }
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    let wanted = match search(&pairs, false) {
        Ok(wanted) => wanted,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, wanted).await?;
    bundle(conn, site, "Person", resources).await
}
