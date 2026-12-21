//! The FHIR `Questionnaire` resource (`fhir:FH7.190`–`FH7.192`), as OpenEMR's
//! `FhirQuestionnaireFormService` builds it from the repository.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_questionnaires;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::{Asking, given, instant};
use crate::fhir_search::{ByPatient, bundle, by_patient, full_uuid, not_a_uuid, refused};

/// The item members that are lists of objects.
const LISTS: [&str; 7] = [
    "enableWhen",
    "code",
    "answerOption",
    "initial",
    "extension",
    "modifierExtension",
    "item",
];

/// An item with its list members repaired as OpenEMR's
/// `QuestionnaireItemNormalizer` does: JSON text becomes the list, empty
/// text is nothing, any other text is dropped; and so for its own items.
fn repaired(item: &Value) -> Option<Value> {
    let mut item = item.as_object()?.clone();
    for key in LISTS {
        let Some(found) = item.get(key) else {
            continue;
        };
        if found.is_array() || found.is_null() {
            continue;
        }
        let decoded = found
            .as_str()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .filter(Value::is_array);
        match decoded {
            Some(list) => item.insert(key.to_owned(), list),
            None => item.remove(key),
        };
    }
    if let Some(Value::Array(inner)) = item.get("item") {
        let kept: Vec<Value> = inner.iter().filter_map(repaired).collect();
        item.insert("item".to_owned(), Value::Array(kept));
    }
    Some(Value::Object(item))
}

/// The resource of a repository row (`FH7.191`).
fn resource(record: &Map<String, Value>, offset: &str) -> Value {
    let stored = given(record, "questionnaire")
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|value| value.as_object().cloned());
    let mut out = if let Some(stored) = stored {
        Value::Object(stored)
    } else {
        // What is stored cannot be read: what the row itself says.
        let mut out = json!({ "status": given(record, "status").unwrap_or("unknown") });
        if let Some(name) = given(record, "name") {
            out["title"] = json!(name);
        }
        out
    };
    if let Some(Value::Array(items)) = out.get("item") {
        let kept: Vec<Value> = items.iter().filter_map(repaired).collect();
        out["item"] = Value::Array(kept);
    }
    out["resourceType"] = json!("Questionnaire");
    out["id"] = json!(given(record, "uuid"));
    out["meta"] = json!({ "versionId": given(record, "version").unwrap_or("1") });
    if let Some(changed) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    if let Some(url) = given(record, "source_url") {
        out["url"] = json!(url);
    }
    out
}

/// What else a search may ask: title starts, and codes.
#[derive(Default)]
struct Search {
    by: ByPatient,
    titles: Vec<Vec<String>>,
    codes: Vec<Vec<String>>,
}

fn meets(search: &Search, record: &Map<String, Value>) -> bool {
    let name = given(record, "name").unwrap_or_default().to_lowercase();
    let code = given(record, "code").unwrap_or_default();
    search
        .titles
        .iter()
        .all(|any| any.iter().any(|s| name.starts_with(&s.to_lowercase())))
        && search.codes.iter().all(|any| any.iter().any(|c| c == code))
}

async fn found(conn: &mut PgConnection, search: Search) -> Result<Vec<Value>, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::QuestionnaireRepository).await?;
    let mut rows = fhir_questionnaires::search(conn, &search.by.ids).await?;
    rows.retain(|row| meets(&search, row));
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(search
        .by
        .page(rows)
        .iter()
        .map(|row| resource(row, &offset))
        .collect())
}

/// `GET /fhir/Questionnaire/:uuid` (`FH7.190`): a definition, the same for
/// every caller the route allows.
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
    let search = Search {
        by: ByPatient::one(uuid),
        ..Search::default()
    };
    let mut resources = found(conn, search).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!({ "error": "Not Found" }))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/Questionnaire` (`FH7.190`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn list(
    conn: &mut PgConnection,
    site: &str,
    query: Option<&str>,
    _asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    let mut search = Search::default();
    let mut rest = Vec::new();
    for (key, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()).into_owned() {
        let values: Vec<String> = value
            .split(',')
            .filter(|v| !v.is_empty())
            .map(|v| v.rsplit_once('|').map_or(v, |(_, code)| code).to_owned())
            .collect();
        match key.as_str() {
            "title" if !values.is_empty() => search.titles.push(values),
            "questionnaire-code" if !values.is_empty() => search.codes.push(values),
            // A questionnaire is no patient's: that parameter finds nothing.
            "patient" => rest.push(("unknown".to_owned(), value)),
            // OpenEMR's questionnaire forms know no `_lastUpdated`, so any
            // search by it finds nothing (`FH7.314`).
            _ if key == "_lastUpdated" || key.starts_with("_lastUpdated:") => {
                rest.push(("unknown".to_owned(), value));
            }
            _ => rest.push((key, value)),
        }
    }
    search.by = match by_patient(&rest) {
        Ok(by) => by,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, search).await?;
    bundle(conn, site, "Questionnaire", resources).await
}

#[cfg(test)]
mod tests {
    use super::{repaired, resource};
    use serde_json::json;

    #[test]
    fn items_are_repaired_or_lose_what_cannot_be() {
        let item = json!({
            "linkId": "1",
            "enableWhen": "[{\"question\": \"x\"}]",
            "answerOption": "",
            "initial": "not json",
            "item": [{ "linkId": "1.1", "extension": "[]" }, "stray"],
        });
        let out = repaired(&item).expect("an item");
        assert_eq!(out["enableWhen"][0]["question"], "x");
        assert!(out.get("answerOption").is_none() && out.get("initial").is_none());
        assert_eq!(out["item"].as_array().map(Vec::len), Some(1));
        assert_eq!(out["item"][0]["extension"], json!([]));
    }

    #[test]
    fn an_unreadable_row_still_has_a_status() {
        let record = json!({ "uuid": "x", "questionnaire": "not json", "status": "active" });
        let out = resource(record.as_object().expect("object"), "+00:00");
        assert_eq!(out["status"], "active");
        assert_eq!(out["resourceType"], "Questionnaire");
    }
}
