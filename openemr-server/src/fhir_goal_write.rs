//! `POST /fhir/Goal` and `PUT /fhir/Goal/:uuid` (`spec/fhir`
//! `FH7.235`–`FH7.239`): `FhirGenericRestController` (8.6.0), then
//! `FhirGoalService` and `CarePlanService` of type `goal`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_generic_write::{
    Day, checked, codings, fhir_address, member, openemr_code, partial_date, patient_uuid,
    reference_uuid, safe_error, stored, string, uuid_text,
};
use crate::fhir_patient_write::{invalid, is_array, items, set};
use crate::fhir_write::outcome;

/// The members `FHIRGoal` has, with those of `FHIRDomainResource` and
/// `FHIRResource` (`FH7.235`).
const MEMBERS: [&str; 25] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "lifecycleStatus",
    "achievementStatus",
    "category",
    "priority",
    "description",
    "subject",
    "startDate",
    "startCodeableConcept",
    "target",
    "statusDate",
    "statusReason",
    "expressedBy",
    "addresses",
    "note",
    "outcomeCode",
    "outcomeReference",
];

/// The members whose constructor takes only a list (`FH7.235`).
const LISTS: [&str; 10] = [
    "identifier",
    "category",
    "target",
    "addresses",
    "note",
    "outcomeCode",
    "outcomeReference",
    "contained",
    "extension",
    "modifierExtension",
];

/// The extension that names a goal's encounter.
const ENCOUNTER: &str = "http://hl7.org/fhir/StructureDefinition/encounter-associatedEncounter";

/// One `form_care_plan` row `parseFhirResource` makes, its dates still to
/// store.
#[derive(Default)]
struct Item {
    plan_status: String,
    code: Option<String>,
    codetext: Option<String>,
    description: Option<String>,
    date: Option<Day>,
    proposed_date: Option<Day>,
}

/// What `parseFhirResource` makes: the patient, the encounter and the row;
/// or the field and message it refuses with.
struct Parsed {
    puuid: Option<String>,
    euuid: Option<String>,
    item: Result<Item, (&'static str, &'static str)>,
}

/// `FhirGoalService::parseFhirResource` (`FH7.236`); what it throws.
fn parsed(body: &Value, fhir: &str) -> Result<Parsed, String> {
    let at = |key: &str| set(Some(body), key);
    let puuid = string(at("subject"), "reference").and_then(|r| patient_uuid(r, fhir));
    let mut euuid = None;
    if let Some(extension) = items(at("extension"))
        .into_iter()
        .filter(|e| is_array(e))
        .find(|e| matches!(member(Some(e), "url"), Some(Value::String(url)) if url == ENCOUNTER))
    {
        euuid = string(member(Some(extension), "valueReference"), "reference")
            .and_then(|r| reference_uuid(r, "Encounter", fhir))
            .filter(|uuid| uuid_text(uuid));
    }
    let refused = |field, text| {
        Ok(Parsed {
            puuid: puuid.clone(),
            euuid: euuid.clone(),
            item: Err((field, text)),
        })
    };
    let Some(Value::String(status)) =
        at("lifecycleStatus").filter(|s| s.as_str().is_some_and(|s| !s.is_empty()))
    else {
        return refused(
            "lifecycleStatus",
            "Goal.lifecycleStatus is required (FHIR R4 1..1)",
        );
    };
    let mut item = Item {
        plan_status: status.clone(),
        ..Item::default()
    };
    let description = at("description");
    let text = string(description, "text");
    if let Some(text) = text {
        item.description = Some(text.to_owned());
        item.codetext = Some(text.to_owned());
    }
    let coding = codings(description).first().copied();
    let code = string(coding, "code");
    if let Some(code) = code {
        let system = string(coding, "system").unwrap_or_default();
        let stored = (!system.is_empty())
            .then(|| openemr_code(system, &Value::String(code.to_owned())))
            .filter(|stored| stored.contains(':'));
        let Some(stored) = stored else {
            return refused(
                "description",
                "Goal.description.coding carries no system OpenEMR recognises, so the code cannot be stored without misattributing it",
            );
        };
        item.code = Some(stored);
    }
    let display = match member(coding, "display") {
        Some(Value::String(display)) => Some(display.clone()),
        _ => None,
    };
    if item.codetext.is_none() {
        item.codetext.clone_from(&display);
    }
    if text.is_none() && code.is_none() && display.is_none() {
        return refused("description", "Goal.description is required (FHIR R4 1..1)");
    }
    item.date = partial_date(at("startDate"), "Goal.startDate")?;
    let target = match at("target") {
        Some(Value::Array(list)) => list.first(),
        _ => None,
    };
    item.proposed_date = partial_date(member(target, "dueDate"), "Goal.target[0].dueDate")?;
    Ok(Parsed {
        puuid,
        euuid,
        item: Ok(item),
    })
}

/// The patient's `pid` and the encounter's number, or the refusal
/// (`FH7.237`).
async fn patient_of(
    conn: &mut PgConnection,
    puuid: Option<&str>,
) -> Result<Result<i64, Response>, openemr_db::Error> {
    let Some(puuid) = puuid else {
        return Ok(Err(invalid(
            &json!({ "subject": "FHIR Goal requires a Patient reference" }),
        )));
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

/// `EncounterService::getActiveEncounterByUuid`: the number of an
/// encounter whose visit form is not deleted, and its patient.
async fn active_encounter(
    conn: &mut PgConnection,
    euuid: &str,
) -> Result<Option<(i64, i64)>, openemr_db::Error> {
    Ok(sqlx::query_as(
        "SELECT fe.encounter::bigint, fe.pid::bigint FROM form_encounter fe \
         WHERE fe.uuid = $1::uuid AND NOT EXISTS (SELECT 1 FROM forms f \
           WHERE f.encounter = fe.encounter AND f.pid = fe.pid \
             AND f.formdir = 'newpatient' AND f.deleted <> 0) \
         LIMIT 1",
    )
    .bind(euuid)
    .fetch_optional(&mut *conn)
    .await?)
}

/// `insertFormCarePlanRow` of `item` in the form `form` (`FH7.237`).
async fn insert_row(
    conn: &mut PgConnection,
    (form, pid, encounter): (i64, i64, i64),
    (user, group): (&str, &str),
    item: Item,
) -> Result<(), openemr_db::Error> {
    let date = match item.date {
        Some(day) => Some(stored(conn, day, true).await?),
        None => None,
    };
    let proposed = match item.proposed_date {
        Some(day) => Some(stored(conn, day, true).await?),
        None => None,
    };
    sqlx::query(
        "INSERT INTO form_care_plan (id, pid, groupname, \"user\", encounter, authorized, activity, \
           code, codetext, description, date, date_end, proposed_date, plan_status, care_plan_type, \
           note_related_to, reason_code, reason_status, reason_description, reason_date_low, \
           reason_date_high) \
         VALUES ($1, $2, $3, $4, $5::text, 0, 1, $6, $7, $8, $9::timestamp, NULL, $10::timestamp, \
           $11, 'goal', '', '', '', '', NULL, NULL)",
    )
    .bind(form)
    .bind(pid)
    .bind(group)
    .bind(user)
    .bind(encounter)
    .bind(item.code.unwrap_or_default())
    .bind(item.codetext.unwrap_or_default())
    .bind(item.description.unwrap_or_default())
    .bind(date)
    .bind(proposed)
    .bind(item.plan_status)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The caller's `authProvider`, the group their forms are filed under.
async fn group_of(conn: &mut PgConnection, user: &str) -> Result<String, openemr_db::Error> {
    Ok(openemr_db::encounters::group_of(conn, user)
        .await?
        .unwrap_or_default())
}

/// `POST /fhir/Goal` (`FH7.237`): a care plan form of the goal, answered
/// with its patient, encounter, form and id.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    user: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    if let Err(refused) = checked(body, ("Goal", &MEMBERS, &LISTS)) {
        return Ok(refused);
    }
    let fhir = fhir_address(conn).await?;
    let Ok(parsed) = parsed(&Value::Object(body.clone()), &fhir) else {
        return Ok(safe_error(
            StatusCode::BAD_REQUEST,
            "invalid",
            "Invalid FHIR resource",
        ));
    };
    let item = match parsed.item {
        Ok(item) => item,
        Err((field, text)) => return Ok(invalid(&json!({ field: text }))),
    };
    let pid = match patient_of(conn, parsed.puuid.as_deref()).await? {
        Ok(pid) => pid,
        Err(refused) => return Ok(refused),
    };
    let Some(euuid) = parsed.euuid else {
        let text =
            format!("FHIR Goal create requires an encounter; supply via extension url {ENCOUNTER}");
        return Ok(invalid(&json!({ "encounter": text })));
    };
    let Some((encounter, owner)) = active_encounter(conn, &euuid).await? else {
        let text = format!("Encounter reference could not be resolved: {euuid}");
        return Ok(invalid(&json!({ "encounter": text })));
    };
    if owner != pid {
        let text = "Encounter reference does not belong to this patient";
        return Ok(invalid(&json!({ "encounter": text })));
    }
    let group = group_of(conn, user).await?;
    let form = openemr_db::encounters::next_number(conn).await?;
    sqlx::query(
        "INSERT INTO forms (date, encounter, form_name, form_id, pid, \"user\", groupname, \
           authorized, formdir, therapy_group_id) \
         VALUES (LOCALTIMESTAMP(0), $1, 'Care Plan Form', $2, $3, $4, $5, 0, 'care_plan', NULL)",
    )
    .bind(encounter)
    .bind(form)
    .bind(pid)
    .bind(user)
    .bind(&group)
    .execute(&mut *conn)
    .await?;
    insert_row(conn, (form, pid, encounter), (user, &group), item).await?;
    let made = json!({
        "pid": pid,
        "encounter": encounter,
        "form_id": form,
        "uuid": format!("{euuid}-SK-{form}"),
    });
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

/// The encounter's uuid and the form's id a goal's id names (`FH7.238`):
/// `<uuid>-SK-<form>`, or the older `<uuid>_<form>`.
fn key_parts(id: &str) -> Option<(&str, i64)> {
    let separator = if id.contains('_') { "_" } else { "-SK-" };
    let mut parts = id.split(separator);
    let euuid = parts.next().unwrap_or_default();
    let form = parts.next().unwrap_or_default();
    let form: i64 = form.trim().parse().ok().filter(|f| *f > 0)?;
    uuid_text(euuid).then_some((euuid, form))
}

/// `PUT /fhir/Goal/:uuid` (`FH7.238`, `FH7.239`): the goal's rows
/// replaced, answered as `parseOpenEMRRecord` makes a goal of what
/// `CarePlanService::replace` returns.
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
    if let Err(refused) = checked(body, ("Goal", &MEMBERS, &LISTS)) {
        return Ok(refused);
    }
    let fhir = fhir_address(conn).await?;
    let Ok(parsed) = parsed(&Value::Object(body.clone()), &fhir) else {
        return Ok(safe_error(
            StatusCode::BAD_REQUEST,
            "invalid",
            "Invalid FHIR resource",
        ));
    };
    let item = match parsed.item {
        Ok(item) => item,
        Err((field, text)) => return Ok(invalid(&json!({ field: text }))),
    };
    let Some((euuid, form)) = key_parts(id) else {
        let text = "Invalid Goal id; expected encounter-uuid + \"-SK-\" + form-id";
        return Ok(invalid(&json!({ "uuid": text })));
    };
    let Some((encounter, _)) = active_encounter(conn, euuid).await? else {
        return Ok(invalid(
            &json!({ "uuid": "Encounter not found for given Goal id" }),
        ));
    };
    let pid = match patient_of(conn, parsed.puuid.as_deref()).await? {
        Ok(pid) => pid,
        Err(refused) => return Ok(refused),
    };
    let existing: Option<i64> = sqlx::query_scalar(
        "SELECT f.pid::bigint FROM forms f \
         JOIN form_care_plan fcp ON fcp.id = f.form_id AND fcp.encounter = f.encounter::text \
           AND fcp.pid = f.pid \
         WHERE f.encounter = $1 AND f.form_id = $2 AND f.formdir = 'care_plan' AND f.deleted = 0 \
           AND fcp.care_plan_type = 'goal' LIMIT 1",
    )
    .bind(encounter)
    .bind(form)
    .fetch_optional(&mut *conn)
    .await?
    .flatten();
    let Some(owner) = existing else {
        let text = "Care plan form not found for given encounter and form id";
        return Ok(invalid(&json!({ "uuid": text })));
    };
    if owner != pid {
        let text = "Care plan does not belong to the referenced patient";
        return Ok(invalid(&json!({ "subject": text })));
    }
    sqlx::query(
        "DELETE FROM form_care_plan WHERE id = $1 AND pid = $2 AND encounter = $3::text \
           AND care_plan_type = 'goal'",
    )
    .bind(form)
    .bind(pid)
    .bind(encounter)
    .execute(&mut *conn)
    .await?;
    let group = group_of(conn, user).await?;
    insert_row(conn, (form, pid, encounter), (user, &group), item).await?;
    Ok(Json(changed(&format!("{euuid}-SK-{form}"))).into_response())
}

/// The goal `parseOpenEMRRecord` makes of a record with only its id
/// (`FH7.239`).
fn changed(id: &str) -> Value {
    let now = chrono_now();
    json!({
        "id": id,
        "meta": {
            "versionId": "1",
            "lastUpdated": now,
            "profile": ["http://hl7.org/fhir/us/core/StructureDefinition/us-core-goal"],
        },
        "resourceType": "Goal",
        "lifecycleStatus": "active",
        "category": [{ "coding": [{
            "system": "http://hl7.org/fhir/goal-category",
            "code": "physiological",
            "display": "Physiological",
        }] }],
        "subject": { "extension": [{
            "valueCode": "unknown",
            "url": "http://hl7.org/fhir/StructureDefinition/data-absent-reason",
        }] },
    })
}

/// The time now in UTC, as `UtilsService::getDateFormattedAsUTC` writes it.
fn chrono_now() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (days, rest) = (now / 86_400, now % 86_400);
    let days = i64::try_from(days).unwrap_or_default() + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}+00:00",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::{key_parts, parsed};
    use serde_json::json;

    const FHIR: &str = "https://emr.example/apis/default/fhir";

    #[test]
    fn ids_name_an_encounter_and_a_form() {
        let euuid = "00000000-0000-4000-a000-000000009801";
        assert_eq!(key_parts(&format!("{euuid}-SK-9871")), Some((euuid, 9871)));
        assert_eq!(key_parts(&format!("{euuid}_9871")), Some((euuid, 9871)));
        assert_eq!(key_parts(&format!("{euuid}-SK-0")), None);
        assert_eq!(key_parts("nope-SK-1"), None);
    }

    #[test]
    fn a_goal_needs_a_status_and_a_description() {
        let none = parsed(&json!({"resourceType": "Goal"}), FHIR).expect("parsed");
        assert_eq!(
            none.item.err(),
            Some((
                "lifecycleStatus",
                "Goal.lifecycleStatus is required (FHIR R4 1..1)"
            ))
        );
        let bare = parsed(&json!({"lifecycleStatus": "active"}), FHIR).expect("parsed");
        assert_eq!(
            bare.item.err(),
            Some(("description", "Goal.description is required (FHIR R4 1..1)"))
        );
        let unknown = parsed(
            &json!({"lifecycleStatus": "active", "description": {"coding": [{"code": "x"}]}}),
            FHIR,
        )
        .expect("parsed");
        assert_eq!(
            unknown.item.err().map(|(field, _)| field),
            Some("description")
        );
        let year = parsed(&json!({"lifecycleStatus": "active", "description": {"text": "Walk"}, "startDate": "2025"}), FHIR).expect("parsed");
        assert!(
            matches!(year.item.expect("item").date, Some(super::Day::Date(d)) if d == "2025-01-01")
        );
    }
}
