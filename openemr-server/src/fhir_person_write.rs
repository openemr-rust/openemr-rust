//! `POST /fhir/Person` and `PUT /fhir/Person/:uuid` (`spec/fhir`
//! `FH7.254`–`FH7.257`): `FhirGenericRestController` (8.6.0), then
//! `FhirPersonService` and `PractitionerService`, as the standard API's
//! practitioner writes (`AP6.41`–`AP6.43`).

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::api::server_error;
use crate::api_records::{Recorded, change_practitioner, insert_practitioner};
use crate::fhir_encounter::Asking;
use crate::fhir_generic_write::{checked, member};
use crate::fhir_patient_write::{invalid, is_array, items, set};
use crate::fhir_person;
use crate::fhir_write::outcome;

/// The NPI's identifier system.
const NPI: &str = "http://hl7.org/fhir/sid/us-npi";

/// The members `FHIRPerson` has, with those of `FHIRDomainResource` and
/// `FHIRResource` (`FH7.254`).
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
    "name",
    "telecom",
    "gender",
    "birthDate",
    "address",
    "photo",
    "managingOrganization",
    "active",
    "link",
];

/// The members whose constructor takes only a list (`FH7.254`).
const LISTS: [&str; 8] = [
    "identifier",
    "name",
    "telecom",
    "address",
    "link",
    "contained",
    "extension",
    "modifierExtension",
];

/// PHP's `$value[0]` of a decoded value: a list's first item, a string's
/// first byte as text.
fn first(value: Option<&Value>) -> Option<Value> {
    match value? {
        Value::Array(list) => list.first().cloned(),
        Value::Object(map) => map.get("0").cloned(),
        Value::String(text) => text
            .bytes()
            .next()
            .map(|b| json!(char::from(b).to_string())),
        _ => None,
    }
}

/// A text member, not empty.
fn text_of(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

/// `FhirPersonService::parseFhirResource` (`FH7.255`).
fn fields(body: &Value) -> Map<String, Value> {
    let at = |key: &str| set(Some(body), key);
    let mut data = Map::new();
    let mut put = |key: &str, value: String| {
        data.insert(key.to_owned(), json!(value));
    };
    for identifier in items(at("identifier")).into_iter().filter(|i| is_array(i)) {
        let system = member(Some(identifier), "system");
        if system == Some(&json!(NPI))
            && let Some(value) = text_of(member(Some(identifier), "value"))
        {
            put("npi", value);
            break;
        }
    }
    let names = match at("name") {
        Some(names @ (Value::Array(_) | Value::Object(_))) => items(Some(names)),
        _ => Vec::new(),
    };
    let official = names
        .iter()
        .find(|n| is_array(n) && member(Some(n), "use") == Some(&json!("official")))
        .copied();
    let name = official.or_else(|| match at("name") {
        Some(Value::Array(list)) => list.first().filter(|n| is_array(n)),
        _ => None,
    });
    if let Some(name) = name {
        if let Some(family) = text_of(member(Some(name), "family")) {
            put("lname", family);
        }
        let given = member(Some(name), "given").filter(|g| is_array(g));
        let given: Vec<&Value> = match given {
            Some(Value::Array(list)) => list.iter().collect(),
            _ => Vec::new(),
        };
        if let Some(first_name) = text_of(given.first().copied()) {
            put("fname", first_name);
        }
        if let Some(middle) = text_of(given.get(1).copied()) {
            put("mname", middle);
        }
        if let Some(prefix) = text_of(first(member(Some(name), "prefix")).as_ref()) {
            put("title", prefix);
        }
    }
    let address = match at("address") {
        Some(Value::Array(list)) => list.first().filter(|a| is_array(a)),
        _ => None,
    };
    if let Some(address) = address {
        if let Some(line) = text_of(first(member(Some(address), "line")).as_ref()) {
            put("street", line);
        }
        for (fhir, column) in [("city", "city"), ("state", "state"), ("postalCode", "zip")] {
            if let Some(value) = text_of(member(Some(address), fhir)) {
                put(column, value);
            }
        }
    }
    for telecom in items(at("telecom")).into_iter().filter(|t| is_array(t)) {
        let Some(value) = text_of(member(Some(telecom), "value")) else {
            continue;
        };
        match member(Some(telecom), "system").and_then(Value::as_str) {
            Some("phone") => {
                let column = match member(Some(telecom), "use").and_then(Value::as_str) {
                    Some("mobile") => "phonecell",
                    Some("work") => "phonew1",
                    _ => "phone",
                };
                put(column, value);
            }
            Some("email") => put("email", value),
            _ => {}
        }
    }
    data
}

/// The body checked and read.
fn read(body: &Map<String, Value>) -> Result<Map<String, Value>, Response> {
    checked(body, ("Person", &MEMBERS, &LISTS))?;
    Ok(fields(&Value::Object(body.clone())))
}

/// `POST /fhir/Person` (`FH7.256`): a practitioner, who must have an NPI.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let data = match read(body) {
        Ok(data) => data,
        Err(refused) => return Ok(refused),
    };
    if !data.contains_key("npi") {
        let text = format!("FHIR Person writes require an identifier with system {NPI}");
        return Ok(invalid(&json!({ "identifier": text })));
    }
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

/// `PUT /fhir/Person/:uuid` (`FH7.257`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn update(
    conn: &mut PgConnection,
    user: &str,
    id: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    match body.get("id") {
        None | Some(Value::Null) => {}
        Some(Value::String(same)) if same == id => {}
        Some(_) => {
            let text = "id in URL must match id in resource body";
            return Ok(outcome(StatusCode::BAD_REQUEST, "error", "invalid", text));
        }
    }
    let data = match read(body) {
        Ok(data) => data,
        Err(refused) => return Ok(refused),
    };
    match change_practitioner(conn, id, &data).await? {
        Recorded::Updated => fhir_person::one(conn, id, Asking::Staff(user)).await,
        Recorded::Refused(messages) => Ok(invalid(&messages)),
        Recorded::Broken | Recorded::Created(..) => Ok(server_error()),
    }
}

#[cfg(test)]
mod tests {
    use super::fields;
    use serde_json::{Value, json};

    #[test]
    fn the_fields_are_those_openemr_reads() {
        let body = json!({
            "identifier": [{ "system": "x", "value": "1" }, { "system": "http://hl7.org/fhir/sid/us-npi", "value": "1234567893" }],
            "name": [{ "family": "First" }, { "use": "official", "family": "Doc", "given": ["Ann", "B"], "prefix": "Dr" }],
            "address": [{ "line": ["1 Main", "Apt 2"], "city": "C", "postalCode": "90210" }, { "city": "D" }],
            "telecom": [
                { "system": "phone", "value": "555", "use": "work" },
                { "system": "phone", "value": "556" },
                { "system": "email", "value": "a@example.org" },
            ],
        });
        assert_eq!(
            Value::Object(fields(&body)),
            json!({
                "npi": "1234567893",
                "lname": "Doc",
                "fname": "Ann",
                "mname": "B",
                "title": "D",
                "street": "1 Main",
                "city": "C",
                "zip": "90210",
                "phonew1": "555",
                "phone": "556",
                "email": "a@example.org",
            })
        );
    }
}
