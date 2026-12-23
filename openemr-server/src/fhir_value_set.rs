//! The FHIR `ValueSet` resource (`fhir:FH7.196`–`FH7.198`), a list of
//! codes, as OpenEMR's `FhirValueSetService` builds it. Only for staff who
//! hold `admin/super`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_value_sets;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::{Asking, given};
use crate::fhir_search::{Refused, bundle, by_patient_changed, refused};

const APPOINTMENT_TYPE: &str = "appointment-type";

/// A value set of `id`, titled `title`, with the codes of `options`.
fn value_set(id: &str, title: Option<&str>, options: &[Map<String, Value>]) -> Value {
    let concepts: Vec<Value> = options
        .iter()
        .map(|option| {
            let code = option
                .get("option_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let mut concept = json!({ "code": code });
            if let Some(display) = given(option, "title") {
                concept["display"] = json!(display);
            }
            concept
        })
        .collect();
    let mut out = json!({
        "resourceType": "ValueSet",
        "id": id,
        "status": "active",
        "compose": { "include": [{ "concept": concepts }] },
    });
    if let Some(title) = title {
        out["title"] = json!(title);
    }
    out
}

/// What was asked: the ids, and how it is paged.
struct Asked {
    ids: Vec<Vec<String>>,
    page: crate::fhir_search::ByPatient,
}

fn asked(pairs: &[(String, String)]) -> Result<Asked, Refused> {
    let mut ids = Vec::new();
    let mut rest = Vec::new();
    for (key, value) in pairs {
        match key.as_str() {
            "_id" if !value.is_empty() => ids.push(
                value
                    .split(',')
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
                    .collect(),
            ),
            "_count" | "_offset" | "_lastUpdated" => rest.push((key.clone(), value.clone())),
            _ if key.starts_with("_lastUpdated:") => return Err(Refused::NotBuilt),
            "_sort" => return Err(Refused::NotBuilt),
            _ => {}
        }
    }
    Ok(Asked {
        ids,
        page: by_patient_changed(&rest)?,
    })
}

async fn found(conn: &mut PgConnection, asked: &Asked) -> Result<Vec<Value>, openemr_db::Error> {
    let mut sets = Vec::new();
    // The calendar's categories come first, when asked for or no one is; a
    // search by change, naming no id, wants a category that meets it
    // (`FH7.315`).
    let unmet = asked.ids.is_empty() && !asked.page.changed.is_empty() && {
        let stamps = fhir_value_sets::category_changes(conn).await?;
        asked
            .page
            .changed(conn, stamps, "changed")
            .await?
            .is_empty()
    };
    if !unmet
        && asked
            .ids
            .iter()
            .all(|any| any.iter().any(|id| id == APPOINTMENT_TYPE))
    {
        let categories = fhir_value_sets::categories(conn).await?;
        if !categories.is_empty() {
            sets.push(value_set(APPOINTMENT_TYPE, None, &categories));
        }
    }
    let mut lists = fhir_value_sets::lists(conn, &asked.ids).await?;
    // A list changed when it did or its last option did, for each
    // `_lastUpdated` (`FH7.315`).
    for any in &asked.page.changed {
        let one = crate::fhir_search::ByPatient {
            changed: vec![any.clone()],
            ..crate::fhir_search::ByPatient::default()
        };
        let itself = one.changed(conn, lists.clone(), "last_updated").await?;
        let options = one
            .changed(conn, lists.clone(), "sublist_updated_date")
            .await?;
        lists.retain(|list| itself.contains(list) || options.contains(list));
    }
    for list in lists {
        let id = given(&list, "option_id").unwrap_or_default();
        let options = fhir_value_sets::options(conn, id).await?;
        if !options.is_empty() {
            sets.push(value_set(id, given(&list, "title"), &options));
        }
    }
    Ok(asked.page.page(sets))
}

/// OpenEMR's refusal of a caller without the right.
fn not_for_patients() -> Response {
    let message = "Organization policy does not have permit access resource";
    crate::api::failure(StatusCode::FORBIDDEN, message, 0)
}

/// `GET /fhir/ValueSet/:id` (`FH7.196`).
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
    let asked = Asked {
        ids: vec![vec![id.to_owned()]],
        page: crate::fhir_search::ByPatient::default(),
    };
    let mut sets = found(conn, &asked).await?;
    Ok(sets.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |set| Json(set).into_response(),
    ))
}

/// `GET /fhir/ValueSet` (`FH7.196`).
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
    let asked = match asked(&pairs) {
        Ok(asked) => asked,
        Err(why) => return Ok(refused(&why)),
    };
    let sets = found(conn, &asked).await?;
    bundle(conn, site, "ValueSet", sets).await
}

#[cfg(test)]
mod tests {
    use super::{asked, value_set};
    use serde_json::json;

    #[test]
    fn a_code_without_a_title_has_no_display() {
        let options = [
            json!({ "option_id": "a", "title": "A" }),
            json!({ "option_id": "0", "title": "" }),
        ]
        .map(|o| o.as_object().cloned().unwrap_or_default());
        let set = value_set("list", Some("List"), &options);
        assert_eq!(set["status"], "active");
        let concepts = &set["compose"]["include"][0]["concept"];
        assert_eq!(concepts[0]["display"], "A");
        assert!(concepts[1].get("display").is_none());
    }

    #[test]
    fn a_search_by_change_is_read_and_a_sort_is_not_built() {
        let pairs = [("_lastUpdated".to_owned(), "ge2020".to_owned())];
        let read = asked(&pairs).map(|a| a.page.changed.len());
        assert!(matches!(read, Ok(1)));
        for key in ["_sort", "_lastUpdated:missing"] {
            assert!(asked(&[(key.to_owned(), "x".to_owned())]).is_err(), "{key}");
        }
    }
}
