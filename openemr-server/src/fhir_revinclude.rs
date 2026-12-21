//! `_revinclude=Provenance:target` on a FHIR search (`fhir:FH7.307`–
//! `FH7.310`): each resource found followed by its provenance, as
//! OpenEMR's `FhirServiceBase::getAll` adds them.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::prescriptions::business_entity;
use openemr_db::records::{self, Table};
use serde_json::Value;
use sqlx::PgConnection;

use crate::api::{failure, server_error};
use crate::fhir_provenance::{TARGETS, resource};

/// What a search asks of `_revinclude`: the query without it, and whether
/// the provenance of what is found is wanted.
pub(crate) struct Revinclude {
    pub(crate) query: String,
    pub(crate) provenance: bool,
}

/// The `_revinclude` of `query`, when it has one. OpenEMR reads the last
/// one given and drops the parameter whatever it says (`FH7.307`).
pub(crate) fn asked(query: Option<&str>) -> Option<Revinclude> {
    let query = query?;
    let mut last = None;
    let mut kept = Vec::new();
    for part in query.split('&') {
        let (key, value) = form_urlencoded::parse(part.as_bytes())
            .next()
            .unwrap_or_default();
        if key == "_revinclude" {
            last = Some(value.into_owned());
        } else {
            kept.push(part);
        }
    }
    let last = last?;
    Some(Revinclude {
        query: kept.join("&"),
        provenance: last == "Provenance:target",
    })
}

/// `query` without `_sort`, when it has one: OpenEMR orders no search but
/// the patient's by it (`FH7.318`).
pub(crate) fn without_sort(query: &str) -> Option<String> {
    let named = |part: &&str| {
        let (key, _) = form_urlencoded::parse(part.as_bytes())
            .next()
            .unwrap_or_default();
        key == "_sort" || key.starts_with("_sort:")
    };
    let parts: Vec<&str> = query.split('&').collect();
    parts.iter().any(named).then(|| {
        parts
            .iter()
            .filter(|part| !named(part))
            .copied()
            .collect::<Vec<_>>()
            .join("&")
    })
}

/// The searches OpenEMR runs as several, each paged on its own, so that
/// with `_count` it cuts each part's resources and provenances apart.
const IN_PARTS: [&str; 5] = [
    "Condition",
    "DiagnosticReport",
    "DocumentReference",
    "Observation",
    "Procedure",
];

/// The resources whose provenance only a search includes: OpenEMR's
/// questionnaires name the primary business entity as their author.
const ONLY_INCLUDED: [&str; 1] = ["Questionnaire"];

/// The `_count` asked for, as a page's size; 0 when the search is not paged.
fn count(query: &str) -> usize {
    form_urlencoded::parse(query.as_bytes())
        .filter(|(key, _)| key == "_count")
        .last()
        .and_then(|(_, value)| value.parse().ok())
        .unwrap_or(0)
}

/// Whether `kind`'s search with `query` cannot yet include provenances
/// (`FH7.310`).
pub(crate) fn not_built(kind: &str, query: &str) -> bool {
    IN_PARTS.contains(&kind) && count(query) > 0
}

/// The search's `answer` with the provenance of each resource after it
/// (`FH7.308`, `FH7.309`), when `kind` has them.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn include(
    conn: &mut PgConnection,
    kind: &str,
    query: &str,
    answer: Response,
) -> Result<Response, openemr_db::Error> {
    let has = TARGETS.iter().any(|(known, _)| *known == kind) || ONLY_INCLUDED.contains(&kind);
    if answer.status() != StatusCode::OK || (!has && kind != "Person") {
        return Ok(answer);
    }
    let Ok(body) = axum::body::to_bytes(answer.into_body(), usize::MAX).await else {
        return Ok(server_error());
    };
    let Ok(mut bundle) = serde_json::from_slice::<Value>(&body) else {
        return Ok(server_error());
    };
    let Some(Value::Array(entries)) = bundle.get_mut("entry").map(Value::take) else {
        return Ok(Json(bundle).into_response());
    };
    if kind == "Person" {
        let message = "provenance record is not supported in this resource";
        return Ok(failure(StatusCode::INTERNAL_SERVER_ERROR, message, 0));
    }
    records::fill_missing_uuids(conn, Table::Facility).await?;
    let entity = business_entity(conn).await?;
    let url = bundle
        .pointer("/link/0/url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let mut out = Vec::with_capacity(entries.len() * 2);
    for entry in entries {
        let found = entity.map(|entity| {
            let id = entry["resource"]["id"].as_str().unwrap_or_default();
            let key = format!("{kind}-PSK-{id}");
            let provenance = resource(&key, kind, &entry["resource"], entity);
            serde_json::json!({ "fullUrl": format!("{url}/{key}"), "resource": provenance })
        });
        out.push(entry);
        out.extend(found);
    }
    let limit = count(query);
    if limit > 0 {
        out.truncate(limit);
    }
    bundle["total"] = out.len().into();
    bundle["entry"] = Value::Array(out);
    Ok(Json(bundle).into_response())
}

#[cfg(test)]
mod tests {
    use super::{asked, count, not_built, without_sort};

    #[test]
    fn a_sort_is_dropped_and_the_rest_kept() {
        assert_eq!(
            without_sort("patient=x&_sort=-date&_count=2").as_deref(),
            Some("patient=x&_count=2")
        );
        assert_eq!(without_sort("_sort:x=1").as_deref(), Some(""));
        assert_eq!(without_sort("patient=x"), None);
    }

    #[test]
    fn the_last_revinclude_is_read_and_dropped() {
        let found = asked(Some(
            "patient=x&_revinclude=Other&_revinclude=Provenance%3Atarget&_count=2",
        ))
        .expect("asked");
        assert!(found.provenance);
        assert_eq!(found.query, "patient=x&_count=2");
        let other = asked(Some("_revinclude=Provenance:target&_revinclude=Other")).expect("asked");
        assert!(!other.provenance);
        assert_eq!(other.query, "");
        assert!(asked(Some("patient=x")).is_none());
        assert!(asked(None).is_none());
    }

    #[test]
    fn only_a_paged_search_in_parts_is_refused() {
        assert_eq!(count("_count=3&x=1"), 3);
        assert_eq!(count("_count=nonsense"), 0);
        assert!(not_built("Condition", "_count=2"));
        assert!(!not_built("Condition", "patient=x"));
        assert!(!not_built("Encounter", "_count=2"));
    }
}
