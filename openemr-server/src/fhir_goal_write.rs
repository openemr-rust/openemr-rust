//! `POST /fhir/Goal` and `PUT /fhir/Goal/:uuid` (`spec/fhir`
//! `FH7.235`–`FH7.239`): `FhirGenericRestController` (8.6.0), then
//! `FhirGoalService` and `CarePlanService` of type `goal`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::care_plan_forms::{self as forms, Item, key_parts};
use crate::fhir_generic_write::{
    active_encounter, checked, codings, fhir_address, member, openemr_code, partial_date,
    patient_uuid, reference_uuid, safe_error, string, uuid_text,
};
use crate::fhir_patient_write::{invalid, is_array, items, set};
use crate::fhir_write::outcome;
use crate::oauth_consent::civil;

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
        plan_status: Some(status.clone()),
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
    let form =
        match forms::create(conn, ("goal", user), (pid, encounter, owner), vec![item]).await? {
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
    let Some(visit) = active_encounter(conn, euuid).await? else {
        return Ok(invalid(
            &json!({ "uuid": "Encounter not found for given Goal id" }),
        ));
    };
    let pid = match patient_of(conn, parsed.puuid.as_deref()).await? {
        Ok(pid) => pid,
        Err(refused) => return Ok(refused),
    };
    if let Err(refused) =
        forms::replace(conn, ("goal", user), visit, (pid, form), vec![item]).await?
    {
        return Ok(refused);
    }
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
pub(crate) fn chrono_now() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    utc(now)
}

/// The instant `seconds` after 1970 began, in UTC.
fn utc(seconds: u64) -> String {
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let (year, month, day) = civil(i64::try_from(days).unwrap_or_default());
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}+00:00",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::{parsed, utc};
    use serde_json::json;

    const FHIR: &str = "https://emr.example/apis/default/fhir";

    #[test]
    fn an_instant_is_written_in_utc() {
        assert_eq!(utc(0), "1970-01-01T00:00:00+00:00");
        assert_eq!(utc(1_709_251_199), "2024-02-29T23:59:59+00:00");
        assert_eq!(utc(1_798_761_600), "2027-01-01T00:00:00+00:00");
    }

    #[test]
    fn the_time_now_is_written_the_same_way() {
        let now = super::chrono_now();
        assert!(
            now.as_str() > "2026-01-01" && now.ends_with("+00:00"),
            "{now}"
        );
    }

    #[test]
    fn a_display_stands_for_a_missing_text_and_the_first_target_dates_it() {
        let body = json!({
            "lifecycleStatus": "active",
            "description": { "coding": [{ "display": "Walk daily" }] },
            "target": [{ "dueDate": "2026-03-04" }],
        });
        let item = parsed(&body, FHIR).expect("parsed").item.expect("item");
        assert_eq!(item.codetext.as_deref(), Some("Walk daily"));
        assert_eq!(item.description, None);
        assert!(
            matches!(item.proposed_date, Some(crate::fhir_generic_write::Day::Date(d)) if d == "2026-03-04")
        );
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
            matches!(year.item.expect("item").date, Some(crate::fhir_generic_write::Day::Date(d)) if d == "2025-01-01")
        );
    }
}
