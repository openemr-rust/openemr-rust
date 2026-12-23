//! `POST /fhir/CarePlan` and `PUT /fhir/CarePlan/:uuid` (`spec/fhir`
//! `FH7.240`–`FH7.244`): `FhirGenericRestController` (8.6.0), then
//! `FhirCarePlanService` and `CarePlanService` of type `plan_of_care`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::api_validate::{is_ymd, is_ymd_his};
use crate::care_plan_forms::{self as forms, Item, active_encounter, key_parts};
use crate::fhir_generic_write::{
    Day, checked, codings, fhir_address, member, openemr_code, partial_date, patient_uuid,
    reference_uuid, safe_error, string, uuid_text,
};
use crate::fhir_patient_write::{invalid, is_array, items, set};
use crate::fhir_write::outcome;

/// The care plans' `care_plan_type`.
const KIND: &str = "plan_of_care";

/// The members `FHIRCarePlan` has, with those of `FHIRDomainResource` and
/// `FHIRResource` (`FH7.240`).
const MEMBERS: [&str; 32] = [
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
    "partOf",
    "status",
    "intent",
    "category",
    "title",
    "description",
    "subject",
    "encounter",
    "period",
    "created",
    "author",
    "contributor",
    "careTeam",
    "addresses",
    "supportingInfo",
    "goal",
    "activity",
    "note",
    "reasonCode",
];

/// The members whose constructor takes only a list (`FH7.240`).
const LISTS: [&str; 18] = [
    "identifier",
    "instantiatesCanonical",
    "instantiatesUri",
    "basedOn",
    "replaces",
    "partOf",
    "category",
    "contributor",
    "careTeam",
    "addresses",
    "supportingInfo",
    "goal",
    "activity",
    "note",
    "reasonCode",
    "contained",
    "extension",
    "modifierExtension",
];

/// What `parseFhirResource` makes: the patient, the encounter, the rows,
/// and the last refusal it noted.
struct Parsed {
    puuid: Option<String>,
    euuid: Option<String>,
    items: Vec<Item>,
    refused: Option<(&'static str, String)>,
}

/// A copy of a stored date, which [`Day`] cannot be cloned for.
fn again(day: Option<&Day>) -> Option<Day> {
    day.map(|day| match day {
        Day::Date(d) => Day::Date(d.clone()),
        Day::Zoned(z) => Day::Zoned(z.clone()),
        Day::Local(l) => Day::Local(l.clone()),
    })
}

/// A period member as `toDbDate` reads it, partial dates allowed.
fn period_date(period: Option<&Value>, key: &str, path: &str) -> Result<Option<Day>, String> {
    let value = period
        .filter(|p| is_array(p))
        .and_then(|p| set(Some(p), key));
    partial_date(value, path)
}

/// One activity's row (`FH7.241`): `None` when it has no detail or its
/// code is refused, the refusal noted.
fn activity_row(
    activity: &Value,
    (status, start, end): (Option<&String>, Option<&Day>, Option<&Day>),
    refused: &mut Option<(&'static str, String)>,
) -> Result<Option<Item>, String> {
    let detail = member(Some(activity), "detail").filter(|d| is_array(d));
    let Some(detail) = detail else {
        if string(member(Some(activity), "reference"), "reference").is_some() {
            let text = "CarePlan.activity.reference is not supported; supply activity.detail";
            *refused = Some(("activity", text.to_owned()));
        }
        return Ok(None);
    };
    let mut item = Item {
        plan_status: status.cloned(),
        date: again(start),
        date_end: again(end),
        ..Item::default()
    };
    let concept = set(Some(detail), "code");
    let text = string(concept, "text");
    if let Some(coding) = codings(concept).first().copied().filter(|c| match c {
        Value::Object(m) => !m.is_empty(),
        Value::Array(l) => !l.is_empty(),
        _ => false,
    }) {
        if let Some(code) = string(Some(coding), "code") {
            let system = string(Some(coding), "system").unwrap_or_default();
            let stored = (!system.is_empty())
                .then(|| openemr_code(system, &Value::String(code.to_owned())))
                .filter(|stored| stored.contains(':'));
            let Some(stored) = stored else {
                let text = "CarePlan.activity.detail.code.coding carries no system OpenEMR recognises, so the code cannot be stored without misattributing it";
                *refused = Some(("activity", text.to_owned()));
                return Ok(None);
            };
            item.code = Some(stored);
        }
        match member(Some(coding), "display") {
            Some(Value::String(display)) => item.codetext = Some(display.clone()),
            Some(_) => {}
            None => item.codetext = text.map(str::to_owned),
        }
    } else if let Some(text) = text {
        item.codetext = Some(text.to_owned());
    }
    if let Some(Value::String(description)) = set(Some(detail), "description")
        && !description.is_empty()
    {
        item.description = Some(description.clone());
    }
    if let Some(Value::String(status)) = set(Some(detail), "status")
        && !status.is_empty()
    {
        item.plan_status = Some(status.clone());
    }
    let scheduled = set(Some(detail), "scheduledPeriod");
    let path = "CarePlan.activity.detail.scheduledPeriod";
    if let Some(start) = period_date(scheduled, "start", &format!("{path}.start"))? {
        item.date = Some(start);
    }
    if let Some(end) = period_date(scheduled, "end", &format!("{path}.end"))? {
        item.date_end = Some(end);
    }
    if let Some(Value::String(when)) = set(Some(detail), "scheduledString")
        && !when.is_empty()
    {
        // OpenEMR stores the text in a datetime column; here only a date or
        // a date and time is kept (`FH7.244`).
        item.proposed_date = if is_ymd_his(when) {
            Some(Day::Local(when.clone()))
        } else if is_ymd(when) {
            Some(Day::Date(when.clone()))
        } else {
            None
        };
    }
    Ok(Some(item))
}

/// `FhirCarePlanService::parseFhirResource` (`FH7.241`); what it throws.
fn parsed(body: &Value, fhir: &str) -> Result<Parsed, String> {
    let at = |key: &str| set(Some(body), key);
    let mut refused = None;
    if let Some(Value::String(intent)) = at("intent")
        && !intent.is_empty()
        && intent != "plan"
    {
        let text =
            format!("Only CarePlan.intent \"plan\" is supported; \"{intent}\" cannot be stored");
        refused = Some(("intent", text));
    }
    let puuid = string(at("subject"), "reference").and_then(|r| patient_uuid(r, fhir));
    let euuid = string(at("encounter"), "reference")
        .and_then(|r| reference_uuid(r, "Encounter", fhir))
        .filter(|uuid| uuid_text(uuid));
    let status = match at("status") {
        Some(Value::String(status)) if !status.is_empty() => Some(status.clone()),
        _ => None,
    };
    let start = period_date(at("period"), "start", "CarePlan.period.start")?;
    let end = period_date(at("period"), "end", "CarePlan.period.end")?;
    let mut rows = Vec::new();
    for activity in items(at("activity")) {
        if let Some(item) = activity_row(
            activity,
            (status.as_ref(), start.as_ref(), end.as_ref()),
            &mut refused,
        )? {
            rows.push(item);
        }
    }
    Ok(Parsed {
        puuid,
        euuid,
        items: rows,
        refused,
    })
}

/// `resolvePatientId` (`FH7.242`).
async fn patient_of(
    conn: &mut PgConnection,
    puuid: Option<&str>,
) -> Result<Result<i64, Response>, openemr_db::Error> {
    let Some(puuid) = puuid else {
        let text = "Patient reference is required for CarePlan";
        return Ok(Err(invalid(&json!({ "subject": text }))));
    };
    let pid: Option<i64> =
        sqlx::query_scalar("SELECT pid::bigint FROM patient_data WHERE uuid = $1::uuid")
            .bind(puuid)
            .fetch_optional(&mut *conn)
            .await?;
    Ok(pid.ok_or_else(|| {
        let text = format!("Patient reference could not be resolved: {puuid}");
        invalid(&json!({ "subject": text }))
    }))
}

/// The body read: its check, then its parse; the `400` for what fails.
async fn read(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Result<Parsed, Response>, openemr_db::Error> {
    if let Err(refused) = checked(body, ("CarePlan", &MEMBERS, &LISTS)) {
        return Ok(Err(refused));
    }
    let fhir = fhir_address(conn).await?;
    let Ok(parsed) = parsed(&Value::Object(body.clone()), &fhir) else {
        let text = "Invalid FHIR resource";
        return Ok(Err(safe_error(StatusCode::BAD_REQUEST, "invalid", text)));
    };
    if let Some((field, text)) = &parsed.refused {
        return Ok(Err(invalid(&json!({ *field: text }))));
    }
    Ok(Ok(parsed))
}

/// `POST /fhir/CarePlan` (`FH7.242`): a care plan form, answered with its
/// patient, encounter, form and id.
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
    let pid = match patient_of(conn, parsed.puuid.as_deref()).await? {
        Ok(pid) => pid,
        Err(refused) => return Ok(refused),
    };
    let Some(euuid) = parsed.euuid else {
        let text = "Encounter reference is required for CarePlan";
        return Ok(invalid(&json!({ "encounter": text })));
    };
    let Some((encounter, owner)) = active_encounter(conn, &euuid).await? else {
        let text = format!("Encounter reference could not be resolved: {euuid}");
        return Ok(invalid(&json!({ "encounter": text })));
    };
    let form =
        match forms::create(conn, (KIND, user), (pid, encounter, owner), parsed.items).await? {
            Ok(form) => form,
            Err(refused) => return Ok(refused),
        };
    let made = json!({
        "pid": pid,
        "encounter": encounter,
        "form_id": form,
        "uuid": format!("{euuid}-SK-{form}"),
    });
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

/// `PUT /fhir/CarePlan/:uuid` (`FH7.243`, `FH7.244`): the form's rows
/// replaced.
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
    let Some((euuid, form)) = key_parts(id) else {
        let text = "Invalid CarePlan id; expected encounter-uuid + \"-SK-\" + form-id";
        return Ok(invalid(&json!({ "uuid": text })));
    };
    let Some((encounter, _)) = active_encounter(conn, euuid).await? else {
        let text = "Encounter not found for given CarePlan id";
        return Ok(invalid(&json!({ "uuid": text })));
    };
    let pid = match patient_of(conn, parsed.puuid.as_deref()).await? {
        Ok(pid) => pid,
        Err(refused) => return Ok(refused),
    };
    if let Err(refused) =
        forms::replace(conn, (KIND, user), (pid, encounter, form), parsed.items).await?
    {
        return Ok(refused);
    }
    Ok(Json(changed(&format!("{euuid}-SK-{form}"))).into_response())
}

/// The care plan `parseOpenEMRRecord` makes of a record with only its id
/// (`FH7.244`).
fn changed(id: &str) -> Value {
    let missing = json!({ "extension": [{
        "valueCode": "unknown",
        "url": "http://hl7.org/fhir/StructureDefinition/data-absent-reason",
    }] });
    json!({
        "id": id,
        "meta": {
            "versionId": "1",
            "lastUpdated": crate::fhir_goal_write::chrono_now(),
            "profile": ["http://hl7.org/fhir/us/core/StructureDefinition/us-core-careplan"],
        },
        "resourceType": "CarePlan",
        "text": missing,
        "status": "active",
        "intent": "plan",
        "category": [{ "coding": [{
            "system": "http://hl7.org/fhir/us/core/CodeSystem/careplan-category",
            "code": "assess-plan",
        }] }],
        "subject": missing,
    })
}

#[cfg(test)]
mod tests {
    use super::parsed;
    use serde_json::json;

    const FHIR: &str = "https://emr.example/apis/default/fhir";

    #[test]
    fn the_last_refusal_is_the_one_answered() {
        let body = json!({
            "intent": "order",
            "activity": [
                { "reference": { "reference": "ServiceRequest/1" } },
                { "detail": { "code": { "text": "Walk" } } },
            ],
        });
        let read = parsed(&body, FHIR).expect("parsed");
        assert_eq!(read.refused.map(|(field, _)| field), Some("activity"));
        assert_eq!(read.items.len(), 1);
    }

    #[test]
    fn activities_take_the_plan_s_status_and_period() {
        let body = json!({
            "status": "active",
            "period": { "start": "2025-07" },
            "activity": [{ "detail": {
                "code": { "coding": [{ "system": "http://loinc.org", "code": "2345-7" }], "text": "Glucose" },
                "status": "scheduled",
                "scheduledString": "daily",
            } }],
        });
        let read = parsed(&body, FHIR).expect("parsed");
        let item = &read.items[0];
        assert_eq!(item.plan_status.as_deref(), Some("scheduled"));
        assert_eq!(item.code.as_deref(), Some("LOINC:2345-7"));
        assert_eq!(item.codetext.as_deref(), Some("Glucose"));
        assert!(
            matches!(&item.date, Some(crate::fhir_generic_write::Day::Date(d)) if d == "2025-07-01")
        );
        assert!(item.proposed_date.is_none());
    }
}
