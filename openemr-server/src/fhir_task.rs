//! The FHIR `Task` resource (`fhir:FH7.184`–`FH7.186`), as OpenEMR's
//! `FhirTaskService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_tasks::{self, Search};
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_encounter::{Asking, coding, given, instant};
use crate::fhir_search::{
    Refused, bundle, by_patient_changed, date_time, full_uuid, not_a_uuid, refused,
};

fn reference(record: &Map<String, Value>, prefix: &str) -> Option<Value> {
    let kind = given(record, &format!("{prefix}_type"))?;
    let id = given(record, &format!("{prefix}_uuid"))?;
    Some(json!({ "reference": format!("{kind}/{id}"), "type": kind }))
}

fn text_concept(text: Option<&str>) -> Option<Value> {
    text.map(|text| json!({ "text": text }))
}

/// A concept from a system and code, a display and text, any of them.
fn concept(
    system: Option<&str>,
    code: Option<&str>,
    display: Option<&str>,
    text: Option<&str>,
) -> Value {
    let mut out = json!({});
    if let (Some(system), Some(code)) = (system, code) {
        out["coding"] = json!([coding(system, code, display)]);
    }
    if let Some(text) = text {
        out["text"] = json!(text);
    }
    out
}

/// One `input` or `output`, by the kind of value it holds.
fn parameter(row: &Map<String, Value>) -> Value {
    let text = given(row, "value_text");
    let mut out = json!({
        "type": concept(
            given(row, "type_system"),
            given(row, "type_code"),
            given(row, "type_display"),
            given(row, "type_text"),
        ),
    });
    match given(row, "value_element") {
        Some("valueReference") => {
            if let (Some(kind), Some(id)) = (given(row, "value_type"), given(row, "value_uuid")) {
                out["valueReference"] =
                    json!({ "reference": format!("{kind}/{id}"), "type": kind });
                if let Some(display) = given(row, "value_display") {
                    out["valueReference"]["display"] = json!(display);
                }
            }
        }
        Some("valueCodeableConcept") => {
            out["valueCodeableConcept"] = concept(
                given(row, "value_system"),
                given(row, "value_code"),
                given(row, "value_display"),
                text,
            );
        }
        Some(kind @ ("valueCanonical" | "valueUrl" | "valueMarkdown")) => {
            out[kind] = json!(text.unwrap_or_default());
        }
        _ => out["valueString"] = json!(text.unwrap_or_default()),
    }
    out
}

fn parameters(record: &Map<String, Value>, key: &str) -> Vec<Value> {
    record
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .map(parameter)
        .collect()
}

/// The resource of a task (`FH7.185`).
fn resource(record: &Map<String, Value>, offset: &str) -> Value {
    let mut out = json!({
        "resourceType": "Task",
        "id": given(record, "uuid"),
        "meta": { "versionId": given(record, "version").unwrap_or("1") },
        "status": given(record, "status").unwrap_or("requested"),
        "intent": given(record, "intent").unwrap_or("order"),
    });
    if let Some(changed) = given(record, "last_modified") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
        out["lastModified"] = json!(instant(changed, offset));
    }
    if let Some(reason) = text_concept(given(record, "status_reason")) {
        out["statusReason"] = reason;
    }
    if let Some(business) = text_concept(given(record, "business_status")) {
        out["businessStatus"] = business;
    }
    for key in ["priority", "description"] {
        if let Some(value) = given(record, key) {
            out[key] = json!(value);
        }
    }
    if let (Some(code), Some(system)) = (given(record, "code"), given(record, "code_system")) {
        out["code"] = json!({ "coding": [coding(system, code, None)] });
    }
    if let Some(patient) = given(record, "puuid") {
        out["for"] = json!({ "reference": format!("Patient/{patient}"), "type": "Patient" });
    }
    for (member, prefix) in [
        ("focus", "focus"),
        ("requester", "requester"),
        ("owner", "owner"),
    ] {
        if let Some(found) = reference(record, prefix) {
            out[member] = found;
        }
    }
    if let Some(parent) = given(record, "part_of_uuid") {
        out["partOf"] = json!([{ "reference": format!("Task/{parent}"), "type": "Task" }]);
    }
    if let Some(authored) = given(record, "authored_on") {
        out["authoredOn"] = json!(instant(authored, offset));
    }
    for (member, key) in [("input", "inputs"), ("output", "outputs")] {
        let all = parameters(record, key);
        if !all.is_empty() {
            out[member] = Value::Array(all);
        }
    }
    out
}

/// `Type/uuid` or a bare uuid, as a reference search value.
fn referenced(value: &str) -> Option<(Option<String>, uuid::Uuid)> {
    match value.split_once('/') {
        Some((kind, id)) => Some((Some(kind.to_owned()), full_uuid(id)?)),
        None => Some((None, full_uuid(value)?)),
    }
}

/// The search of `pairs` (`FH7.184`) and what it pages by.
fn search(pairs: &[(String, String)]) -> Result<(Search, crate::fhir_search::ByPatient), Refused> {
    let mut wanted = Search::default();
    let (mut rest, mut authored) = (Vec::new(), Vec::new());
    for (key, value) in pairs {
        let values = || value.split(',').filter(|v| !v.is_empty());
        let reference = match key.as_str() {
            "focus" => Some("focus"),
            "owner" => Some("owner"),
            "requester" => Some("requester"),
            "part-of" => Some("part_of"),
            _ => None,
        };
        match key.as_str() {
            _ if value.is_empty() => {}
            "status" => wanted.statuses.push(values().map(str::to_owned).collect()),
            "code" => wanted.codes.push(
                values()
                    .map(|v| v.rsplit_once('|').map_or(v, |(_, code)| code).to_owned())
                    .collect(),
            ),
            "subject" => rest.push(("patient".to_owned(), value.clone())),
            "authored-on" => authored.extend(date_time("authored-on", value)?),
            _ if key.starts_with("authored-on:") => return Err(Refused::NotBuilt),
            _ if reference.is_some() => {
                let name = reference.unwrap_or_default();
                wanted
                    .references
                    .push((name, values().filter_map(referenced).collect()));
            }
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    let mut by = by_patient_changed(&rest)?;
    by.dated = authored;
    wanted.ids.clone_from(&by.ids);
    wanted.patients.clone_from(&by.patients);
    Ok((wanted, by))
}

async fn found(
    conn: &mut PgConnection,
    (mut wanted, by): (Search, crate::fhir_search::ByPatient),
    asking: Asking<'_>,
    entry: Option<Uuid>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [Table::Task, Table::PatientData] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        wanted.patients.push(vec![patient]);
    }
    if let Some(entry) = entry {
        wanted.references.push(("owner", vec![(None, entry)]));
    }
    let rows = fhir_tasks::search(conn, &wanted).await?;
    let rows = by.changed(conn, rows, "last_modified").await?;
    let rows = by.dated(conn, rows, "authored_on").await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(by
        .page(rows)
        .iter()
        .map(|row| resource(row, &offset))
        .collect())
}

/// `GET /fhir/Task/:uuid` (`FH7.184`); `entry` is the address book entry the
/// client is limited to (`FH7.344`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn one(
    conn: &mut PgConnection,
    id: &str,
    asking: Asking<'_>,
    entry: Option<Uuid>,
) -> Result<Response, openemr_db::Error> {
    let Some(uuid) = full_uuid(id) else {
        return Ok(not_a_uuid());
    };
    let wanted = Search {
        ids: vec![vec![uuid]],
        ..Search::default()
    };
    let by = crate::fhir_search::ByPatient::one(uuid);
    let mut resources = found(conn, (wanted, by), asking, entry).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/Task` (`FH7.184`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn list(
    conn: &mut PgConnection,
    site: &str,
    query: Option<&str>,
    asking: Asking<'_>,
    entry: Option<Uuid>,
) -> Result<Response, openemr_db::Error> {
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    let wanted = match search(&pairs) {
        Ok(wanted) => wanted,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, wanted, asking, entry).await?;
    bundle(conn, site, "Task", resources).await
}

#[cfg(test)]
mod tests {
    use super::{referenced, resource};
    use serde_json::json;

    #[test]
    fn a_code_is_not_given_a_display_it_lacks() {
        let record = json!({
            "uuid": "x", "code": "fulfill", "code_system": "http://example.org/s",
            "inputs": [{ "value_element": "valueString" }],
        });
        let out = resource(record.as_object().expect("object"), "+00:00");
        assert!(out["code"]["coding"][0].get("display").is_none());
        assert_eq!(out["input"][0]["valueString"], "");
    }

    #[test]
    fn a_reference_has_a_type_and_a_uuid() {
        let id = "00000000-0000-4000-8000-000000000001";
        assert!(referenced(&format!("Practitioner/{id}")).is_some_and(|(k, _)| k.is_some()));
        assert!(referenced(id).is_some_and(|(k, _)| k.is_none()));
        assert!(referenced("Practitioner/nope").is_none());
    }
}
