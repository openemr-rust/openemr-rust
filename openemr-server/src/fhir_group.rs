//! The FHIR `Group` resource (`fhir:FH7.181`–`FH7.183`), a practitioner's
//! patients, as OpenEMR's `FhirPatientProviderGroupService` builds it. A
//! group names many patients: it is not for a patient's token.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_groups;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::{Asking, given, instant};
use crate::fhir_search::{ByPatient, bundle, by_patient_changed, full_uuid, not_a_uuid, refused};

/// A group from the first of its rows, without members.
fn group(row: &Map<String, Value>, offset: &str) -> Value {
    let provider = given(row, "provider").unwrap_or("(Provider Name Unknown)");
    let mut out = json!({
        "resourceType": "Group",
        "id": given(row, "uuid"),
        "meta": { "versionId": "1" },
        "type": "person",
        "actual": true,
        "name": format!("{provider} Patients"),
    });
    if let Some(changed) = given(row, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    out
}

/// The groups of `rows`, which are in order of group.
fn groups(rows: &[Map<String, Value>], offset: &str) -> Vec<Value> {
    rows.chunk_by(|a, b| a.get("uuid") == b.get("uuid"))
        .filter_map(|members| {
            let mut out = group(members.first()?, offset);
            let entities: Vec<Value> = members
                .iter()
                .filter_map(|row| given(row, "puuid"))
                .map(|id| {
                    let reference = format!("Patient/{id}");
                    json!({ "entity": { "reference": reference, "type": "Patient" } })
                })
                .collect();
            if !entities.is_empty() {
                out["member"] = Value::Array(entities);
            }
            Some(out)
        })
        .collect()
}

async fn found(
    conn: &mut PgConnection,
    search: &ByPatient,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [Table::Users, Table::PatientData] {
        records::fill_missing_uuids(conn, table).await?;
    }
    fhir_groups::map_all(conn).await?;
    let mut rows = fhir_groups::search(conn, &search.ids, &search.patients).await?;
    // A group of a patient whose record changed then, whole, as
    // `GroupService::searchPatientProviderGroups` finds it (`FH7.316`).
    if !search.changed.is_empty() {
        let met = search
            .changed(conn, rows.clone(), "patient_last_updated")
            .await?;
        rows.retain(|row| met.iter().any(|m| m.get("uuid") == row.get("uuid")));
    }
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(search.page(groups(&rows, &offset)))
}

/// OpenEMR's refusal of a caller without the right.
fn not_for_patients() -> Response {
    let message = "Organization policy does not have permit access resource";
    crate::api::failure(StatusCode::FORBIDDEN, message, 0)
}

/// `GET /fhir/Group/:uuid` (`FH7.181`).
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
    let mut resources = found(conn, &ByPatient::one(uuid)).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/Group` (`FH7.181`).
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
    let search = match by_patient_changed(&pairs) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, &search).await?;
    bundle(conn, site, "Group", resources).await
}

#[cfg(test)]
mod tests {
    use super::groups;
    use serde_json::{Value, json};

    #[test]
    fn rows_become_groups_and_an_empty_one_has_no_member() {
        let rows: Vec<serde_json::Map<String, Value>> = [
            json!({ "uuid": "a", "provider": "Synthetic One", "puuid": "p1" }),
            json!({ "uuid": "a", "provider": "Synthetic One", "puuid": "p2" }),
            json!({ "uuid": "b" }),
        ]
        .into_iter()
        .filter_map(|row| row.as_object().cloned())
        .collect();
        let out = groups(&rows, "+00:00");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0]["member"].as_array().map(Vec::len), Some(2));
        assert_eq!(out[0]["name"], "Synthetic One Patients");
        assert!(out[1].get("member").is_none());
        assert_eq!(out[1]["actual"], true);
    }
}
