//! `POST /fhir/Appointment` (`spec/fhir` `FH7.271`–`FH7.274`):
//! `FhirGenericRestController` (8.6.0), then `FhirAppointmentService`
//! (`src/Services/FHIR/FhirAppointmentService.php`) and
//! `AppointmentService` (`src/Services/AppointmentService.php`), an
//! `openemr_postcalendar_events` row.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::appointments;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::api::server_error;
use crate::api_appointments::{chains, new_appointment, prepare};
use crate::api_validate::validate;
use crate::fhir_allergy_write::strip_tags;
use crate::fhir_generic_write::{
    Day, attributed, checked, codings, db_date, fhir_address, member, reference_uuid, safe_error,
    string, uuid_text,
};
use crate::fhir_patient_write::{invalid, items};

/// The members `FHIRAppointment` has, with those of `FHIRDomainResource`
/// and `FHIRResource` (`FH7.271`).
const MEMBERS: [&str; 30] = [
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
    "cancelationReason",
    "serviceCategory",
    "serviceType",
    "specialty",
    "appointmentType",
    "reasonCode",
    "reasonReference",
    "priority",
    "description",
    "supportingInformation",
    "start",
    "end",
    "minutesDuration",
    "slot",
    "created",
    "comment",
    "patientInstruction",
    "basedOn",
    "participant",
    "requestedPeriod",
];

/// The members whose constructor takes only a list (`FH7.271`).
const LISTS: [&str; 14] = [
    "identifier",
    "serviceCategory",
    "serviceType",
    "specialty",
    "reasonCode",
    "reasonReference",
    "supportingInformation",
    "slot",
    "basedOn",
    "participant",
    "requestedPeriod",
    "contained",
    "extension",
    "modifierExtension",
];

/// `DEFAULT_CATEGORY_TITLE`, which `xl_appt_category` leaves as it is in
/// English.
const DEFAULT_TITLE: &str = "Office Visit";

/// `DEFAULT_CATEGORY_CONSTANT`.
const DEFAULT_CONSTANT: &str = "office_visit";

/// `DEFAULT_CATEGORY_ID`.
const DEFAULT_CATEGORY: i64 = 5;

/// `DEFAULT_DURATION_SECONDS`.
const DEFAULT_DURATION: i64 = 900;

/// `mapFhirStatusToOpenEmr` (`FH7.272`).
fn status(fhir: &str) -> &'static str {
    match fhir {
        "pending" => "^",
        "booked" => "*",
        "arrived" => "@",
        "fulfilled" => ">",
        "cancelled" => "x",
        "noshow" => "?",
        "checked-in" => "<",
        "waitlist" => "CALL",
        _ => "-",
    }
}

/// A participant's actor, as `UtilsService::parseReferenceString` reads
/// it: the kinds the service uses, with a uuid `isValidStringUUID` takes.
enum Actor {
    Patient(String),
    Provider(String),
    Location(String),
}

/// The actor a participant names, if it is one the service uses.
fn actor(participant: &Value, fhir: &str) -> Option<Actor> {
    let reference = string(member(Some(participant), "actor"), "reference")?;
    let found = |kind: &str| reference_uuid(reference, kind, fhir).filter(|u| uuid_text(u));
    if let Some(uuid) = found("Patient") {
        Some(Actor::Patient(uuid))
    } else if let Some(uuid) = found("Practitioner").or_else(|| found("Person")) {
        Some(Actor::Provider(uuid))
    } else {
        found("Location").map(Actor::Location)
    }
}

/// What `parseFhirResource` reads of the body before the database
/// (`FH7.272`): the status, the type's code and display, the actors, the
/// start and end, and the comment.
struct Read {
    status: &'static str,
    constant: Option<String>,
    display: Option<String>,
    actors: Vec<Actor>,
    start: Option<Day>,
    end: Option<Day>,
    comment: String,
}

/// The body read; what `parseFhirResource` throws.
fn read(body: &Value, fhir: &str) -> Result<Read, String> {
    let at = |key: &str| member(Some(body), key);
    let kind = codings(at("appointmentType")).first().copied();
    let mut actors = Vec::new();
    let mut patient: Option<String> = None;
    for participant in items(at("participant")) {
        let Some(found) = actor(participant, fhir) else {
            continue;
        };
        if let Actor::Patient(uuid) = &found {
            if patient
                .as_ref()
                .is_some_and(|seen| !seen.eq_ignore_ascii_case(uuid))
            {
                return Err(
                    "Appointment.participant carries more than one distinct Patient reference"
                        .to_owned(),
                );
            }
            patient = Some(uuid.clone());
        }
        actors.push(found);
    }
    let start = db_date(at("start"), "Appointment.start")?;
    let end = db_date(at("end"), "Appointment.end")?;
    Ok(Read {
        status: string(Some(body), "status").map_or("-", status),
        constant: string(kind, "code").map(str::to_owned),
        display: string(kind, "display").map(str::to_owned),
        actors,
        start,
        end,
        comment: match at("comment") {
            Some(Value::String(text)) if !text.is_empty() => strip_tags(text),
            _ => String::new(),
        },
    })
}

/// A date or a zoned time as text `DateTimeImmutable` reads, local where
/// the server is.
fn instant(day: &Day) -> &str {
    match day {
        Day::Date(text) | Day::Zoned(text) | Day::Local(text) => text,
    }
}

/// `lookupCategoryByConstantId`.
async fn category(
    conn: &mut PgConnection,
    constant: &str,
) -> Result<Option<i64>, openemr_db::Error> {
    Ok(sqlx::query_scalar(
        "SELECT pc_catid::bigint FROM openemr_postcalendar_categories \
         WHERE pc_constant_id COLLATE openemr_ci = $1 AND pc_active = 1 AND pc_catid > 0 ORDER BY pc_catid LIMIT 1",
    )
    .bind(constant)
    .fetch_optional(&mut *conn)
    .await?)
}

/// The record `parseFhirResource` makes once the database is asked
/// (`FH7.272`): its values as PHP holds them, and the patient's pid.
async fn record(
    conn: &mut PgConnection,
    user: &str,
    read: Read,
) -> Result<(Map<String, Value>, Option<i64>), openemr_db::Error> {
    let mut data = Map::new();
    data.insert("pc_apptstatus".into(), json!(read.status));
    if let Some(constant) = &read.constant
        && let Some(catid) = category(conn, constant).await?
    {
        data.insert("pc_catid".into(), json!(catid));
    }
    data.insert(
        "pc_title".into(),
        json!(read.display.as_deref().unwrap_or(DEFAULT_TITLE)),
    );
    let mut pid = None;
    for found in &read.actors {
        match found {
            Actor::Patient(uuid) => {
                pid = sqlx::query_scalar(
                    "SELECT pid::bigint FROM patient_data WHERE uuid = $1::uuid",
                )
                .bind(uuid)
                .fetch_optional(&mut *conn)
                .await?;
            }
            Actor::Provider(uuid) => {
                if let Some(id) = attributed(conn, user, uuid).await? {
                    data.insert("pc_aid".into(), json!(id));
                }
            }
            Actor::Location(uuid) => {
                let id: Option<i64> =
                    sqlx::query_scalar("SELECT id::bigint FROM facility WHERE uuid = $1::uuid")
                        .bind(uuid)
                        .fetch_optional(&mut *conn)
                        .await?;
                if let Some(id) = id {
                    data.insert("pc_facility".into(), json!(id));
                }
            }
        }
    }
    if let Some(start) = &read.start {
        let (on, clock, length): (String, String, Option<i64>) = sqlx::query_as(
            "SELECT to_char($1::timestamptz, 'YYYY-MM-DD'), to_char($1::timestamptz, 'HH24:MI'), \
               (floor(extract(epoch FROM $2::timestamptz)) \
                 - floor(extract(epoch FROM $1::timestamptz)))::bigint",
        )
        .bind(instant(start))
        .bind(read.end.as_ref().map(instant))
        .fetch_one(&mut *conn)
        .await?;
        data.insert("pc_eventDate".into(), json!(on));
        data.insert("pc_startTime".into(), json!(clock));
        if let Some(length) = length {
            data.insert("pc_duration".into(), json!(length));
        }
    }
    data.insert("pc_hometext".into(), json!(read.comment));
    if let Some(facility) = data.get("pc_facility").cloned() {
        data.insert("pc_billing_location".into(), facility);
    }
    Ok((data, pid))
}

/// A positive whole number, as `is_numeric` and `(int)` take it here.
fn positive(value: Option<&Value>) -> bool {
    value.and_then(Value::as_i64).is_some_and(|n| n > 0)
}

/// An id as the float the queries compare.
#[allow(clippy::cast_precision_loss, reason = "a row id is far below 2^53")]
fn float(id: i64) -> f64 {
    id as f64
}

/// `POST /fhir/Appointment` (`FH7.273`, `FH7.274`), by the user `user`:
/// the appointment as `AppointmentService::getAppointment` reads it.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    user: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    if let Err(refused) = checked(body, ("Appointment", &MEMBERS, &LISTS)) {
        return Ok(refused);
    }
    let fhir = fhir_address(conn).await?;
    let Ok(read) = read(&Value::Object(body.clone()), &fhir) else {
        return Ok(safe_error(
            StatusCode::BAD_REQUEST,
            "invalid",
            "Invalid FHIR resource",
        ));
    };
    prepare(conn).await?;
    let (mut data, pid) = record(conn, user, read).await?;
    let Some(pid) = pid.filter(|pid| *pid > 0) else {
        let text = "Appointment requires a resolvable Patient participant reference";
        return Ok(invalid(&json!({ "participant": text })));
    };
    if !positive(data.get("pc_facility")) {
        let text = "Appointment requires a participant whose actor is a Location reference";
        return Ok(invalid(&json!({ "participant": text })));
    }
    if !positive(data.get("pc_catid")) {
        let catid = category(conn, DEFAULT_CONSTANT)
            .await?
            .unwrap_or(DEFAULT_CATEGORY);
        data.insert("pc_catid".into(), json!(catid));
    }
    if !positive(data.get("pc_duration")) {
        data.insert("pc_duration".into(), json!(DEFAULT_DURATION));
    }
    let aid_is_user = match data.get("pc_aid").and_then(Value::as_i64) {
        Some(id) => appointments::user_exists(conn, float(id)).await?,
        None => true,
    };
    let Ok(messages) = validate(&chains(aid_is_user, true), &data) else {
        return Ok(server_error());
    };
    if !messages.is_empty() {
        return Ok(invalid(&Value::Object(messages)));
    }
    data.insert("pid".into(), json!(pid.to_string()));
    let eid = appointments::insert(conn, user, &new_appointment(&data)).await?;
    let found = appointments::one(conn, float(eid)).await?;
    let made = found.map_or_else(|| json!({ "pc_eid": eid }), Value::Object);
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

#[cfg(test)]
mod tests {
    use super::{Actor, read, status};
    use serde_json::json;

    const FHIR: &str = "https://emr.example/apis/default/fhir";
    const PATIENT: &str = "00000000-0000-4000-8000-000000009805";

    #[test]
    fn statuses_take_openemrs_marks() {
        assert_eq!(status("booked"), "*");
        assert_eq!(status("waitlist"), "CALL");
        assert_eq!(status("checked-in"), "<");
        assert_eq!(status("entered-in-error"), "-");
    }

    #[test]
    fn participants_name_one_patient() {
        let body = |others: &str| {
            json!({
                "participant": [
                    { "actor": { "reference": format!("Patient/{PATIENT}") } },
                    { "actor": { "reference": format!("Patient/{others}") } },
                    { "actor": { "reference": "Location/not-a-uuid" } },
                    { "actor": {} },
                ],
                "comment": "<b>Bring</b> it",
            })
        };
        let same = read(&body(&PATIENT.to_uppercase()), FHIR).expect("one patient");
        assert_eq!(same.actors.len(), 2);
        assert!(matches!(&same.actors[0], Actor::Patient(uuid) if uuid == PATIENT));
        assert_eq!(same.comment, "Bring it");
        assert_eq!(same.status, "-");
        let other = read(&body("00000000-0000-4000-8000-000000009801"), FHIR);
        assert_eq!(
            other.err().as_deref(),
            Some("Appointment.participant carries more than one distinct Patient reference")
        );
    }

    #[test]
    fn times_need_an_offset() {
        let body = json!({ "start": "2027-03-04T09:30:00" });
        assert!(read(&body, FHIR).is_err());
        let body = json!({ "start": "2027-03-04", "end": "2027-03-04T09:30:00Z" });
        assert!(read(&body, FHIR).is_ok());
    }
}
