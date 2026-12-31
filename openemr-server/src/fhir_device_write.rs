//! `POST /fhir/Device` and `PUT /fhir/Device/:uuid` (`spec/fhir`
//! `FH7.262`–`FH7.265`): `FhirGenericRestController` (8.6.0), then
//! `FhirDeviceService` and `DeviceService`, a `medical_device` row of
//! `lists`.

use std::fmt::Write as _;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_device;
use crate::fhir_encounter::Asking;
use crate::fhir_generic_write::{
    checked, codings, fhir_address, member, partial_date, patient_uuid, safe_error, string,
    uuid_text,
};
use crate::fhir_patient_write::{invalid, items, set};
use crate::fhir_write::outcome;

/// SNOMED CT's code system.
const SNOMED: &str = "http://snomed.info/sct";

/// The members `FHIRDevice` has, with those of `FHIRDomainResource` and
/// `FHIRResource` (`FH7.262`).
const MEMBERS: [&str; 34] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "definition",
    "udiCarrier",
    "status",
    "statusReason",
    "distinctIdentifier",
    "manufacturer",
    "manufactureDate",
    "expirationDate",
    "lotNumber",
    "serialNumber",
    "deviceName",
    "modelNumber",
    "partNumber",
    "type",
    "specialization",
    "version",
    "property",
    "patient",
    "owner",
    "contact",
    "location",
    "url",
    "note",
    "safety",
    "parent",
];

/// The members whose constructor takes only a list (`FH7.262`).
const LISTS: [&str; 13] = [
    "identifier",
    "udiCarrier",
    "statusReason",
    "deviceName",
    "specialization",
    "version",
    "property",
    "contact",
    "note",
    "safety",
    "contained",
    "extension",
    "modifierExtension",
];

/// What `parseFhirResource` makes of a device (`FH7.263`).
#[derive(Default)]
struct Parsed {
    puuid: Option<String>,
    diagnosis: Option<String>,
    title: Option<String>,
    udi: Option<String>,
    /// The UDI's parts, in the order OpenEMR adds them.
    elements: Vec<(&'static str, String)>,
}

/// A text member, not empty.
fn text_member(value: Option<&Value>, key: &str) -> Option<String> {
    match member(value, key) {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

/// `FhirDeviceService::parseFhirResource` (`FH7.263`); what it throws.
fn parsed(body: &Value, fhir: &str) -> Result<Parsed, String> {
    let at = |key: &str| set(Some(body), key);
    let mut out = Parsed {
        puuid: string(at("patient"), "reference").and_then(|r| patient_uuid(r, fhir)),
        ..Parsed::default()
    };
    let kind = at("type");
    let all = codings(kind);
    let snomed = all
        .iter()
        .find(|c| string(Some(c), "system") == Some(SNOMED))
        .copied();
    if let Some(code) = string(snomed, "code") {
        out.diagnosis = Some(format!("SNOMED-CT:{code}"));
    }
    out.title = string(snomed, "display")
        .or_else(|| string(all.first().copied(), "display"))
        .or_else(|| string(kind, "text"))
        .map(str::to_owned);
    let carrier = items(at("udiCarrier")).first().copied();
    if let Some(di) = text_member(carrier, "deviceIdentifier") {
        out.elements.push(("di", di));
    }
    out.udi = text_member(carrier, "carrierHRF");
    for (fhir_key, key, path) in [
        (
            "manufactureDate",
            "manufacturingDate",
            "Device.manufactureDate",
        ),
        ("expirationDate", "expirationDate", "Device.expirationDate"),
    ] {
        if let Some(Value::String(date)) = at(fhir_key)
            && !date.trim().is_empty()
        {
            partial_date(Some(&json!(date)), path)?;
            out.elements.push((key, date.trim().to_owned()));
        }
    }
    for (fhir_key, key) in [
        ("lotNumber", "lotNumber"),
        ("serialNumber", "serialNumber"),
        ("distinctIdentifier", "donationId"),
        ("manufacturer", "companyName"),
    ] {
        if let Some(Value::String(value)) = at(fhir_key)
            && !value.is_empty()
        {
            out.elements.push((key, value.clone()));
        }
    }
    Ok(out)
}

/// PHP's `json_encode` of text: `/` escaped, and every character outside
/// ASCII as UTF-16 escapes.
fn php_json_text(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            c => {
                let mut units = [0_u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
        }
    }
    out.push('"');
    out
}

/// `json_encode(['standard_elements' => …])`, as OpenEMR stores `udi_data`.
fn udi_data(elements: &[(&str, String)]) -> Option<String> {
    if elements.is_empty() {
        return None;
    }
    let inner: Vec<String> = elements
        .iter()
        .map(|(key, value)| format!("\"{key}\":{}", php_json_text(value)))
        .collect();
    Some(format!("{{\"standard_elements\":{{{}}}}}", inner.join(",")))
}

/// The body checked and parsed; the `400` for what fails.
async fn read(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Result<Parsed, Response>, openemr_db::Error> {
    if let Err(refused) = checked(body, ("Device", &MEMBERS, &LISTS)) {
        return Ok(Err(refused));
    }
    let fhir = fhir_address(conn).await?;
    Ok(parsed(&Value::Object(body.clone()), &fhir)
        .map_err(|_| safe_error(StatusCode::BAD_REQUEST, "invalid", "Invalid FHIR resource")))
}

/// `POST /fhir/Device` (`FH7.264`): the patient's device, answered with
/// its id and uuid.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let device = match read(conn, body).await? {
        Ok(device) => device,
        Err(refused) => return Ok(refused),
    };
    let Some(puuid) = device.puuid else {
        let text = "FHIR Device requires a resolvable Patient reference";
        return Ok(invalid(&json!({ "patient": text })));
    };
    let pid: Option<i64> =
        sqlx::query_scalar("SELECT pid::bigint FROM patient_data WHERE uuid = $1::uuid")
            .bind(&puuid)
            .fetch_optional(&mut *conn)
            .await?;
    let Some(pid) = pid else {
        let text = format!("Patient reference could not be resolved: {puuid}");
        return Ok(invalid(&json!({ "patient": text })));
    };
    let uuid = openemr_db::password::comb_uuid();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO lists (uuid, pid, type, activity, date, diagnosis, title, udi, udi_data) \
         VALUES ($1, $2, 'medical_device', 1, LOCALTIMESTAMP(0), coalesce($3, ''), $4, $5, $6) \
         RETURNING id::bigint",
    )
    .bind(uuid)
    .bind(pid)
    .bind(device.diagnosis)
    .bind(device.title)
    .bind(device.udi)
    .bind(udi_data(&device.elements))
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, \
           document_drive, mapped, created) \
         VALUES ($1, 'lists', 'id', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
    )
    .bind(uuid)
    .execute(&mut *conn)
    .await?;
    let made = json!({ "id": id, "uuid": uuid.to_string() });
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

/// `PUT /fhir/Device/:uuid` (`FH7.265`): the device changed, answered as
/// `GET` reads it; a uuid of another kind of row, or of a patient other than
/// the one the token is `bound` to, is `404` `[]`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn update(
    conn: &mut PgConnection,
    (user, bound): (&str, Option<Uuid>),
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
    let device = match read(conn, body).await? {
        Ok(device) => device,
        Err(refused) => return Ok(refused),
    };
    let known = uuid_text(id)
        && sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM lists WHERE uuid = $1::uuid)",
        )
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    if !known {
        let messages = json!({ "uuid": { "invalid or nonexisting value": format!("value {id}") } });
        return Ok(invalid(&messages));
    }
    let changed = sqlx::query(
        "UPDATE lists SET diagnosis = coalesce($1, diagnosis), title = coalesce($2, title), \
           udi = coalesce($3, udi), udi_data = coalesce($4, udi_data), \
           modifydate = LOCALTIMESTAMP(0) \
         WHERE uuid = $5::uuid AND type COLLATE openemr_ci = 'medical_device' \
           AND ($6::uuid IS NULL OR pid = (SELECT pid FROM patient_data WHERE uuid = $6))",
    )
    .bind(device.diagnosis)
    .bind(device.title)
    .bind(device.udi)
    .bind(udi_data(&device.elements))
    .bind(id)
    .bind(bound)
    .execute(&mut *conn)
    .await?;
    if changed.rows_affected() == 0 {
        return Ok((StatusCode::NOT_FOUND, Json(json!([]))).into_response());
    }
    fhir_device::one(conn, id, Asking::Staff(user)).await
}

#[cfg(test)]
mod tests {
    use super::{parsed, php_json_text, udi_data};
    use serde_json::json;

    const FHIR: &str = "https://emr.example/apis/default/fhir";

    #[test]
    fn udi_parts_are_stored_as_php_encodes_them() {
        let device = parsed(
            &json!({
                "type": { "coding": [{ "system": "http://snomed.info/sct", "code": "14106009", "display": "Pacemaker" }] },
                "udiCarrier": [{ "deviceIdentifier": "00643169007222", "carrierHRF": "(01)00643169007222" }],
                "manufactureDate": " 2020-01 ",
                "manufacturer": "Acme/Medical é",
            }),
            FHIR,
        )
        .expect("parsed");
        assert_eq!(device.diagnosis.as_deref(), Some("SNOMED-CT:14106009"));
        assert_eq!(device.title.as_deref(), Some("Pacemaker"));
        assert_eq!(device.udi.as_deref(), Some("(01)00643169007222"));
        assert_eq!(
            udi_data(&device.elements).as_deref(),
            Some(
                "{\"standard_elements\":{\"di\":\"00643169007222\",\"manufacturingDate\":\"2020-01\",\"companyName\":\"Acme\\/Medical \\u00e9\"}}"
            )
        );
        assert_eq!(php_json_text("😀"), "\"\\ud83d\\ude00\"");
        assert!(parsed(&json!({ "expirationDate": "x" }), FHIR).is_err());
    }
}
