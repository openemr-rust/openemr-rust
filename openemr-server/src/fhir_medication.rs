//! The FHIR `Medication` resource (`fhir:FH7.169`–`FH7.171`), an entry of the
//! drug list, as OpenEMR's `FhirMedicationService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_drugs;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_allergy::{a_coding, parsed};
use crate::fhir_encounter::{Asking, given, instant};
use crate::fhir_search::{ByPatient, bundle, by_patient_changed, full_uuid, not_a_uuid, refused};

const RXNORM: &str = "http://www.nlm.nih.gov/research/umls/rxnorm";

/// The drug's code, `RxNorm` when it names no type, and always its name.
pub(crate) fn code(record: &Map<String, Value>) -> Option<Value> {
    let name = given(record, "name");
    let mut out = json!({});
    if let Some(stored) = given(record, "drug_code") {
        let codings: Vec<Value> = if stored.contains(':') {
            parsed(stored)
                .into_iter()
                .map(|(system, code, _)| a_coding(system, code, name))
                .collect()
        } else {
            vec![a_coding(Some(RXNORM), stored, name)]
        };
        if !codings.is_empty() {
            out["coding"] = Value::Array(codings);
        }
    }
    if let Some(name) = name {
        out["text"] = json!(name);
    }
    out.as_object()
        .is_some_and(|o| !o.is_empty())
        .then_some(out)
}

/// The resource of a drug (`FH7.170`).
fn resource(record: &Map<String, Value>, offset: &str) -> Value {
    let status = if given(record, "active").is_some() {
        "active"
    } else {
        "inactive"
    };
    let mut out = json!({
        "resourceType": "Medication",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1" },
        "status": status,
    });
    if let Some(changed) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    if let Some(code) = code(record) {
        out["code"] = code;
    }
    // The list's own word for the form; no code is guessed from its number.
    if let Some(form) = given(record, "form") {
        out["form"] = json!({ "text": form });
    }
    if let Some(lot) = given(record, "lot_number") {
        out["batch"]["lotNumber"] = json!(lot);
    }
    if let Some(expiry) = given(record, "expiration") {
        out["batch"]["expirationDate"] = json!(expiry);
    }
    out
}

async fn found(
    conn: &mut PgConnection,
    search: &ByPatient,
) -> Result<Vec<Value>, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Drugs).await?;
    let rows = fhir_drugs::search(conn, &search.ids).await?;
    let rows = search.changed(conn, rows, "last_update").await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(search
        .page(rows)
        .iter()
        .map(|row| resource(row, &offset))
        .collect())
}

/// `GET /fhir/Medication/:uuid` (`FH7.169`): any caller allowed the route may
/// have any drug.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn one(
    conn: &mut PgConnection,
    id: &str,
    _asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    let Some(uuid) = full_uuid(id) else {
        return Ok(not_a_uuid());
    };
    let mut resources = found(conn, &ByPatient::one(uuid)).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/Medication` (`FH7.169`), for staff only.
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
    // The list of every drug is not a patient's to have.
    if matches!(asking, Asking::Patient(_)) {
        let status = StatusCode::UNAUTHORIZED;
        return Ok(crate::api::failure(status, "Unauthorized", 0));
    }
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    let search = match by_patient_changed(&pairs) {
        Ok(search) if search.patients.is_empty() => search,
        Ok(_) => return Ok(refused(&crate::fhir_search::Refused::NotBuilt)),
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, &search).await?;
    bundle(conn, site, "Medication", resources).await
}

#[cfg(test)]
mod tests {
    use super::code;
    use serde_json::json;

    #[test]
    fn a_drug_always_says_its_name() {
        let of = |record: serde_json::Value| code(record.as_object().expect("object"));
        let uncoded = of(json!({"name": "Synthetic drug"})).expect("named");
        assert_eq!(uncoded, json!({"text": "Synthetic drug"}));
        let bare = of(json!({"name": "x", "drug_code": "9801"})).expect("coded");
        assert_eq!(bare["coding"][0]["system"], super::RXNORM);
        assert!(of(json!({})).is_none());
    }
}
