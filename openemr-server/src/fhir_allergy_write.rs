//! `POST /fhir/AllergyIntolerance` (`spec/fhir` `FH7.225`–`FH7.228`):
//! `FhirGenericRestController` (8.6.0), then
//! `FhirAllergyIntoleranceService::parseFhirResource` and
//! `AllergyIntoleranceService::insert`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::conditions::{self, Issue};
use openemr_db::encounters;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::{self, server_error};
use crate::api_conditions::{chains, patient_of};
use crate::api_validate::validate;
use crate::fhir_generic_write::{
    Day, checked, codings, db_date, fhir_address, first_code, member, openemr_code, patient_uuid,
    reference_uuid, safe_error, stored, string, uuid_text,
};
use crate::fhir_patient_write::{invalid, is_array, items, set};

/// The members `FHIRAllergyIntolerance` has, with those of
/// `FHIRDomainResource` and `FHIRResource` (`FH7.225`).
const MEMBERS: [&str; 28] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "clinicalStatus",
    "verificationStatus",
    "type",
    "category",
    "criticality",
    "code",
    "patient",
    "encounter",
    "onsetDateTime",
    "onsetAge",
    "onsetPeriod",
    "onsetRange",
    "onsetString",
    "recordedDate",
    "recorder",
    "asserter",
    "lastOccurrence",
    "note",
    "reaction",
];

/// The members whose constructor takes only a list (`FH7.225`).
const LISTS: [&str; 7] = [
    "identifier",
    "category",
    "note",
    "reaction",
    "contained",
    "extension",
    "modifierExtension",
];

/// The `lists` columns `parseFhirResource` may fill.
const COLUMNS: [&str; 10] = [
    "title",
    "diagnosis",
    "outcome",
    "enddate",
    "severity_al",
    "verification",
    "user",
    "begdate",
    "comments",
    "reaction",
];

/// What `parseFhirResource` reads before it asks the database: the record,
/// the onset still to store, whether the allergy has ended today, and the
/// recorder's uuid as the reference gives it.
struct Parsed {
    data: Map<String, Value>,
    onset: Option<Day>,
    ended: Option<bool>,
    recorder: Option<String>,
}

/// PHP's `strip_tags`, for a narrative: each tag taken out, a `<` before a
/// space or the end kept.
fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut chars = html.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '<' || chars.peek().is_none_or(|next| next.is_whitespace()) {
            out.push(c);
            continue;
        }
        let mut quote = None;
        for inner in chars.by_ref() {
            match (quote, inner) {
                (None, '>') => break,
                (None, '"' | '\'') => quote = Some(inner),
                (Some(open), close) if open == close => quote = None,
                _ => {}
            }
        }
    }
    out
}

/// The first item of a member a JSON list holds.
fn first(value: Option<&Value>) -> Option<&Value> {
    match value {
        Some(Value::Array(list)) => list.first(),
        _ => None,
    }
}

/// `FhirAllergyIntoleranceService::parseFhirResource` up to the recorder
/// (`FH7.226`); what it throws.
fn parsed(body: &Value, fhir: &str) -> Result<Parsed, String> {
    let mut data = Map::new();
    let reference = string(set(Some(body), "patient"), "reference");
    if let Some(puuid) = reference.and_then(|r| patient_uuid(r, fhir)) {
        data.insert("puuid".to_owned(), json!(puuid));
    }
    let code = set(Some(body), "code");
    let mut title = None;
    let mut diagnoses = Vec::new();
    for coding in codings(code) {
        let system = match member(Some(coding), "system") {
            Some(Value::String(system)) => system.as_str(),
            _ => "",
        };
        match member(Some(coding), "code") {
            Some(Value::Bool(false) | Value::Array(_) | Value::Object(_)) | None => {}
            Some(Value::String(code)) if code.is_empty() => {}
            Some(code) => diagnoses.push(openemr_code(system, code)),
        }
        if title.is_none()
            && let Some(display) = string(Some(coding), "display")
        {
            title = Some(display.to_owned());
        }
    }
    let title = title.or_else(|| string(code, "text").map(str::to_owned));
    if !diagnoses.is_empty() {
        data.insert("diagnosis".to_owned(), json!(diagnoses.join(";")));
    }
    let ended = first_code(set(Some(body), "clinicalStatus")).map(|status| {
        let outcome = if status == "resolved" { "1" } else { "0" };
        data.insert("outcome".to_owned(), json!(outcome));
        status != "active"
    });
    if let Some(Value::String(criticality)) = set(Some(body), "criticality")
        && !criticality.is_empty()
    {
        let severity = match criticality.as_str() {
            "low" => "mild",
            "high" => "severe",
            _ => "unassigned",
        };
        data.insert("severity_al".to_owned(), json!(severity));
    }
    if let Some(verification) = first_code(set(Some(body), "verificationStatus")) {
        data.insert("verification".to_owned(), json!(verification));
    }
    let recorder = string(set(Some(body), "recorder"), "reference")
        .and_then(|r| reference_uuid(r, "Practitioner", fhir))
        .filter(|uuid| !uuid.is_empty());
    let onset = db_date(
        set(Some(body), "onsetDateTime"),
        "AllergyIntolerance.onsetDateTime",
    )?;
    let note = items(set(Some(body), "note"))
        .first()
        .copied()
        .filter(|n| is_array(n));
    if let Some(text) = string(note, "text") {
        data.insert("comments".to_owned(), json!(text));
    }
    let manifestation = items(set(Some(body), "reaction"))
        .first()
        .copied()
        .filter(|r| is_array(r))
        .and_then(|r| first(member(Some(r), "manifestation")));
    let reactions: Vec<String> = codings(manifestation)
        .into_iter()
        .filter_map(|coding| {
            let system = match member(Some(coding), "system") {
                Some(Value::String(system)) => system.as_str(),
                _ => "",
            };
            match member(Some(coding), "code") {
                Some(Value::Bool(false) | Value::Array(_) | Value::Object(_)) | None => None,
                Some(Value::String(code)) if code.is_empty() => None,
                Some(code) => Some(openemr_code(system, code)),
            }
        })
        .collect();
    if !reactions.is_empty() {
        data.insert("reaction".to_owned(), json!(reactions.join(";")));
    }
    let narrative = member(set(Some(body), "text"), "div");
    let title = title.or_else(|| match narrative {
        Some(Value::String(div)) if !div.is_empty() => Some(strip_tags(div)),
        _ => None,
    });
    if let Some(title) = title {
        data.insert("title".to_owned(), json!(title));
    }
    Ok(Parsed {
        data,
        onset,
        ended,
        recorder,
    })
}

/// `PractitionerAttributionPolicy::resolveAndAssert` (`FH7.227`): the
/// recorder's username, when the caller may name them; `None` when not.
async fn recorder_of(
    conn: &mut PgConnection,
    caller: &str,
    uuid: &str,
) -> Result<Option<Option<String>>, openemr_db::Error> {
    if !uuid_text(uuid) {
        return Ok(None);
    }
    let id: Option<i64> = sqlx::query_scalar("SELECT id::bigint FROM users WHERE uuid = $1::uuid")
        .bind(uuid)
        .fetch_optional(&mut *conn)
        .await?;
    let Some(id) = id else {
        return Ok(None);
    };
    let own: Option<i64> = sqlx::query_scalar("SELECT id::bigint FROM users WHERE username = $1")
        .bind(caller)
        .fetch_optional(&mut *conn)
        .await?;
    if own != Some(id) && api::allowed(conn, caller, "admin/users").await.is_err() {
        return Ok(None);
    }
    let username: Option<String> = sqlx::query_scalar("SELECT username FROM users WHERE id = $1")
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    Ok(Some(username.filter(|name| !name.is_empty())))
}

/// The record `parseFhirResource` makes of `body` for `caller`; else the
/// `400` for what it throws (`FH7.226`, `FH7.227`).
async fn record(
    conn: &mut PgConnection,
    caller: &str,
    body: &Map<String, Value>,
) -> Result<Result<Map<String, Value>, Response>, openemr_db::Error> {
    let refused = || safe_error(StatusCode::BAD_REQUEST, "invalid", "Invalid FHIR resource");
    let fhir = fhir_address(conn).await?;
    let Ok(parsed) = parsed(&Value::Object(body.clone()), &fhir) else {
        return Ok(Err(refused()));
    };
    let mut data = parsed.data;
    if let Some(ended) = parsed.ended {
        let today: String = sqlx::query_scalar("SELECT to_char(CURRENT_DATE, 'YYYY-MM-DD')")
            .fetch_one(&mut *conn)
            .await?;
        data.insert(
            "enddate".to_owned(),
            if ended { json!(today) } else { Value::Null },
        );
    }
    if let Some(uuid) = parsed.recorder {
        match recorder_of(conn, caller, &uuid).await? {
            None => return Ok(Err(refused())),
            Some(Some(username)) => {
                data.insert("user".to_owned(), json!(username));
            }
            Some(None) => {}
        }
    }
    if let Some(onset) = parsed.onset {
        let local = stored(conn, onset, true).await?;
        data.insert("begdate".to_owned(), json!(local));
    }
    Ok(Ok(data))
}

/// The columns and values `buildInsertColumns` makes of the record: an
/// empty date is `NULL`.
fn columns(data: &Map<String, Value>) -> Vec<(&'static str, Option<String>)> {
    COLUMNS
        .iter()
        .filter_map(|column| match data.get(*column) {
            Some(Value::String(value)) => Some((*column, Some(value.clone()))),
            Some(Value::Null) => Some((*column, None)),
            _ => None,
        })
        .collect()
}

/// `POST /fhir/AllergyIntolerance` (`FH7.228`): an allergy, answered with
/// its id and uuid.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    caller: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    if let Err(refused) = checked(body, ("AllergyIntolerance", &MEMBERS, &LISTS)) {
        return Ok(refused);
    }
    let data = match record(conn, caller, body).await? {
        Ok(data) => data,
        Err(refused) => return Ok(refused),
    };
    let patient = match data.get("puuid") {
        Some(Value::String(puuid)) => patient_of(conn, puuid).await?,
        _ => None,
    };
    let chained = chains(Issue::Allergy, false, patient.is_some(), false);
    let Ok(messages) = validate(&chained, &data) else {
        return Ok(server_error());
    };
    let (Some(patient), true) = (patient, messages.is_empty()) else {
        return Ok(invalid(&Value::Object(messages)));
    };
    let pid = encounters::pid_of(conn, patient).await?.unwrap_or_default();
    let (now, _) = openemr_db::patients::now(conn).await?;
    let (id, uuid): (i64, Uuid) =
        conditions::insert(conn, Issue::Allergy, pid, now, &columns(&data)).await?;
    let made = json!({ "id": id, "uuid": uuid.to_string() });
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

#[cfg(test)]
mod tests {
    use super::{parsed, strip_tags};
    use serde_json::json;

    const FHIR: &str = "https://emr.example/apis/default/fhir";

    #[test]
    fn tags_are_stripped_as_php_strips_them() {
        assert_eq!(
            strip_tags("<div a=\"x>y\">Bee <b>stings</b></div>"),
            "Bee stings"
        );
        assert_eq!(strip_tags("a < b"), "a < b");
        assert_eq!(strip_tags("end <"), "end <");
    }

    #[test]
    fn the_record_is_what_parse_fhir_resource_makes() {
        let body = json!({
            "resourceType": "AllergyIntolerance",
            "patient": { "reference": "Patient/00000000-0000-4000-8000-000000009805" },
            "code": { "coding": [{ "system": "http://snomed.info/sct", "code": "91936005" }], "text": "Penicillin" },
            "clinicalStatus": { "coding": [{ "code": "inactive" }] },
            "criticality": "high",
            "note": ["first is not an object", { "text": "never read" }],
            "reaction": [{ "manifestation": [{ "coding": [{ "code": 7 }, { "system": "http://snomed.info/sct", "code": "247472004" }] }] }],
            "recorder": { "reference": "Practitioner/x" },
        });
        let read = parsed(&body, FHIR).expect("parsed");
        assert_eq!(
            serde_json::Value::Object(read.data),
            json!({
                "puuid": "00000000-0000-4000-8000-000000009805",
                "title": "Penicillin",
                "diagnosis": "SNOMED-CT:91936005",
                "outcome": "0",
                "severity_al": "severe",
                "reaction": "7;SNOMED-CT:247472004",
            })
        );
        assert_eq!(read.ended, Some(true));
        assert_eq!(read.recorder.as_deref(), Some("x"));
    }
}
