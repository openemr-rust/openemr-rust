//! `POST /fhir/ServiceRequest` and `PUT /fhir/ServiceRequest/:uuid`
//! (`spec/fhir` `FH7.280`–`FH7.285`): `FhirGenericRestController`
//! (8.6.0), then `FhirServiceRequestProcedureOrderService`
//! (`src/Services/FHIR/ServiceRequest/FhirServiceRequestProcedureOrderService.php`)
//! and `ProcedureService` (`src/Services/ProcedureService.php`), a
//! `procedure_order` row and its codes.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};
use sqlx::{Connection as _, PgConnection};

use crate::fhir_encounter::Asking;
use crate::fhir_generic_write::{
    attributed, checked, codings, db_date, fhir_address, first_code, member, openemr_code,
    reference_uuid, safe_error, stored, string, uuid_text,
};
use crate::fhir_patient_write::{invalid, items};
use crate::fhir_service_request;
use crate::fhir_write::outcome;

/// The members `FHIRServiceRequest` has, with those of
/// `FHIRDomainResource` and `FHIRResource` (`FH7.280`).
const MEMBERS: [&str; 46] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "instantiatesCanonical",
    "instantiatesUri",
    "basedOn",
    "replaces",
    "requisition",
    "status",
    "intent",
    "category",
    "priority",
    "doNotPerform",
    "code",
    "orderDetail",
    "quantityQuantity",
    "quantityRatio",
    "quantityRange",
    "subject",
    "encounter",
    "occurrenceDateTime",
    "occurrencePeriod",
    "occurrenceTiming",
    "asNeededBoolean",
    "asNeededCodeableConcept",
    "authoredOn",
    "requester",
    "performerType",
    "performer",
    "locationCode",
    "locationReference",
    "reasonCode",
    "reasonReference",
    "insurance",
    "supportingInfo",
    "specimen",
    "bodySite",
    "note",
    "patientInstruction",
    "relevantHistory",
];

/// The members whose constructor takes only a list (`FH7.280`).
const LISTS: [&str; 21] = [
    "identifier",
    "instantiatesCanonical",
    "instantiatesUri",
    "basedOn",
    "replaces",
    "category",
    "orderDetail",
    "performer",
    "locationCode",
    "locationReference",
    "reasonCode",
    "reasonReference",
    "insurance",
    "supportingInfo",
    "specimen",
    "bodySite",
    "note",
    "relevantHistory",
    "contained",
    "extension",
    "modifierExtension",
];

/// The intents OpenEMR stores.
const INTENTS: [&str; 5] = ["order", "plan", "directive", "proposal", "option"];

/// One code of the order (`FH7.281`).
#[derive(Debug, Default, PartialEq)]
struct Code {
    procedure: String,
    name: String,
    title: String,
    diagnoses: String,
}

/// The order's fields `parseFhirResource` gives (`FH7.281`); `None`
/// for one not given.
#[derive(Debug, Default)]
struct Header {
    status: Option<&'static str>,
    inactive: bool,
    intent: Option<String>,
    priority: Option<String>,
    kind: Option<&'static str>,
    ordered: Option<String>,
    instructions: Option<String>,
    history: Option<String>,
}

/// What `parseFhirResource` reads (`FH7.281`).
#[derive(Debug, Default)]
struct Parsed {
    header: Header,
    codes: Vec<Code>,
    puuid: Option<String>,
    pruuid: Option<String>,
    euuid: Option<String>,
    /// The field and message of the first refusal it records.
    refused: Option<(&'static str, String)>,
}

/// The status OpenEMR stores for a FHIR one.
fn order_status(fhir: &str) -> &'static str {
    match fhir {
        "completed" => "complete",
        "revoked" => "canceled",
        _ => "pending",
    }
}

/// The order type of a category's SNOMED CT code.
fn order_type(code: &str) -> Option<&'static str> {
    Some(match code {
        "108252007" => "laboratory_test",
        "363679005" => "imaging",
        "103693007" => "clinical_test",
        "387713003" => "procedure",
        _ => return None,
    })
}

/// A text member, not empty.
fn text(body: &Value, key: &str) -> Option<String> {
    string(Some(body), key).map(str::to_owned)
}

/// The codes of `code`, with the diagnosis of the first reason on the
/// first; the refusal when none has a code.
fn order_codes(body: &Value) -> (Vec<Code>, Option<String>) {
    let concept = member(Some(body), "code");
    let label = string(concept, "text");
    let mut codes: Vec<Code> = codings(concept)
        .into_iter()
        .filter_map(|coding| {
            let code = string(Some(coding), "code")?;
            let display = match member(Some(coding), "display") {
                Some(Value::String(display)) => Some(display.as_str()),
                _ => None,
            };
            Some(Code {
                procedure: code.to_owned(),
                name: display.or(label).unwrap_or_default().to_owned(),
                title: display.unwrap_or_default().to_owned(),
                diagnoses: String::new(),
            })
        })
        .collect();
    if codes.is_empty() {
        let why = if label.is_some() {
            "ServiceRequest.code requires a coding with a code; code.text alone cannot be stored"
        } else {
            "ServiceRequest.code is required and must carry a coding with a code"
        };
        return (codes, Some(why.to_owned()));
    }
    let reason = codings(items(member(Some(body), "reasonCode")).first().copied())
        .first()
        .copied();
    if let (Some(code), Some(first)) = (string(reason, "code"), codes.first_mut()) {
        let system = string(reason, "system").unwrap_or_default();
        first.diagnoses = openemr_code(system, &json!(code));
    }
    (codes, None)
}

/// `parseFhirResource` (`FH7.281`); what it throws.
async fn parsed(
    conn: &mut PgConnection,
    body: &Value,
    fhir: &str,
) -> Result<Result<Parsed, String>, openemr_db::Error> {
    let reference = |key: &str, kind: &str| {
        string(member(Some(body), key), "reference")
            .and_then(|r| reference_uuid(r, kind, fhir))
            .filter(|u| uuid_text(u))
    };
    let mut out = Parsed {
        puuid: reference("subject", "Patient"),
        pruuid: reference("requester", "Practitioner"),
        euuid: reference("encounter", "Encounter"),
        ..Parsed::default()
    };
    let header = &mut out.header;
    if let Some(status) = string(Some(body), "status") {
        header.status = Some(order_status(status));
        header.inactive = status == "entered-in-error";
    }
    if let Some(intent) = string(Some(body), "intent") {
        if INTENTS.contains(&intent) {
            header.intent = Some(intent.to_owned());
        } else {
            let why = format!(
                "ServiceRequest.intent \"{intent}\" cannot be stored; OpenEMR supports {}",
                INTENTS.join(", ")
            );
            out.refused = Some(("intent", why));
        }
    }
    header.priority = text(body, "priority");
    header.kind =
        first_code(items(member(Some(body), "category")).first().copied()).and_then(order_type);
    match db_date(
        member(Some(body), "authoredOn"),
        "ServiceRequest.authoredOn",
    ) {
        Ok(Some(day)) => header.ordered = Some(stored(conn, day, true).await?),
        Ok(None) => {}
        Err(why) => return Ok(Err(why)),
    }
    header.instructions = text(body, "patientInstruction");
    header.history =
        string(items(member(Some(body), "note")).first().copied(), "text").map(str::to_owned);
    let (codes, why) = order_codes(body);
    out.codes = codes;
    if let Some(why) = why {
        out.refused = Some(("code", why));
    }
    Ok(Ok(out))
}

/// The body checked and parsed; the `400` for what fails.
async fn read(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Result<Parsed, Response>, openemr_db::Error> {
    if let Err(refused) = checked(body, ("ServiceRequest", &MEMBERS, &LISTS)) {
        return Ok(Err(refused));
    }
    let fhir = fhir_address(conn).await?;
    let parsed = parsed(conn, &Value::Object(body.clone()), &fhir)
        .await?
        .map_err(|_| safe_error(StatusCode::BAD_REQUEST, "invalid", "Invalid FHIR resource"));
    Ok(match parsed {
        Ok(Parsed {
            refused: Some((field, why)),
            ..
        }) => Err(invalid(&json!({ field: why }))),
        other => other,
    })
}

/// The patient the subject names, or the refusal (`FH7.282`).
async fn patient(
    conn: &mut PgConnection,
    puuid: Option<&str>,
) -> Result<Result<i64, Response>, openemr_db::Error> {
    let Some(puuid) = puuid else {
        let why = "FHIR ServiceRequest requires a Patient reference";
        return Ok(Err(invalid(&json!({ "subject": why }))));
    };
    let pid: Option<i64> =
        sqlx::query_scalar("SELECT pid::bigint FROM patient_data WHERE uuid = $1::uuid")
            .bind(puuid)
            .fetch_optional(&mut *conn)
            .await?;
    Ok(pid.ok_or_else(|| {
        let why = format!("Patient reference could not be resolved: {puuid}");
        invalid(&json!({ "subject": why }))
    }))
}

/// `EncounterService::getActiveEncounterByUuid`: the encounter and its
/// patient, unless its visit form is deleted.
async fn encounter(
    conn: &mut PgConnection,
    euuid: &str,
) -> Result<Option<(i64, i64)>, openemr_db::Error> {
    Ok(sqlx::query_as(
        "SELECT fe.encounter::bigint, fe.pid::bigint FROM form_encounter fe WHERE fe.uuid = $1::uuid \
           AND NOT EXISTS (SELECT 1 FROM forms f WHERE f.encounter = fe.encounter \
             AND f.pid = fe.pid AND f.formdir = 'newpatient' AND f.deleted <> 0) LIMIT 1",
    )
    .bind(euuid)
    .fetch_optional(&mut *conn)
    .await?)
}

/// Store the order's codes, numbered from one.
async fn store_codes(
    conn: &mut PgConnection,
    order: i64,
    codes: &[Code],
) -> Result<(), openemr_db::Error> {
    for (seq, code) in (1_i64..).zip(codes) {
        sqlx::query(
            "INSERT INTO procedure_order_code (procedure_order_id, procedure_order_seq, \
               procedure_code, procedure_name, procedure_source, diagnoses, procedure_order_title) \
             VALUES ($1, $2, $3, $4, '1', $5, $6)",
        )
        .bind(order)
        .bind(seq)
        .bind(&code.procedure)
        .bind(&code.name)
        .bind(&code.diagnoses)
        .bind(&code.title)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// `ProcedureService::createOrder` (`FH7.283`): the order's id and uuid.
async fn insert(
    conn: &mut PgConnection,
    header: &Header,
    (pid, encounter, provider): (i64, Option<i64>, Option<i64>),
    codes: &[Code],
) -> Result<Value, openemr_db::Error> {
    let uuid = openemr_db::password::comb_uuid();
    let mut tx = conn.begin().await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO procedure_order (uuid, patient_id, encounter_id, provider_id, date_ordered, \
           order_status, order_intent, order_priority, procedure_order_type, \
           patient_instructions, clinical_hx, activity) \
         VALUES ($1, $2, coalesce($3, 0), coalesce($4, 0), \
           coalesce($5::timestamp, LOCALTIMESTAMP(0)), coalesce($6, 'pending'), \
           coalesce($7, 'order'), coalesce($8, ''), coalesce($9, 'laboratory_test'), $10, \
           coalesce($11, ''), 1) \
         RETURNING procedure_order_id::bigint",
    )
    .bind(uuid)
    .bind(pid)
    .bind(encounter)
    .bind(provider)
    .bind(&header.ordered)
    .bind(header.status)
    .bind(&header.intent)
    .bind(&header.priority)
    .bind(header.kind)
    .bind(&header.instructions)
    .bind(&header.history)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, \
           document_drive, mapped, created) \
         VALUES ($1, 'procedure_order', 'procedure_order_id', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
    )
    .bind(uuid)
    .execute(&mut *tx)
    .await?;
    store_codes(&mut tx, id, codes).await?;
    tx.commit().await?;
    Ok(json!({ "procedure_order_id": id, "uuid": uuid.to_string() }))
}

/// `POST /fhir/ServiceRequest` (`FH7.282`, `FH7.283`), by the user
/// `user`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    user: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let parsed = match read(conn, body).await? {
        Ok(parsed) => parsed,
        Err(refused) => return Ok(refused),
    };
    let pid = match patient(conn, parsed.puuid.as_deref()).await? {
        Ok(pid) => pid,
        Err(refused) => return Ok(refused),
    };
    let mut visit = None;
    if let Some(euuid) = &parsed.euuid {
        let Some((number, owner)) = encounter(conn, euuid).await? else {
            let why = format!("Encounter reference could not be resolved: {euuid}");
            return Ok(invalid(&json!({ "encounter": why })));
        };
        visit = Some((number, owner));
    }
    let mut provider = None;
    if let Some(pruuid) = &parsed.pruuid {
        let Some(id) = attributed(conn, user, pruuid).await? else {
            return Ok(safe_error(
                StatusCode::BAD_REQUEST,
                "invalid",
                "Invalid FHIR resource",
            ));
        };
        provider = Some(id);
    }
    if let Some((number, owner)) = visit
        && number > 0
        && owner != pid
    {
        let why = "Encounter does not belong to the referenced patient";
        return Ok(invalid(&json!({ "encounter": why })));
    }
    let made = insert(
        conn,
        &parsed.header,
        (pid, visit.map(|(n, _)| n), provider),
        &parsed.codes,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

/// `ProcedureService::updateOrder`'s change (`FH7.284`): `false` when a
/// report holds the order's codes.
async fn change(
    conn: &mut PgConnection,
    order: i64,
    header: &Header,
    codes: &[Code],
) -> Result<bool, openemr_db::Error> {
    let mut tx = conn.begin().await?;
    let reports: i64 =
        sqlx::query_scalar("SELECT count(*) FROM procedure_report WHERE procedure_order_id = $1")
            .bind(order)
            .fetch_one(&mut *tx)
            .await?;
    if reports > 0 {
        return Ok(false);
    }
    sqlx::query(
        "UPDATE procedure_order SET order_status = coalesce($2, order_status), \
           activity = CASE WHEN $3 THEN 0 ELSE activity END, \
           order_intent = coalesce($4, order_intent), order_priority = coalesce($5, order_priority), \
           procedure_order_type = coalesce($6, procedure_order_type), \
           date_ordered = coalesce($7::timestamp, date_ordered), \
           patient_instructions = coalesce($8, patient_instructions), \
           clinical_hx = coalesce($9, clinical_hx) \
         WHERE procedure_order_id = $1",
    )
    .bind(order)
    .bind(header.status)
    .bind(header.inactive)
    .bind(&header.intent)
    .bind(&header.priority)
    .bind(header.kind)
    .bind(&header.ordered)
    .bind(&header.instructions)
    .bind(&header.history)
    .execute(&mut *tx)
    .await?;
    for table in [
        "procedure_answers",
        "procedure_specimen",
        "procedure_order_code",
    ] {
        // Safe: the table is a constant; the id is bound.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE procedure_order_id = $1"
        )))
        .bind(order)
        .execute(&mut *tx)
        .await?;
    }
    store_codes(&mut tx, order, codes).await?;
    tx.commit().await?;
    Ok(true)
}

/// `PUT /fhir/ServiceRequest/:uuid` (`FH7.284`, `FH7.285`), by the user
/// `user`: the order changed, answered as `GET` reads it.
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
    let parsed = match read(conn, body).await? {
        Ok(parsed) => parsed,
        Err(refused) => return Ok(refused),
    };
    let pid = match patient(conn, parsed.puuid.as_deref()).await? {
        Ok(pid) => pid,
        Err(refused) => return Ok(refused),
    };
    let row: Option<(i64, i64)> = if uuid_text(id) {
        sqlx::query_as(
            "SELECT procedure_order_id::bigint, coalesce(patient_id, 0)::bigint \
             FROM procedure_order WHERE uuid = $1::uuid",
        )
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
    } else {
        None
    };
    let Some((order, owner)) = row else {
        let messages = json!({ "uuid": { "invalid or nonexisting value": format!("value {id}") } });
        return Ok(invalid(&messages));
    };
    if owner != pid {
        return Ok(invalid(&json!({ "uuid": "ServiceRequest not found" })));
    }
    if !change(conn, order, &parsed.header, &parsed.codes).await? {
        let why =
            "ServiceRequest codes cannot be replaced once results have been reported for the order";
        return Ok(invalid(&json!({ "code": why })));
    }
    fhir_service_request::one(conn, id, Asking::Staff(user)).await
}

#[cfg(test)]
mod tests {
    use super::{Code, order_codes, order_status, order_type};
    use serde_json::json;

    #[test]
    fn statuses_and_categories_take_openemrs_values() {
        assert_eq!(order_status("completed"), "complete");
        assert_eq!(order_status("revoked"), "canceled");
        assert_eq!(order_status("entered-in-error"), "pending");
        assert_eq!(order_type("363679005"), Some("imaging"));
        assert_eq!(order_type("1"), None);
    }

    #[test]
    fn codes_take_their_display_or_the_text() {
        let body = json!({
            "code": { "text": "Panel", "coding": [
                { "code": "2345-7", "display": "Glucose" },
                { "code": "718-7" },
                { "display": "no code" },
            ] },
            "reasonCode": [{ "coding": [{ "system": "http://snomed.info/sct", "code": "44054006" }] }],
        });
        let (codes, refused) = order_codes(&body);
        assert_eq!(refused, None);
        assert_eq!(
            codes,
            vec![
                Code {
                    procedure: "2345-7".into(),
                    name: "Glucose".into(),
                    title: "Glucose".into(),
                    diagnoses: "SNOMED-CT:44054006".into(),
                },
                Code {
                    procedure: "718-7".into(),
                    name: "Panel".into(),
                    title: String::new(),
                    diagnoses: String::new(),
                },
            ]
        );
        let (_, refused) = order_codes(&json!({ "code": { "text": "Panel" } }));
        assert!(refused.is_some_and(|why| why.contains("code.text alone")));
    }
}
