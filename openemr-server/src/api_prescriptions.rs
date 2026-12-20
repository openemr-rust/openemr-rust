//! The standard API's prescription routes (`AP6.81`–`AP6.84`), as
//! OpenEMR's `PrescriptionRestController` and `PrescriptionService` answer
//! them.

use axum::http::StatusCode;
use axum::response::Response;
use openemr_core::access::Wanted;
use openemr_db::access;
use openemr_db::records::{self, Table};
use openemr_db::{patients, prescriptions};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::failure;
use crate::api_conditions::coding;
use crate::api_patients::paged_links;
use crate::api_records::{processing, query_parameters};
use crate::api_validate::{body_fields, is_numeric, mysql_number, php_string};

/// The body fields stored (`INSERTABLE_FIELDS`), by column.
const INSERTABLE: [(&str, &str); 29] = [
    ("patient_id", "patient_id"),
    ("provider_id", "provider_id"),
    ("encounter", "encounter"),
    ("drug", "drug"),
    ("drug_id", "drug_id"),
    ("rxnorm_drugcode", "rxnorm_drugcode"),
    ("dosage", "dosage"),
    ("quantity", "quantity"),
    ("size", "size"),
    ("unit", "unit"),
    ("route", "route"),
    ("interval", "interval"),
    ("refills", "refills"),
    ("per_refill", "per_refill"),
    ("form", "form"),
    ("note", "note"),
    ("medication", "medication"),
    ("substitute", "substitute"),
    ("start_date", "start_date"),
    ("end_date", "end_date"),
    ("diagnosis", "diagnosis"),
    ("drug_info_erx", "drug_info_erx"),
    ("ntx", "ntx"),
    ("txDate", "txdate"),
    ("usage_category", "usage_category"),
    ("usage_category_title", "usage_category_title"),
    ("request_intent", "request_intent"),
    ("request_intent_title", "request_intent_title"),
    ("drug_dosage_instructions", "drug_dosage_instructions"),
];

/// The columns of [`INSERTABLE`] that hold whole numbers.
const NUMBERS: [&str; 11] = [
    "provider_id",
    "encounter",
    "drug_id",
    "unit",
    "interval",
    "refills",
    "per_refill",
    "form",
    "medication",
    "substitute",
    "ntx",
];

/// A `400` with one field's message.
fn refused(field: &str, message: Value) -> Response {
    let mut errors = Map::new();
    errors.insert(field.to_owned(), message);
    processing(
        StatusCode::BAD_REQUEST,
        Value::Object(errors),
        json!([]),
        json!([]),
    )
}

/// The answer for a uuid that names no prescription.
fn unknown(uuid: &str) -> Response {
    refused(
        "uuid",
        json!({ "invalid or nonexisting value": format!("value {uuid}") }),
    )
}

/// Whether `username` may see patients' charts (`patients`/`demo`).
async fn may_see_charts(
    conn: &mut PgConnection,
    username: &str,
) -> Result<bool, openemr_db::Error> {
    access::check(conn, username, "patients", "demo", Wanted::Any).await
}

/// The message for a user who may not.
fn no_access(field: &str) -> Response {
    refused(field, json!("User does not have access to this patient."))
}

async fn fill_uuids(conn: &mut PgConnection) -> Result<(), openemr_db::Error> {
    for table in [
        Table::Prescriptions,
        Table::PatientData,
        Table::FormEncounter,
        Table::Users,
        Table::Drugs,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    Ok(())
}

/// `createResultRecordFromDatabaseResult`: a non-empty `rxnorm_drugcode`
/// adds `drugcode`, and a prescription's row gains its default titles.
async fn finished(
    conn: &mut PgConnection,
    mut row: Map<String, Value>,
) -> Result<Value, openemr_db::Error> {
    let rxnorm = row.get("rxnorm_drugcode").and_then(Value::as_str);
    if let Some(rxnorm) = rxnorm.filter(|code| !code.is_empty()).map(str::to_owned) {
        let drug = row.get("drug").cloned().unwrap_or(Value::Null);
        let mut codes = coding(conn, &rxnorm).await?;
        let entries: Box<dyn Iterator<Item = &mut Value> + Send> = match &mut codes {
            Value::Object(map) => Box::new(map.values_mut()),
            Value::Array(list) => Box::new(list.iter_mut()),
            _ => Box::new(std::iter::empty()),
        };
        for entry in entries {
            if entry["description"].as_str().is_none_or(str::is_empty) {
                entry["description"] = drug.clone();
            }
        }
        row.insert("drugcode".to_owned(), codes);
    }
    if row.get("source_table") == Some(&json!("prescriptions")) {
        row.insert("request_intent_title".to_owned(), json!("Order"));
        let title = row.get("category_title").and_then(Value::as_str);
        if title.is_none_or(|t| t.is_empty() || t == "0") {
            row.insert("category_title".to_owned(), json!("Home/Community"));
        }
    }
    Ok(Value::Object(row))
}

/// The columns a list's other parameters search, or `None` when one names
/// no column that can be searched.
fn searched(parameters: &[(String, String)]) -> Option<Vec<(&'static str, String)>> {
    parameters
        .iter()
        .filter(|(name, _)| name != "patient_uuid")
        .map(|(name, value)| {
            let column = prescriptions::SEARCHABLE.iter().find(|c| **c == name)?;
            Some((*column, value.clone()))
        })
        .collect()
}

/// `GET /api/prescription` (`AP6.81`): `base` is the site address and the
/// request's path.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    username: &str,
    base: &str,
    raw_query: Option<&str>,
) -> Result<Response, openemr_db::Error> {
    fill_uuids(conn).await?;
    let parameters = query_parameters(raw_query);
    let patient = parameters
        .iter()
        .find(|(name, value)| name == "patient_uuid" && !value.is_empty());
    let Some((_, patient)) = patient else {
        return Ok(refused(
            "patient.uuid",
            json!("A patient identifier is required to list prescriptions."),
        ));
    };
    let patient = match Uuid::parse_str(patient) {
        Ok(uuid) if records::uuid_exists(conn, Table::PatientData, uuid).await? => uuid,
        _ => return Ok(refused("patient.uuid", json!("Patient does not exist."))),
    };
    if !may_see_charts(conn, username).await? {
        return Ok(no_access("patient.uuid"));
    }
    let Some(equal) = searched(&parameters) else {
        return Ok(failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "invalid search field identifier",
            0,
        ));
    };
    let search = prescriptions::Search {
        patient: Some(patient),
        uuid: None,
        equal,
    };
    let mut data = Vec::new();
    for row in prescriptions::rows(conn, &search).await? {
        data.push(finished(conn, row).await?);
    }
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Array(data),
        paged_links(base, &parameters, (0, 0, false)),
    ))
}

/// The record `uuid` names and its owner, if the user may see it; else the
/// refusal.
async fn found(
    conn: &mut PgConnection,
    username: &str,
    uuid: &str,
) -> Result<Result<(Uuid, Uuid), Response>, openemr_db::Error> {
    fill_uuids(conn).await?;
    let Ok(id) = Uuid::parse_str(uuid) else {
        return Ok(Err(unknown(uuid)));
    };
    let Some(owner) = prescriptions::owner(conn, id).await? else {
        return Ok(Err(unknown(uuid)));
    };
    if !may_see_charts(conn, username).await? {
        return Ok(Err(no_access("patient.uuid")));
    }
    Ok(Ok((id, owner)))
}

/// `GET /api/prescription/:uuid` (`AP6.82`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(
    conn: &mut PgConnection,
    username: &str,
    uuid: &str,
) -> Result<Response, openemr_db::Error> {
    let id = match found(conn, username, uuid).await? {
        Ok((id, _)) => id,
        Err(refusal) => return Ok(refusal),
    };
    let search = prescriptions::Search {
        uuid: Some(id),
        ..Default::default()
    };
    Ok(
        match prescriptions::rows(conn, &search).await?.into_iter().next() {
            Some(row) => {
                let row = finished(conn, row).await?;
                processing(StatusCode::OK, json!([]), row, json!([]))
            }
            None => processing(StatusCode::NOT_FOUND, json!([]), json!([]), json!([])),
        },
    )
}

/// `DELETE /api/prescription/:uuid` (`AP6.84`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn delete(
    conn: &mut PgConnection,
    username: &str,
    uuid: &str,
    raw_query: Option<&str>,
) -> Result<Response, openemr_db::Error> {
    let (id, owner) = match found(conn, username, uuid).await? {
        Ok(found) => found,
        Err(refusal) => return Ok(refusal),
    };
    if !records::uuid_exists(conn, Table::Prescriptions, id).await? {
        return Ok(unknown(uuid));
    }
    let expected = query_parameters(raw_query)
        .into_iter()
        .find(|(name, _)| name == "patient_uuid")
        .map(|(_, value)| value)
        .filter(|value| !value.is_empty() && value != "0");
    if expected.is_some_and(|expected| expected != owner.to_string()) {
        return Ok(refused(
            "patient.uuid",
            json!("Prescription does not belong to the specified patient."),
        ));
    }
    prescriptions::deactivate(conn, id).await?;
    Ok(processing(
        StatusCode::OK,
        json!([]),
        json!({ "message": "record deleted" }),
        json!([]),
    ))
}

/// `drug` and `patient_id`, each absent, null, or empty (`AP6.83`).
fn missing(fields: &Map<String, Value>) -> Map<String, Value> {
    ["drug", "patient_id"]
        .into_iter()
        .filter(|name| matches!(fields.get(*name), None | Some(Value::Null)) || fields[*name] == "")
        .map(|name| (name.to_owned(), json!("This field is required")))
        .collect()
}

/// A positive whole number, as a JSON integer or its digits.
fn patient_number(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64().filter(|n| *n > 0),
        Value::String(s) if !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit()) => {
            Some(s.parse().unwrap_or(i64::MAX))
        }
        _ => None,
    }
}

/// `value` as `buildInsertColumns` binds it: null, false, true, and the
/// date placeholders are empty text.
fn bound(value: &Value) -> String {
    match value {
        Value::Bool(_) => String::new(),
        other => match php_string(other) {
            Some(text) if !["YYYY-MM-DD", "MM/DD/YYYY", "NULL"].contains(&text.as_str()) => text,
            _ => String::new(),
        },
    }
}

/// `text` as MySQL's non-strict mode stores it in an `int` column.
fn whole(text: &str) -> String {
    let number = mysql_number(text)
        .round()
        .clamp(f64::from(i32::MIN), f64::from(i32::MAX));
    format!("{number:.0}")
}

/// The columns to store for `fields` and patient `pid` (`AP6.83`).
async fn stored_values(
    conn: &mut PgConnection,
    fields: &Map<String, Value>,
    pid: i64,
) -> Result<Vec<(&'static str, Option<String>)>, openemr_db::Error> {
    let mut values = vec![("patient_id", Some(pid.to_string()))];
    for (field, column) in INSERTABLE.into_iter().skip(1) {
        let Some(value) = fields.get(field) else {
            continue;
        };
        let text = bound(value);
        let text = if column.ends_with("_date") {
            prescriptions::is_date(conn, &text).await?.then_some(text)
        } else if column == "txdate" {
            continue;
        } else if NUMBERS.contains(&column) {
            Some(whole(&text))
        } else {
            Some(text)
        };
        values.push((column, text));
    }
    // `txdate` cannot be null: today stands for no date or a bad one.
    let given = fields.get("txDate").map_or_default(bound);
    let dated = prescriptions::is_date(conn, &given).await?;
    values.push((
        "txdate",
        Some(if dated { given } else { "today".to_owned() }),
    ));
    for column in ["usage_category_title", "request_intent_title"] {
        if !values.iter().any(|(c, _)| *c == column) {
            values.push((column, Some(String::new())));
        }
    }
    Ok(values)
}

/// `POST /api/prescription` (`AP6.83`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn create(
    conn: &mut PgConnection,
    username: &str,
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    Ok(
        match stored_new(conn, username, &body_fields(body)).await? {
            Ok((id, uuid)) => processing(
                StatusCode::CREATED,
                json!([]),
                json!({ "id": id, "uuid": uuid.to_string() }),
                json!([]),
            ),
            Err(errors) => processing(
                StatusCode::BAD_REQUEST,
                Value::Object(errors),
                json!([]),
                json!([]),
            ),
        },
    )
}

/// `PrescriptionService::insert` of `fields` by the user `username`
/// (`AP6.83`): the prescription's id and uuid, or the messages refusing it.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn stored_new(
    conn: &mut PgConnection,
    username: &str,
    fields: &Map<String, Value>,
) -> Result<Result<(i64, uuid::Uuid), Map<String, Value>>, openemr_db::Error> {
    let one = |field: &str, message: &str| {
        let mut errors = Map::new();
        errors.insert(field.to_owned(), json!(message));
        Err(errors)
    };
    fill_uuids(conn).await?;
    let errors = missing(fields);
    if !errors.is_empty() {
        return Ok(Err(errors));
    }
    let Some(pid) = patient_number(&fields["patient_id"]) else {
        return Ok(one("patient_id", "Patient id must be a positive integer."));
    };
    if patients::row_by_pid(conn, pid).await?.is_none() {
        return Ok(one("patient_id", "Patient does not exist."));
    }
    if !may_see_charts(conn, username).await? {
        return Ok(one(
            "patient_id",
            "User does not have access to this patient.",
        ));
    }
    let encounter = fields.get("encounter").and_then(php_string);
    if let Some(encounter) = encounter.filter(|e| is_numeric(e) && mysql_number(e).trunc() != 0.0)
        && !prescriptions::encounter_is_of(conn, &whole_part(&encounter), pid).await?
    {
        return Ok(one(
            "encounter",
            "Encounter reference does not belong to this patient",
        ));
    }
    let values = stored_values(conn, fields, pid).await?;
    Ok(Ok(
        records::insert(conn, Table::Prescriptions, &values).await?
    ))
}

/// `PrescriptionService::update`'s checks after the uuid (`FH7.299`):
/// the patient the prescription `uuid` is of, when it is `pid`, the
/// caller may see charts, and `encounter` is none or the patient's; else
/// the messages refusing it, `None` when no prescription has the uuid.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn change_allowed(
    conn: &mut PgConnection,
    username: &str,
    (uuid, pid, encounter): (uuid::Uuid, i64, Option<i64>),
) -> Result<Option<Result<(), Map<String, Value>>>, openemr_db::Error> {
    let one = |field: &str, message: &str| {
        let mut errors = Map::new();
        errors.insert(field.to_owned(), json!(message));
        Err(errors)
    };
    fill_uuids(conn).await?;
    let owner: Option<Option<i64>> =
        sqlx::query_scalar("SELECT patient_id FROM prescriptions WHERE uuid = $1")
            .bind(uuid)
            .fetch_optional(&mut *conn)
            .await?;
    let Some(owner) = owner else {
        return Ok(None);
    };
    if owner != Some(pid) || patients::row_by_pid(conn, pid).await?.is_none() {
        return Ok(Some(one("uuid", "MedicationRequest not found")));
    }
    if !may_see_charts(conn, username).await? {
        return Ok(Some(one(
            "patient_id",
            "User does not have access to this patient.",
        )));
    }
    if let Some(encounter) = encounter.filter(|e| *e != 0)
        && !prescriptions::encounter_is_of(conn, &encounter.to_string(), pid).await?
    {
        return Ok(Some(one(
            "encounter",
            "Encounter reference does not belong to this patient",
        )));
    }
    Ok(Some(Ok(())))
}

/// PHP's `(int)` of a numeric string.
fn whole_part(text: &str) -> String {
    format!("{:.0}", mysql_number(text).trunc())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parameter_that_is_no_searchable_column_refuses_the_search() {
        let given = |name: &str| searched(&[(name.to_owned(), "1".to_owned())]);
        assert_eq!(given("status"), Some(vec![("status", "1".to_owned())]));
        assert_eq!(given("patient_uuid"), Some(Vec::new()));
        for name in ["_limit", "puuid", "uuid", "Status", "nonexistent"] {
            assert_eq!(given(name), None, "{name}");
        }
    }
}
