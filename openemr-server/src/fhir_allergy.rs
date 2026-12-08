//! The FHIR `AllergyIntolerance` resource (`fhir:FH7.44`–`FH7.49`), as
//! OpenEMR's `FhirAllergyIntoleranceService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::records::{self, Table};
use openemr_db::{codes, fhir_allergies};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_condition::system;
use crate::fhir_encounter::{Asking, coding, given, instant};
use crate::fhir_search::{Refused, bundle, full_uuid, not_a_uuid, refused};

/// The codes of `TYPE:code;TYPE:code`, each once: its system when it has a
/// FHIR one, its code, and the text to look its description up by.
fn parsed(list: &str) -> Vec<(Option<&'static str>, &str, &str)> {
    let mut out: Vec<(Option<&'static str>, &str, &str)> = Vec::new();
    for one in list.split(';').map(str::trim).filter(|one| !one.is_empty()) {
        let (kind, code) = one.split_once(':').unwrap_or(("", one));
        let system = system(kind);
        if !code.is_empty() && !out.iter().any(|(s, c, _)| *s == system && *c == code) {
            out.push((system, code, one));
        }
    }
    out
}

fn a_coding(system: Option<&str>, code: &str, display: Option<&str>) -> Value {
    let mut out = coding(system.unwrap_or_default(), code, display);
    if system.is_none()
        && let Some(map) = out.as_object_mut()
    {
        map.shift_remove("system");
    }
    out
}

/// What the person is allergic to: each diagnosis code with its description,
/// or else the title.
async fn substance(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
) -> Result<Value, openemr_db::Error> {
    let mut codings = Vec::new();
    for (system, code, text) in parsed(given(record, "diagnosis").unwrap_or_default()) {
        let described = codes::lookup_description(conn, text).await?;
        let display = Some(described.as_str())
            .filter(|d| !d.is_empty())
            .or_else(|| given(record, "title"));
        codings.push(a_coding(system, code, display));
    }
    if codings.is_empty() {
        let absent = "http://terminology.hl7.org/CodeSystem/data-absent-reason";
        codings.push(coding(absent, "unknown", Some("Unknown")));
    }
    Ok(json!({ "coding": codings }))
}

/// The reaction, as codes where its list gives some, and as text always
/// (`FH7.46`).
fn reaction(record: &Map<String, Value>) -> Option<Value> {
    let stored = given(record, "reaction").filter(|r| *r != "unassigned")?;
    let title = given(record, "reaction_title").unwrap_or(stored);
    let codings: Vec<Value> = parsed(given(record, "reaction_codes").unwrap_or_default())
        .into_iter()
        .map(|(system, code, _)| a_coding(system, code, Some(title)))
        .collect();
    let mut manifestation = json!({ "text": title });
    if !codings.is_empty() {
        manifestation["coding"] = Value::Array(codings);
    }
    Some(json!([{ "manifestation": [manifestation] }]))
}

fn criticality(severity: &str) -> Option<&'static str> {
    Some(match severity {
        "mild" | "mild_to_moderate" | "moderate" => "low",
        "moderate_to_severe" | "severe" | "life_threatening_severity" | "fatal" => "high",
        "unassigned" => "unable-to-assess",
        _ => return None,
    })
}

fn clinical(record: &Map<String, Value>) -> (&'static str, &'static str) {
    let ended = given(record, "enddate").is_some();
    if ended && given(record, "outcome") == Some("1") {
        ("resolved", "Resolved")
    } else if ended {
        ("inactive", "Inactive")
    } else {
        ("active", "Active")
    }
}

fn narrative(title: &str) -> Value {
    let text = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let div = format!("<div xmlns='http://www.w3.org/1999/xhtml'>{text}</div>");
    json!({ "status": "additional", "div": div })
}

/// The resource of an allergy (`FH7.45`), `code` what it is to and `offset`
/// the database session's.
fn resource(record: &Map<String, Value>, code: &Value, offset: &str) -> Value {
    let terminology = "http://terminology.hl7.org/CodeSystem/allergyintolerance";
    let (status, display) = clinical(record);
    let verification = given(record, "verification").map_or_else(
        || ("unconfirmed", Some("Unconfirmed")),
        |code| (code, given(record, "verification_title")),
    );
    let mut out = json!({
        "resourceType": "AllergyIntolerance",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1" },
        "clinicalStatus": { "coding": [
            coding(&format!("{terminology}-clinical"), status, Some(display))
        ] },
        "verificationStatus": { "coding": [
            coding(&format!("{terminology}-verification"), verification.0, verification.1)
        ] },
        "category": ["medication"],
        "code": code,
    });
    if let Some(updated) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(updated, offset));
    }
    if let Some(title) = given(record, "title") {
        out["text"] = narrative(title);
    }
    if let Some(level) = given(record, "severity_al").and_then(criticality) {
        out["criticality"] = json!(level);
    }
    for (key, member, to) in [
        ("puuid", "patient", "Patient"),
        ("recorder_uuid", "recorder", "Practitioner"),
    ] {
        if let Some(id) = given(record, key) {
            out[member] = json!({ "reference": format!("{to}/{id}") });
        }
    }
    if let Some(reaction) = reaction(record) {
        out["reaction"] = reaction;
    }
    out
}

/// A search: the sets each allergy's uuid and patient must be in, and the
/// page.
#[derive(Debug, Default, PartialEq, Eq)]
struct Search {
    ids: Vec<Vec<Uuid>>,
    patients: Vec<Vec<Uuid>>,
    limit: usize,
    offset: usize,
}

/// The search of the parameters `pairs` (`FH7.44`, `FH7.49`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let mut search = Search::default();
    for (key, value) in pairs {
        let (name, modifier) = match key.split_once(':') {
            Some((name, modifier)) => (name, Some(modifier)),
            None => (key.as_str(), None),
        };
        if ["_lastUpdated", "_sort", "_revinclude"].contains(&name) {
            return Err(Refused::NotBuilt);
        }
        let values: Vec<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
        if values.is_empty() {
            continue;
        }
        if modifier.is_some() && ["_id", "patient"].contains(&name) {
            return Err(Refused::NotBuilt);
        }
        match name {
            "_count" => search.limit = value.parse().unwrap_or(0),
            "_offset" => search.offset = value.parse().unwrap_or(0),
            "_id" => search
                .ids
                .push(values.iter().filter_map(|v| full_uuid(v)).collect()),
            "patient" => search.patients.push(
                values
                    .iter()
                    .filter_map(|v| full_uuid(v.strip_prefix("Patient/").unwrap_or(v)))
                    .collect(),
            ),
            _ => search.ids.push(Vec::new()),
        }
    }
    Ok(search)
}

/// The resources of `search` that `asking` may see, one page of them.
async fn found(
    conn: &mut PgConnection,
    mut search: Search,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [Table::Lists, Table::PatientData, Table::Users] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.patients.push(vec![patient]);
    }
    let mut rows = fhir_allergies::search(conn, &search.ids, &search.patients).await?;
    if search.limit > 0 {
        rows = rows
            .into_iter()
            .skip(search.offset)
            .take(search.limit)
            .collect();
    }
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let mut resources = Vec::new();
    for row in &rows {
        let code = substance(conn, row).await?;
        resources.push(resource(row, &code, &offset));
    }
    Ok(resources)
}

/// `GET /fhir/AllergyIntolerance/:uuid` (`FH7.44`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn one(
    conn: &mut PgConnection,
    id: &str,
    asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    let Some(uuid) = full_uuid(id) else {
        return Ok(not_a_uuid());
    };
    let by_id = Search {
        ids: vec![vec![uuid]],
        ..Search::default()
    };
    Ok(found(conn, by_id, asking)
        .await?
        .into_iter()
        .next()
        .map_or_else(
            || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
            |resource| Json(resource).into_response(),
        ))
}

/// `GET /fhir/AllergyIntolerance` (`FH7.44`).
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
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    let search = match search(&pairs) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, search, asking).await?;
    bundle(conn, site, "AllergyIntolerance", resources).await
}

#[cfg(test)]
mod tests {
    use super::{criticality, parsed, reaction, resource};
    use serde_json::json;

    #[test]
    fn each_code_is_sent_once_and_an_unlisted_reaction_as_text() {
        let codes = parsed("RXCUI:7980;LOCAL:7;RXCUI:7980");
        assert_eq!(codes.len(), 2);
        assert_eq!(codes[1].0, None);
        let record = json!({"reaction": "sneezing"});
        let out = reaction(record.as_object().expect("object")).expect("reaction");
        assert_eq!(out[0]["manifestation"][0], json!({"text": "sneezing"}));
        let none = json!({"reaction": "unassigned"});
        assert!(reaction(none.as_object().expect("object")).is_none());
    }

    #[test]
    fn severity_and_title_are_carried_safely() {
        assert_eq!(criticality("moderate"), Some("low"));
        assert_eq!(criticality("fatal"), Some("high"));
        assert_eq!(criticality(""), None);
        let record = json!({"title": "<b>&", "severity_al": "odd"});
        let out = resource(record.as_object().expect("object"), &json!({}), "+00:00");
        let div = out["text"]["div"].as_str().expect("div");
        assert!(div.contains(">&lt;b&gt;&amp;</div>"), "{div}");
        assert!(out.get("criticality").is_none());
    }
}
