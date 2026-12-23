//! `POST /fhir/MedicationRequest` and `PUT /fhir/MedicationRequest/:uuid`
//! (`spec/fhir` `FH7.297`–`FH7.300`): `FhirGenericRestController`
//! (8.6.0), then `FhirMedicationRequestService`
//! (`src/Services/FHIR/FhirMedicationRequestService.php`) and
//! `PrescriptionService` (`src/Services/PrescriptionService.php`), a
//! `prescriptions` row.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api_prescriptions::{change_allowed, stored_new};
use crate::fhir_encounter::Asking;
use crate::fhir_generic_write::{
    attributed, checked, codings, db_date, fhir_address, member, reference_uuid, safe_error,
    stored, string, uuid_text,
};
use crate::fhir_medication_request;
use crate::fhir_patient_write::{invalid, items};
use crate::fhir_write::outcome;

/// The members `FHIRMedicationRequest` has, with those of
/// `FHIRDomainResource` and `FHIRResource` (`FH7.297`).
const MEMBERS: [&str; 42] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "status",
    "statusReason",
    "intent",
    "category",
    "priority",
    "doNotPerform",
    "reportedBoolean",
    "reportedReference",
    "medicationCodeableConcept",
    "medicationReference",
    "subject",
    "encounter",
    "supportingInformation",
    "authoredOn",
    "requester",
    "performer",
    "performerType",
    "recorder",
    "reasonCode",
    "reasonReference",
    "instantiatesCanonical",
    "instantiatesUri",
    "basedOn",
    "groupIdentifier",
    "courseOfTherapyType",
    "insurance",
    "note",
    "dosageInstruction",
    "dispenseRequest",
    "substitution",
    "priorPrescription",
    "detectedIssue",
    "eventHistory",
];

/// The members whose constructor takes only a list (`FH7.297`).
const LISTS: [&str; 16] = [
    "identifier",
    "category",
    "supportingInformation",
    "reasonCode",
    "reasonReference",
    "instantiatesCanonical",
    "instantiatesUri",
    "basedOn",
    "insurance",
    "note",
    "dosageInstruction",
    "detectedIssue",
    "eventHistory",
    "contained",
    "extension",
    "modifierExtension",
];

const RXNORM: &str = "http://www.nlm.nih.gov/research/umls/rxnorm";

/// What `status` does to the end date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// No status: as it is.
    Keep,
    /// `completed`: today.
    Today,
    /// Any other status: none.
    Clear,
}

/// What `parseFhirResource` reads (`FH7.298`).
#[derive(Debug)]
struct Parsed {
    active: Option<i64>,
    end: End,
    intent: String,
    category: (String, String),
    drug: Option<String>,
    rxnorm: Option<String>,
    puuid: Option<String>,
    euuid: Option<String>,
    pruuid: Option<String>,
    authored: Option<String>,
    directions: Option<String>,
    quantity: Option<String>,
    note: Option<String>,
    refused: Option<&'static str>,
}

/// PHP's `ucfirst`.
fn ucfirst(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}

/// `(string)` of a number PHP's `is_numeric` takes.
fn numeric_text(value: &Value) -> Option<String> {
    match value {
        Value::Number(n) => Some(match n.as_f64() {
            Some(f) if n.is_f64() && f.fract() == 0.0 => format!("{f:.0}"),
            _ => n.to_string(),
        }),
        Value::String(s) if s.trim().parse::<f64>().is_ok_and(f64::is_finite) => Some(s.clone()),
        _ => None,
    }
}

/// The text of the first item of a list member's `key`.
fn first_text(body: &Value, list: &str, key: &str) -> Option<String> {
    match member(items(member(Some(body), list)).first().copied(), key) {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

/// `parseFhirResource` (`FH7.298`), the dates read as `FH7.220` says;
/// what it throws.
async fn parsed(
    conn: &mut PgConnection,
    body: &Value,
    fhir: &str,
) -> Result<Result<Parsed, String>, openemr_db::Error> {
    let at = |key: &str| member(Some(body), key);
    let (active, end) = match string(Some(body), "status") {
        Some("completed") => (Some(1), End::Today),
        Some("stopped" | "cancelled") => (Some(0), End::Clear),
        Some(_) => (Some(1), End::Clear),
        None => (None, End::Keep),
    };
    let intent = match at("intent") {
        Some(Value::String(intent)) => intent.clone(),
        _ => "order".to_owned(),
    };
    let first_category = codings(items(at("category")).first().copied())
        .first()
        .copied();
    let category = match string(first_category, "code") {
        Some(code) => (
            code.to_owned(),
            string(first_category, "display").map_or_else(|| ucfirst(code), str::to_owned),
        ),
        None => ("community".to_owned(), "Home/Community".to_owned()),
    };
    let concept = at("medicationCodeableConcept").filter(|c| c.is_object());
    let coding = member(member(concept, "coding"), "0")
        .or_else(|| {
            member(concept, "coding")
                .and_then(|c| c.as_array())
                .and_then(|c| c.first())
        })
        .filter(|c| c.is_object());
    let mut drug = string(coding, "display").map(str::to_owned);
    let rxnorm = (member(coding, "system").and_then(Value::as_str) == Some(RXNORM))
        .then(|| string(coding, "code").map(str::to_owned))
        .flatten();
    if drug.is_none() {
        drug = string(concept, "text").map(str::to_owned);
    }
    let refused = (drug.is_none() && at("medicationReference").is_some_and(|r| !r.is_null()))
        .then_some("MedicationRequest.medicationReference is not supported; supply medicationCodeableConcept");
    let reference = |key: &str, kind: &str| {
        string(at(key), "reference")
            .and_then(|r| reference_uuid(r, kind, fhir))
            .filter(|u| uuid_text(u))
    };
    let authored = match db_date(at("authoredOn"), "MedicationRequest.authoredOn") {
        Ok(Some(day)) => Some(stored(conn, day, true).await?),
        Ok(None) => None,
        Err(why) => return Ok(Err(why)),
    };
    Ok(Ok(Parsed {
        active,
        end,
        intent,
        category,
        drug,
        rxnorm,
        puuid: reference("subject", "Patient"),
        euuid: reference("encounter", "Encounter"),
        pruuid: reference("requester", "Practitioner"),
        authored,
        directions: first_text(body, "dosageInstruction", "text"),
        quantity: member(member(at("dispenseRequest"), "quantity"), "value").and_then(numeric_text),
        note: first_text(body, "note", "text"),
        refused,
    }))
}

/// The references resolved (`FH7.299`): the patient, the encounter number
/// and the provider, or the refusal.
struct Resolved {
    pid: Option<i64>,
    encounter: Option<i64>,
    provider: Option<i64>,
}

async fn resolved(
    conn: &mut PgConnection,
    user: &str,
    parsed: &Parsed,
) -> Result<Result<Resolved, Response>, openemr_db::Error> {
    let mut out = Resolved {
        pid: None,
        encounter: None,
        provider: None,
    };
    if let Some(puuid) = &parsed.puuid {
        let pid: Option<i64> =
            sqlx::query_scalar("SELECT pid::bigint FROM patient_data WHERE uuid = $1::uuid")
                .bind(puuid)
                .fetch_optional(&mut *conn)
                .await?;
        let Some(pid) = pid else {
            let why = format!("Patient reference could not be resolved: {puuid}");
            return Ok(Err(invalid(&json!({ "subject": why }))));
        };
        out.pid = Some(pid);
    }
    if let Some(euuid) = &parsed.euuid {
        let found: Option<i64> = sqlx::query_scalar(
            "SELECT fe.encounter::bigint FROM form_encounter fe WHERE fe.uuid = $1::uuid \
               AND NOT EXISTS (SELECT 1 FROM forms f WHERE f.encounter = fe.encounter \
                 AND f.pid = fe.pid AND f.formdir = 'newpatient' AND f.deleted <> 0) LIMIT 1",
        )
        .bind(euuid)
        .fetch_optional(&mut *conn)
        .await?;
        let Some(encounter) = found else {
            let why = format!("Encounter reference could not be resolved: {euuid}");
            return Ok(Err(invalid(&json!({ "encounter": why }))));
        };
        out.encounter = Some(encounter);
    }
    if let Some(pruuid) = &parsed.pruuid {
        let Some(id) = attributed(conn, user, pruuid).await? else {
            return Ok(Err(safe_error(
                StatusCode::BAD_REQUEST,
                "invalid",
                "Invalid FHIR resource",
            )));
        };
        out.provider = Some(id);
    }
    Ok(Ok(out))
}

/// The body checked, parsed and its references resolved; the refusal.
async fn read(
    conn: &mut PgConnection,
    user: &str,
    body: &Map<String, Value>,
) -> Result<Result<(Parsed, Resolved), Response>, openemr_db::Error> {
    if let Err(refused) = checked(body, ("MedicationRequest", &MEMBERS, &LISTS)) {
        return Ok(Err(refused));
    }
    let fhir = fhir_address(conn).await?;
    let Ok(parsed) = parsed(conn, &Value::Object(body.clone()), &fhir).await? else {
        return Ok(Err(safe_error(
            StatusCode::BAD_REQUEST,
            "invalid",
            "Invalid FHIR resource",
        )));
    };
    if let Some(why) = parsed.refused {
        return Ok(Err(invalid(&json!({ "medication": why }))));
    }
    Ok(match resolved(conn, user, &parsed).await? {
        Ok(ids) => Ok((parsed, ids)),
        Err(refusal) => Err(refusal),
    })
}

/// `POST /fhir/MedicationRequest` (`FH7.299`), by the user `user`:
/// `201` `{"id": …, "uuid": …}`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    user: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let (parsed, ids) = match read(conn, user, body).await? {
        Ok(read) => read,
        Err(refusal) => return Ok(refusal),
    };
    let today: String = sqlx::query_scalar("SELECT to_char(CURRENT_DATE, 'YYYY-MM-DD')")
        .fetch_one(&mut *conn)
        .await?;
    let mut fields = Map::new();
    let mut put = |key: &str, value: Value| {
        fields.insert(key.to_owned(), value);
    };
    if let Some(pid) = ids.pid {
        put("patient_id", json!(pid));
    }
    if let Some(encounter) = ids.encounter {
        put("encounter", json!(encounter));
    }
    if let Some(provider) = ids.provider {
        put("provider_id", json!(provider));
    }
    match parsed.end {
        End::Today => put("end_date", json!(today)),
        End::Clear => put("end_date", Value::Null),
        End::Keep => {}
    }
    put("request_intent", json!(parsed.intent));
    put("request_intent_title", json!(ucfirst(&parsed.intent)));
    put("usage_category", json!(parsed.category.0));
    put("usage_category_title", json!(parsed.category.1));
    for (key, value) in [
        ("drug", &parsed.drug),
        ("rxnorm_drugcode", &parsed.rxnorm),
        ("drug_dosage_instructions", &parsed.directions),
        ("quantity", &parsed.quantity),
        ("note", &parsed.note),
    ] {
        if let Some(value) = value {
            put(key, json!(value));
        }
    }
    let dated = parsed
        .authored
        .as_deref()
        .and_then(|a| a.get(..10))
        .map_or(today, str::to_owned);
    put("txDate", json!(dated));
    Ok(match stored_new(conn, user, &fields).await? {
        Ok((id, uuid)) => (
            StatusCode::CREATED,
            Json(json!({ "id": id, "uuid": uuid.to_string() })),
        )
            .into_response(),
        Err(errors) => invalid(&Value::Object(errors)),
    })
}

/// `PUT /fhir/MedicationRequest/:uuid` (`FH7.300`), by the user `user`:
/// the prescription changed, answered as `GET` reads it.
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
    let (parsed, ids) = match read(conn, user, body).await? {
        Ok(read) => read,
        Err(refusal) => return Ok(refusal),
    };
    let Some(pid) = ids.pid else {
        let why = "MedicationRequest.subject is required and must reference a known patient";
        return Ok(invalid(&json!({ "subject": why })));
    };
    let unknown =
        || invalid(&json!({ "uuid": { "invalid or nonexisting value": format!("value {id}") } }));
    let Some(uuid) = Uuid::try_parse(id).ok().filter(|_| uuid_text(id)) else {
        return Ok(unknown());
    };
    match change_allowed(conn, user, (uuid, pid, ids.encounter)).await? {
        None => return Ok(unknown()),
        Some(Err(errors)) => return Ok(invalid(&Value::Object(errors))),
        Some(Ok(())) => {}
    }
    let end = match parsed.end {
        End::Keep => "keep",
        End::Today => "today",
        End::Clear => "clear",
    };
    sqlx::query(
        "UPDATE prescriptions SET active = coalesce($3, active), \
           end_date = CASE $4 WHEN 'keep' THEN end_date WHEN 'today' THEN CURRENT_DATE ELSE NULL END, \
           request_intent = $5, request_intent_title = $6, usage_category = $7, \
           usage_category_title = $8, drug = coalesce($9, drug), \
           rxnorm_drugcode = coalesce($10, rxnorm_drugcode), \
           drug_dosage_instructions = coalesce($11, drug_dosage_instructions), \
           quantity = coalesce($12, quantity), note = coalesce($13, note), \
           encounter = coalesce($14, encounter), provider_id = coalesce($15, provider_id), \
           date_modified = LOCALTIMESTAMP(0) \
         WHERE uuid = $1 AND patient_id = $2",
    )
    .bind(uuid)
    .bind(pid)
    .bind(parsed.active.map(|a| i32::try_from(a).unwrap_or_default()))
    .bind(end)
    .bind(&parsed.intent)
    .bind(ucfirst(&parsed.intent))
    .bind(&parsed.category.0)
    .bind(&parsed.category.1)
    .bind(&parsed.drug)
    .bind(&parsed.rxnorm)
    .bind(&parsed.directions)
    .bind(&parsed.quantity)
    .bind(&parsed.note)
    .bind(ids.encounter.map(|e| i32::try_from(e).unwrap_or_default()))
    .bind(ids.provider.map(|p| i32::try_from(p).unwrap_or_default()))
    .execute(&mut *conn)
    .await?;
    fhir_medication_request::one(conn, id, Asking::Staff(user)).await
}

#[cfg(test)]
mod tests {
    use super::{numeric_text, ucfirst};
    use serde_json::json;

    #[test]
    fn titles_and_quantities_are_php_text() {
        assert_eq!(ucfirst("plan"), "Plan");
        assert_eq!(ucfirst(""), "");
        assert_eq!(numeric_text(&json!(60)).as_deref(), Some("60"));
        assert_eq!(numeric_text(&json!(2.5)).as_deref(), Some("2.5"));
        assert_eq!(numeric_text(&json!(30.0)).as_deref(), Some("30"));
        assert_eq!(numeric_text(&json!("x")), None);
    }
}
