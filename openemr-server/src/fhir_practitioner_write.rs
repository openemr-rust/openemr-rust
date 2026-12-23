//! `POST /fhir/Practitioner` and `PUT /fhir/Practitioner/:uuid` (`spec/fhir`
//! `FH7.208`–`FH7.212`): `FhirPractitionerSerializer` and
//! `FhirPractitionerService::parseFhirResource`, then the standard API's
//! practitioner writes.

use std::time::{SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::api::server_error;
use crate::api_records::{Recorded, change_practitioner, insert_practitioner};
use crate::fhir_encounter::Asking;
use crate::fhir_patient_write::{
    construct, ends, invalid, items, period, set, text, thrown, validated,
};
use crate::fhir_practitioner;

/// The members `FHIRPractitioner` has, with those of `FHIRDomainResource`
/// and `FHIRResource` (`FH7.208`).
const MEMBERS: [&str; 18] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "active",
    "name",
    "telecom",
    "address",
    "gender",
    "birthDate",
    "photo",
    "qualification",
    "communication",
];

/// The members whose constructor takes only a list (`FH7.208`).
const LISTS: [&str; 10] = [
    "identifier",
    "name",
    "telecom",
    "address",
    "photo",
    "qualification",
    "communication",
    "contained",
    "extension",
    "modifierExtension",
];

/// The NPI's system (`FhirCodeSystemConstants::PROVIDER_NPI`).
const NPI: &str = "http://hl7.org/fhir/sid/us-npi";

/// `FhirPractitionerSerializer::deserialize`'s failures, in its order
/// (`FH7.210`).
fn deserialized(body: &Value) -> Result<(), String> {
    for item in items(set(Some(body), "telecom")) {
        construct(Some(item), &[])?;
        period(Some(item))?;
    }
    for item in items(set(Some(body), "address")) {
        construct(Some(item), &["line"])?;
        period(Some(item))?;
    }
    for item in items(set(Some(body), "identifier")) {
        construct(Some(item), &[])?;
    }
    for item in items(set(Some(body), "name")) {
        construct(Some(item), &["given", "prefix", "suffix"])?;
    }
    Ok(())
}

/// The end `getPeriodTimestamps` finds for an address, which may have no
/// period.
fn end_of(address: &Value) -> Result<Option<i64>, String> {
    match set(Some(address), "period") {
        Some(period) => Ok(ends(period)?.0),
        None => Ok(None),
    }
}

/// The address `parseFhirResource` keeps (`FH7.209`): the last with no end,
/// else, when the first has an end, the one ending last.
fn chosen_address(addresses: &[&Value]) -> Result<Option<Value>, String> {
    let Some(&first) = addresses.first() else {
        return Ok(None);
    };
    let mut active = first;
    let mut latest = end_of(first)?;
    for &address in addresses {
        match (end_of(address)?, latest) {
            (None, _) => active = address,
            (Some(end), Some(most)) if end > most => {
                latest = Some(end);
                active = address;
            }
            _ => {}
        }
    }
    Ok(Some(active.clone()))
}

/// PHP's `uniqid($prefix)`: the prefix, then the time in seconds and
/// microseconds as hex.
fn uniqid(prefix: &str) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{prefix}{:08x}{:05x}", now.as_secs(), now.subsec_micros())
}

/// `FhirPractitionerService::parseFhirResource` (`FH7.209`), or what PHP
/// throws.
fn fields(body: &Value) -> Result<Map<String, Value>, String> {
    let mut data = Map::new();
    let names = items(set(Some(body), "name"));
    if !names.is_empty() {
        let official = names
            .iter()
            .find(|name| text(set(Some(name), "use")) == "official")
            .copied();
        let given = items(set(official, "given"));
        data.insert("lname".to_owned(), json!(text(set(official, "family"))));
        data.insert("fname".to_owned(), json!(text(given.first().copied())));
        data.insert("mname".to_owned(), json!(text(given.get(1).copied())));
    }
    let addresses = items(set(Some(body), "address"));
    if let Some(address) = chosen_address(&addresses)? {
        let lines: Vec<String> = items(set(Some(&address), "line"))
            .into_iter()
            .map(|line| text(Some(line)))
            .collect();
        data.insert("street".to_owned(), json!(lines.join("\n")));
        for (member, column) in [("postalCode", "zip"), ("city", "city"), ("state", "state")] {
            data.insert(column.to_owned(), json!(text(set(Some(&address), member))));
        }
    }
    for point in items(set(Some(body), "telecom")) {
        let system = text(set(Some(point), "system"));
        let value = json!(text(set(Some(point), "value")));
        let column = match (system.as_str(), text(set(Some(point), "use")).as_str()) {
            ("email", _) => "email",
            ("phone", "mobile") => "phonecell",
            ("phone", "home") => "phone",
            ("phone", "work") => "phonew1",
            _ => continue,
        };
        data.insert(column.to_owned(), value);
    }
    for identifier in items(set(Some(body), "identifier")) {
        if text(set(Some(identifier), "system")) == NPI {
            data.insert(
                "npi".to_owned(),
                json!(text(set(Some(identifier), "value"))),
            );
        }
    }
    Ok(data)
}

/// The fields of `body`, or the answer.
fn prepared(body: &Map<String, Value>) -> Result<Map<String, Value>, Response> {
    validated(body, ("Practitioner", &MEMBERS, &LISTS))?;
    let body = Value::Object(body.clone());
    deserialized(&body).map_err(|message| thrown(&message))?;
    fields(&body).map_err(|message| thrown(&message))
}

/// `POST /fhir/Practitioner` (`FH7.211`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let mut data = match prepared(body) {
        Ok(data) => data,
        Err(answer) => return Ok(answer),
    };
    let name = format!("{}{}", text(data.get("lname")), text(data.get("fname")));
    data.insert("username".to_owned(), json!(uniqid(&name)));
    Ok(match insert_practitioner(conn, &data).await? {
        Recorded::Created(id, uuid) => (
            StatusCode::CREATED,
            Json(json!({ "id": id, "uuid": uuid.to_string() })),
        )
            .into_response(),
        Recorded::Refused(messages) => invalid(&messages),
        Recorded::Broken | Recorded::Updated => server_error(),
    })
}

/// `PUT /fhir/Practitioner/:uuid` (`FH7.211`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn update(
    conn: &mut PgConnection,
    username: &str,
    uuid: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let data = match prepared(body) {
        Ok(data) => data,
        Err(answer) => return Ok(answer),
    };
    match change_practitioner(conn, uuid, &data).await? {
        Recorded::Updated => fhir_practitioner::one(conn, uuid, Asking::Staff(username)).await,
        Recorded::Refused(messages) => Ok(invalid(&messages)),
        Recorded::Broken | Recorded::Created(..) => Ok(server_error()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{deserialized, fields, uniqid};

    #[test]
    fn the_fields_are_those_openemr_takes() {
        let data = fields(&json!({
            "name": [{"use": "official", "family": "Doc", "given": ["Golden", "M"]}],
            "address": [{"line": ["1 A", "B"], "city": "C"}, {"line": ["2"], "city": "D", "period": {"end": "1999-01-01"}}],
            "telecom": [{"system": "phone", "value": "1", "use": "home"}, {"system": "email", "value": "e", "use": "mobile"}],
            "identifier": [{"system": "http://hl7.org/fhir/sid/us-npi", "value": "1234567893"}]
        }))
        .unwrap();
        assert_eq!(data["lname"], "Doc");
        assert_eq!(data["street"], "1 A\nB");
        assert_eq!(data["phone"], "1");
        assert_eq!(data["email"], "e");
        assert_eq!(data["npi"], "1234567893");
        // With no periods the last address is kept.
        let last = fields(&json!({"address": [{"city": "C"}, {"city": "D"}]})).unwrap();
        assert_eq!(last["city"], "D");
        assert!(fields(&json!({"address": [{"period": []}]})).is_err());
        assert!(deserialized(&json!({"name": [{"given": "x"}]})).is_err());
        assert!(uniqid("Ab").starts_with("Ab") && uniqid("").len() == 13);
    }
}
