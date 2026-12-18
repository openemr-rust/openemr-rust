//! `POST /fhir/Organization` and `PUT /fhir/Organization/:uuid` (`spec/fhir`
//! `FH7.213`–`FH7.217`): `FhirOrganizationSerializer`, `FhirOrganizationService`
//! and its facility service, then the standard API's facility writes.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::api::{failure, server_error};
use crate::api_records::{Recorded, change_facility, insert_facility, is_facility};
use crate::fhir_organization;
use crate::fhir_patient_write::{
    construct, ends, invalid, is_array, items, period, set, text, thrown, validated, value_name,
};

/// The members `FHIROrganization` has, with those of `FHIRDomainResource`
/// and `FHIRResource` (`FH7.213`).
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
    "type",
    "name",
    "alias",
    "telecom",
    "address",
    "partOf",
    "contact",
    "endpoint",
];

/// The members whose constructor takes only a list (`FH7.213`).
const LISTS: [&str; 10] = [
    "identifier",
    "type",
    "alias",
    "telecom",
    "address",
    "contact",
    "endpoint",
    "contained",
    "extension",
    "modifierExtension",
];

const NPI: &str = "http://hl7.org/fhir/sid/us-npi";
const CLIA: &str = "urn:oid:2.16.840.1.113883.4.7";

/// `FhirOrganizationSerializer::deserialize`'s failures (`FH7.215`).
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
    Ok(())
}

/// Whether a `type` codes the organization an insurer (`isInsurerType`,
/// `Ins` in any case), or what PHP throws (`FH7.214`).
fn insurer(body: &Value) -> Result<bool, String> {
    for kind in items(set(Some(body), "type")) {
        if !is_array(kind) {
            return Err(format!(
                "Call to a member function getCoding() on {}",
                value_name(kind)
            ));
        }
        for coding in items(set(Some(kind), "coding")) {
            if let Some(Value::String(code)) = set(Some(coding), "code")
                && code.eq_ignore_ascii_case("ins")
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn end_of(address: &Value) -> Result<Option<i64>, String> {
    match set(Some(address), "period") {
        Some(period) => Ok(ends(period)?.0),
        None => Ok(None),
    }
}

/// `FhirOrganizationFacilityService::parseFhirResource` (`FH7.214`).
fn fields(body: &Value) -> Result<Map<String, Value>, String> {
    let mut data = Map::new();
    data.insert("name".to_owned(), json!(text(set(Some(body), "name"))));
    let addresses = items(set(Some(body), "address"));
    if let Some(&first) = addresses.first() {
        let mut active = first;
        let mut latest = end_of(first)?;
        for &address in &addresses {
            match (end_of(address)?, latest) {
                (None, _) => active = address,
                (Some(end), Some(most)) if end > most => {
                    latest = Some(end);
                    active = address;
                }
                _ => {}
            }
        }
        let lines: Vec<String> = items(set(Some(active), "line"))
            .into_iter()
            .map(|line| text(Some(line)))
            .collect();
        data.insert("street".to_owned(), json!(lines.join("\n")));
        for (member, column) in [
            ("postalCode", "postal_code"),
            ("city", "city"),
            ("state", "state"),
        ] {
            data.insert(column.to_owned(), json!(text(set(Some(active), member))));
        }
    }
    for point in items(set(Some(body), "telecom")) {
        let system = text(set(Some(point), "system"));
        if matches!(system.as_str(), "phone" | "email" | "fax") {
            data.insert(system, json!(text(set(Some(point), "value"))));
        }
    }
    for identifier in items(set(Some(body), "identifier")) {
        let value = json!(text(set(Some(identifier), "value")));
        match text(set(Some(identifier), "system")).as_str() {
            NPI => data.insert("facility_npi".to_owned(), value),
            CLIA => data.insert("domain_identifier".to_owned(), value),
            _ => None,
        };
    }
    Ok(data)
}

/// An insurer's write, not built here yet (`FH7.217`).
fn not_yet() -> Response {
    failure(StatusCode::NOT_IMPLEMENTED, "Not implemented", 0)
}

/// The facility's fields, `None` for an insurer, or the answer.
fn prepared(body: &Map<String, Value>) -> Result<Option<Map<String, Value>>, Response> {
    validated(body, ("Organization", &MEMBERS, &LISTS))?;
    let body = Value::Object(body.clone());
    deserialized(&body).map_err(|message| thrown(&message))?;
    if insurer(&body).map_err(|message| thrown(&message))? {
        return Ok(None);
    }
    fields(&body).map(Some).map_err(|message| thrown(&message))
}

/// `POST /fhir/Organization` (`FH7.216`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let data = match prepared(body) {
        Ok(Some(data)) => data,
        Ok(None) => return Ok(not_yet()),
        Err(answer) => return Ok(answer),
    };
    Ok(match insert_facility(conn, &data).await? {
        Recorded::Created(id, uuid) => (
            StatusCode::CREATED,
            Json(json!({ "id": id, "uuid": uuid.to_string() })),
        )
            .into_response(),
        Recorded::Refused(messages) => invalid(&messages),
        Recorded::Broken | Recorded::Updated => server_error(),
    })
}

/// `PUT /fhir/Organization/:uuid` (`FH7.216`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn update(
    conn: &mut PgConnection,
    id: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    if let Err(refused) = validated(body, ("Organization", &MEMBERS, &LISTS)) {
        return Ok(refused);
    }
    let body = Value::Object(body.clone());
    if let Err(message) = deserialized(&body) {
        return Ok(thrown(&message));
    }
    // The service is the one the id belongs to, whatever the body's type.
    let facility = match uuid::Uuid::parse_str(id) {
        Ok(uuid) if id.len() == 36 => is_facility(conn, uuid).await?,
        _ => false,
    };
    if !facility {
        let found = fhir_organization::one(conn, id).await?.status() == StatusCode::OK;
        if found {
            return Ok(not_yet());
        }
        return Ok(invalid(&json!({ "_id": "Invalid fhir resource id" })));
    }
    let data = match fields(&body) {
        Ok(data) => data,
        Err(message) => return Ok(thrown(&message)),
    };
    match change_facility(conn, id, &data).await? {
        Recorded::Updated => fhir_organization::one(conn, id).await,
        Recorded::Refused(messages) => Ok(invalid(&messages)),
        Recorded::Broken | Recorded::Created(..) => Ok(server_error()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{fields, insurer};

    #[test]
    fn the_fields_are_those_openemr_takes() {
        let data = fields(&json!({
            "name": "Clinic",
            "address": [{"line": ["1 A"], "city": "Cy"}],
            "telecom": [{"system": "fax", "value": "2"}, {"system": "sms", "value": "3"}],
            "identifier": [{"system": "http://hl7.org/fhir/sid/us-npi", "value": "1"}, {"system": "urn:oid:2.16.840.1.113883.4.7", "value": "9"}]
        }))
        .unwrap();
        assert_eq!(data["name"], "Clinic");
        assert_eq!(data["fax"], "2");
        assert!(data.get("sms").is_none());
        assert_eq!(data["facility_npi"], "1");
        assert_eq!(data["domain_identifier"], "9");
        assert_eq!(
            insurer(&json!({"type": [{"coding": [{"code": "INS"}]}]})),
            Ok(true)
        );
        assert_eq!(
            insurer(&json!({"type": [{"coding": [{"code": "prov"}]}]})),
            Ok(false)
        );
        assert!(insurer(&json!({"type": ["x"]})).is_err());
    }
}
