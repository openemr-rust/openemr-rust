//! `POST /fhir/Condition` and `PUT /fhir/Condition/:uuid` (`spec/fhir`
//! `FH7.218`–`FH7.224`): `FhirGenericRestController` (8.6.0), then
//! `FhirConditionService::parseFhirResource` and `ConditionService`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::conditions::{self, Issue};
use openemr_db::encounters;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::server_error;
use crate::api_conditions::{chains, patient_of};
use crate::api_validate::validate;
use crate::fhir_condition;
use crate::fhir_generic_write::{
    Day, checked, codings, db_date, fhir_address, first_code, member, openemr_code, patient_uuid,
    safe_error, stored, string,
};
use crate::fhir_patient_write::{invalid, is_array, items, set};
use crate::fhir_write::outcome;

/// The members `FHIRCondition` has, with those of `FHIRDomainResource`
/// and `FHIRResource` (`FH7.218`).
const MEMBERS: [&str; 33] = [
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
    "category",
    "severity",
    "code",
    "bodySite",
    "subject",
    "encounter",
    "onsetDateTime",
    "onsetAge",
    "onsetPeriod",
    "onsetRange",
    "onsetString",
    "abatementDateTime",
    "abatementAge",
    "abatementPeriod",
    "abatementRange",
    "abatementString",
    "recordedDate",
    "recorder",
    "asserter",
    "stage",
    "evidence",
    "note",
];

/// The members whose constructor takes only a list (`FH7.218`).
const LISTS: [&str; 9] = [
    "identifier",
    "category",
    "bodySite",
    "stage",
    "evidence",
    "note",
    "contained",
    "extension",
    "modifierExtension",
];

/// The `lists` columns `parseFhirResource` may fill, in its order.
const COLUMNS: [&str; 9] = [
    "subtype",
    "title",
    "diagnosis",
    "outcome",
    "occurrence",
    "verification",
    "begdate",
    "enddate",
    "comments",
];

/// A record and its begin and end dates, still to store.
type Record = (Map<String, Value>, [Option<Day>; 2]);

/// `FhirConditionService::parseFhirResource` (`FH7.219`): the record, its
/// dates still to store; or what it throws.
fn parsed(body: &Value, fhir: &str) -> Result<Record, String> {
    let mut data = Map::new();
    let mut put = |key: &str, value: String| {
        data.insert(key.to_owned(), Value::String(value));
    };
    let categories = items(set(Some(body), "category"));
    if let Some(subtype) = first_code(categories.first().copied()) {
        put("subtype", subtype.to_owned());
    }
    let subject = string(set(Some(body), "subject"), "reference");
    if let Some(puuid) = subject.and_then(|r| patient_uuid(r, fhir)) {
        put("puuid", puuid);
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
    if let Some(title) = title {
        put("title", title);
    }
    if !diagnoses.is_empty() {
        put("diagnosis", diagnoses.join(";"));
    }
    if let Some(status) = first_code(set(Some(body), "clinicalStatus")) {
        put(
            "outcome",
            if status == "resolved" { "1" } else { "0" }.to_owned(),
        );
        if status == "recurrence" {
            put("occurrence", "2".to_owned());
        }
    }
    if let Some(verification) = first_code(set(Some(body), "verificationStatus")) {
        put("verification", verification.to_owned());
    }
    let begdate = db_date(set(Some(body), "onsetDateTime"), "Condition.onsetDateTime")?;
    let enddate = db_date(
        set(Some(body), "abatementDateTime"),
        "Condition.abatementDateTime",
    )?;
    let notes: Vec<&str> = items(set(Some(body), "note"))
        .into_iter()
        .filter(|note| is_array(note))
        .filter_map(|note| string(Some(note), "text"))
        .collect();
    if !notes.is_empty() {
        put("comments", notes.join("\n\n"));
    }
    Ok((data, [begdate, enddate]))
}

/// The record `parseFhirResource` makes of `body`, its dates made local;
/// else the `400` for what it throws (`FH7.220`).
async fn record(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Result<Map<String, Value>, Response>, openemr_db::Error> {
    let fhir = fhir_address(conn).await?;
    let Ok((mut data, dates)) = parsed(&Value::Object(body.clone()), &fhir) else {
        let text = "Invalid FHIR resource";
        return Ok(Err(safe_error(StatusCode::BAD_REQUEST, "invalid", text)));
    };
    for (column, day) in ["begdate", "enddate"].into_iter().zip(dates) {
        if let Some(day) = day {
            let local = stored(conn, day, false).await?;
            data.insert(column.to_owned(), Value::String(local));
        }
    }
    let mut ordered = Map::new();
    for key in [
        "subtype",
        "puuid",
        "title",
        "diagnosis",
        "outcome",
        "occurrence",
        "verification",
        "begdate",
        "enddate",
        "comments",
    ] {
        if let Some(value) = data.remove(key) {
            ordered.insert(key.to_owned(), value);
        }
    }
    Ok(Ok(ordered))
}

/// The columns and values `buildInsertColumns` and `buildUpdateColumns`
/// make of the record.
fn columns(data: &Map<String, Value>) -> Vec<(&'static str, Option<String>)> {
    COLUMNS
        .iter()
        .filter_map(|column| match data.get(*column) {
            Some(Value::String(value)) => Some((*column, Some(value.clone()))),
            _ => None,
        })
        .collect()
}

/// `POST /fhir/Condition` (`FH7.221`): a medical problem,
/// answered with its id and uuid.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    if let Err(refused) = checked(body, ("Condition", &MEMBERS, &LISTS)) {
        return Ok(refused);
    }
    let data = match record(conn, body).await? {
        Ok(data) => data,
        Err(refused) => return Ok(refused),
    };
    let patient = match data.get("puuid") {
        Some(Value::String(puuid)) => patient_of(conn, puuid).await?,
        _ => None,
    };
    let chained = chains(Issue::MedicalProblem, false, patient.is_some(), false);
    let Ok(messages) = validate(&chained, &data) else {
        return Ok(server_error());
    };
    let (Some(patient), true) = (patient, messages.is_empty()) else {
        return Ok(invalid(&Value::Object(messages)));
    };
    let pid = encounters::pid_of(conn, patient).await?.unwrap_or_default();
    let (now, _) = openemr_db::patients::now(conn).await?;
    let (id, uuid) =
        conditions::insert(conn, Issue::MedicalProblem, pid, now, &columns(&data)).await?;
    let made = json!({ "id": id, "uuid": uuid.to_string() });
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

/// `PUT /fhir/Condition/:uuid` (`FH7.222`–`FH7.224`): the medical
/// problem changed, answered as `GET` would show it as a problem.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn update(
    conn: &mut PgConnection,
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
    if let Err(refused) = checked(body, ("Condition", &MEMBERS, &LISTS)) {
        return Ok(refused);
    }
    let mut data = match record(conn, body).await? {
        Ok(data) => data,
        Err(refused) => return Ok(refused),
    };
    let Some(Value::String(puuid)) = data.get("puuid").cloned() else {
        let text = "Condition.subject is required and must reference a known patient";
        return Ok(invalid(&json!({ "subject": text })));
    };
    let pid = match Uuid::parse_str(&puuid) {
        Ok(patient) => encounters::pid_of(conn, patient).await?,
        Err(_) => None,
    };
    let Some(pid) = pid else {
        let text = format!("Patient reference could not be resolved: {puuid}");
        return Ok(invalid(&json!({ "subject": text })));
    };
    data.insert("uuid".to_owned(), json!(id));
    let problem = Uuid::parse_str(id).ok();
    let listed = match problem {
        Some(uuid) => conditions::exists(conn, uuid).await?,
        None => false,
    };
    let Ok(messages) = validate(&chains(Issue::MedicalProblem, true, true, listed), &data) else {
        return Ok(server_error());
    };
    if !messages.is_empty() {
        return Ok(invalid(&Value::Object(messages)));
    }
    let not_found = || invalid(&json!({ "uuid": "Condition not found" }));
    let Some(problem) = problem else {
        return Ok(not_found());
    };
    if conditions::pid_of(conn, Issue::MedicalProblem, problem).await? != Some(pid) {
        return Ok(not_found());
    }
    let values = columns(&data);
    if values.is_empty() {
        let text = "The resource could not be updated";
        return Ok(safe_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "exception",
            text,
        ));
    }
    conditions::update(conn, Issue::MedicalProblem, problem, pid, &values).await?;
    fhir_condition::written(conn, problem).await
}

#[cfg(test)]
mod tests {
    use super::parsed;
    use serde_json::json;

    const FHIR: &str = "https://emr.example/apis/default/fhir";
    const PATIENT: &str = "00000000-0000-4000-8000-000000009801";

    #[test]
    fn the_record_is_what_parse_fhir_resource_makes() {
        let body = json!({
            "resourceType": "Condition",
            "category": [{ "coding": [{ "code": "problem-list-item" }] }],
            "subject": { "reference": format!("Patient/{PATIENT}") },
            "code": {
                "coding": [
                    { "system": "http://hl7.org/fhir/sid/icd-10-cm", "code": "E11.9" },
                    { "code": "X1", "display": "Diabetes" },
                    { "code": "" },
                ],
                "text": "ignored",
            },
            "clinicalStatus": { "coding": [{ "code": "recurrence" }] },
            "verificationStatus": { "coding": [{ "code": "confirmed" }] },
            "note": [{ "text": "a" }, "b", { "text": "" }, { "text": "c" }],
        });
        let (data, _) = parsed(&body, FHIR).expect("parsed");
        assert_eq!(
            serde_json::Value::Object(data),
            json!({
                "subtype": "problem-list-item",
                "puuid": PATIENT,
                "title": "Diabetes",
                "diagnosis": "ICD10:E11.9;X1",
                "outcome": "0",
                "occurrence": "2",
                "verification": "confirmed",
                "comments": "a\n\nc",
            })
        );
    }
}
