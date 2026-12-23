//! The FHIR `RelatedPerson` resource (`fhir:FH7.109`–`FH7.113`), as OpenEMR's
//! `FhirRelatedPersonService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_related_persons::{self, Reached};
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::{Asking, coding, given, instant};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, full_uuid, not_a_uuid, refused,
};

const ROLES: &str = "http://terminology.hl7.org/CodeSystem/v3-RoleCode";
const PROFILE: &str = "http://hl7.org/fhir/us/core/StructureDefinition/us-core-relatedperson";

/// `value` of a record when it is one of `allowed`.
fn one_of<'a>(record: &'a Map<String, Value>, key: &str, allowed: &[&str]) -> Option<&'a str> {
    given(record, key).filter(|v| allowed.contains(v))
}

/// The relationship: coded when the list holds it, else its stored words
/// (`FH7.111`).
fn relationship(person: &Map<String, Value>) -> Option<Value> {
    let stored = given(person, "relationship")?;
    Some(match given(person, "relation_title") {
        Some(title) => json!({ "coding": [coding(ROLES, stored, Some(title))] }),
        None => json!({ "text": stored }),
    })
}

fn name(person: &Map<String, Value>) -> Value {
    let mut out = json!({ "use": "official" });
    if let Some(family) = given(person, "last_name") {
        out["family"] = json!(family);
    }
    let given_names: Vec<&str> = ["first_name", "middle_name"]
        .into_iter()
        .filter_map(|key| given(person, key))
        .collect();
    if !given_names.is_empty() {
        out["given"] = json!(given_names);
    }
    if let Some(title) = given(person, "title") {
        out["prefix"] = json!([title]);
    }
    out
}

fn telecom(record: &Map<String, Value>) -> Option<Value> {
    let mut out = json!({ "value": given(record, "value")? });
    let systems = ["phone", "fax", "email", "pager", "url", "sms", "other"];
    if let Some(system) = one_of(record, "system", &systems) {
        out["system"] = json!(system);
    }
    if let Some(usage) = one_of(record, "use", &["home", "work", "temp", "old", "mobile"]) {
        out["use"] = json!(usage);
    }
    Some(out)
}

/// An address that says where; an ended one is `old` (`FH7.111`).
fn address(record: &Map<String, Value>, offset: &str) -> Option<Value> {
    let mut out = json!({});
    let lines: Vec<&str> = ["line1", "line2"]
        .into_iter()
        .filter_map(|key| given(record, key))
        .collect();
    if !lines.is_empty() {
        out["line"] = json!(lines);
    }
    for (key, member) in [
        ("city", "city"),
        ("state", "state"),
        ("postal_code", "postalCode"),
        ("country", "country"),
    ] {
        if let Some(value) = given(record, key) {
            out[member] = json!(value);
        }
    }
    if out.as_object().is_none_or(Map::is_empty) {
        return None;
    }
    if let Some(kind) = one_of(record, "type", &["postal", "physical", "both"]) {
        out["type"] = json!(kind);
    }
    let ended = given(record, "period_end");
    let usage = one_of(record, "use", &["home", "work", "temp", "old", "billing"]);
    if let Some(usage) = ended.map(|_| "old").or(usage) {
        out["use"] = json!(usage);
    }
    let mut period = json!({});
    for (key, member) in [("period_start", "start"), ("period_end", "end")] {
        if let Some(when) = given(record, key) {
            // With milliseconds, as OpenEMR writes an address's period.
            period[member] = json!(format!("{}.000{offset}", when.replacen(' ', "T", 1)));
        }
    }
    if period.as_object().is_some_and(|p| !p.is_empty()) {
        out["period"] = period;
    }
    Some(out)
}

/// The resource of a related person (`FH7.110`).
fn resource(person: &Map<String, Value>, reached: &Reached, offset: &str) -> Value {
    let mut out = json!({
        "resourceType": "RelatedPerson",
        "id": given(person, "uuid"),
        "meta": {
            "versionId": "1",
            "profile": [PROFILE, format!("{PROFILE}|7.0.0"), format!("{PROFILE}|8.0.0")],
        },
        "active": given(person, "current").is_some(),
        "name": [name(person)],
    });
    if let Some(changed) = given(person, "date_updated") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    if let Some(patient) = given(person, "puuid") {
        out["patient"] = json!({ "reference": format!("Patient/{patient}"), "type": "Patient" });
    }
    if let Some(relationship) = relationship(person) {
        out["relationship"] = json!([relationship]);
    }
    let telecoms: Vec<Value> = reached.telecoms.iter().filter_map(telecom).collect();
    if !telecoms.is_empty() {
        out["telecom"] = Value::Array(telecoms);
    }
    let addresses: Vec<Value> = reached
        .addresses
        .iter()
        .filter_map(|a| address(a, offset))
        .collect();
    if !addresses.is_empty() {
        out["address"] = Value::Array(addresses);
    }
    out
}

/// The resources of `search` that `asking` may see, one page of them.
async fn found(
    conn: &mut PgConnection,
    mut search: ByPatient,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [Table::Person, Table::PatientData] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.patients.push(vec![patient]);
    }
    let people = fhir_related_persons::search(conn, &search.ids, &search.patients).await?;
    let people = search.changed(conn, people, "date_updated").await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let mut resources = Vec::new();
    for person in search.page(people) {
        let number = given(&person, "id").unwrap_or_default();
        let reached = fhir_related_persons::reached(conn, number).await?;
        resources.push(resource(&person, &reached, &offset));
    }
    Ok(resources)
}

/// `GET /fhir/RelatedPerson/:uuid` (`FH7.109`).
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
    let mut resources = found(conn, ByPatient::one(uuid), asking).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/RelatedPerson` (`FH7.109`).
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
    let search: Result<ByPatient, Refused> = by_patient_changed(&pairs);
    let search = match search {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, search, asking).await?;
    bundle(conn, site, "RelatedPerson", resources).await
}

#[cfg(test)]
mod tests {
    use super::{address, relationship};
    use serde_json::json;

    #[test]
    fn an_unlisted_relationship_keeps_its_words_and_gets_no_code() {
        let stored = json!({"relationship": "legal guardian"});
        let out = relationship(stored.as_object().expect("object")).expect("said");
        assert_eq!(out, json!({"text": "legal guardian"}));
        assert!(relationship(&serde_json::Map::new()).is_none());
    }

    #[test]
    fn an_address_gets_no_invented_start_and_none_when_it_says_nowhere() {
        let here = json!({"city": "Lakeside", "use": "home"});
        let out = address(here.as_object().expect("object"), "+00:00").expect("somewhere");
        assert!(out.get("period").is_none(), "{out}");
        let nowhere = json!({"use": "home", "type": "postal"});
        assert!(address(nowhere.as_object().expect("object"), "+00:00").is_none());
    }
}
