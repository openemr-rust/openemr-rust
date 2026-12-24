//! The standard API's medical problem and allergy routes (`AP6.62`–`AP6.70`),
//! as OpenEMR's `ConditionRestController` and `AllergyIntoleranceRestController`
//! answer them (`src/RestControllers/`).

use axum::http::StatusCode;
use axum::response::Response;
use openemr_db::codes;
use openemr_db::conditions::{self, Issue, Search};
use openemr_db::encounters;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::failure;
use crate::api_patients::{column_values, paged_links};
use crate::api_records::{processing, query_parameters, with_site};
use crate::api_sensitivity::Sight;
use crate::api_validate::{Chain, Rule, body_fields, filter, validate};

/// `BaseValidator::validateId`'s `400` for `value`.
fn invalid(value: &str) -> Response {
    processing(
        StatusCode::BAD_REQUEST,
        json!({ "uuid": { "invalid or nonexisting value": format!("value {value}") } }),
        json!([]),
        json!([]),
    )
}

/// PHP's array key for `text`: a canonical decimal integer becomes one.
fn php_key(text: &str) -> Result<i64, &str> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let canonical = !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'))
        && text != "-0";
    match text.parse::<i64>() {
        Ok(n) if canonical => Ok(n),
        _ => Err(text),
    }
}

/// `BaseService::addCoding`: each `;`-separated code of `diagnosis`
/// keyed by its code (a later one replacing an earlier in its place), with
/// its description, type and system; as PHP encodes the array (a list when
/// its keys are `0`, `1`, …).
pub(crate) async fn coding(
    conn: &mut PgConnection,
    diagnosis: &str,
) -> Result<Value, openemr_db::Error> {
    if diagnosis.is_empty() || diagnosis == "0" {
        return Ok(json!([]));
    }
    let mut entries: Vec<(String, Value)> = Vec::new();
    for diag in diagnosis.split(';') {
        let (kind, code) = match diag.split_once(':') {
            Some((kind, rest)) => (Some(kind), rest.split(':').next().unwrap_or_default()),
            None => (None, diag),
        };
        let value = json!({
            "code": code,
            "description": codes::lookup_description(conn, diag).await?,
            "code_type": kind,
            "system": codes::system_for(kind),
        });
        let key = match php_key(code) {
            Ok(n) => n.to_string(),
            Err(text) => text.to_owned(),
        };
        match entries.iter_mut().find(|(k, _)| *k == key) {
            Some(entry) => entry.1 = value,
            None => entries.push((key, value)),
        }
    }
    let list = entries
        .iter()
        .enumerate()
        .all(|(i, (k, _))| php_key(k) == Ok(i64::try_from(i).unwrap_or(-1)));
    Ok(if list {
        Value::Array(entries.into_iter().map(|(_, v)| v).collect())
    } else {
        Value::Object(entries.into_iter().collect())
    })
}

/// A row as `search` makes it, and whether PHP's `json_encode` fails on
/// it (a binary uuid that is not UTF-8).
struct Found {
    row: Value,
    malformed: bool,
}

/// The `500` `json_encode` ends in on a binary uuid.
fn malformed() -> Response {
    failure(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Malformed UTF-8 characters, possibly incorrectly encoded",
        0,
    )
}

/// A uuid PHP left as its 16 bytes: those bytes as text when they are
/// UTF-8, else `None`.
fn raw_uuid(value: Option<&Value>) -> Option<Value> {
    match value {
        Some(Value::String(text)) => Uuid::parse_str(text).ok().and_then(|uuid| {
            std::str::from_utf8(uuid.as_bytes())
                .ok()
                .map(|s| Value::String(s.to_owned()))
        }),
        _ => Some(Value::Null),
    }
}

/// PHP's `empty` of a column's value.
fn blank(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.is_empty() || s == "0",
        Some(_) => false,
    }
}

/// The `issue`s `search` selects, as `ConditionService` and
/// `AllergyIntoleranceService` make them (`AP6.62`, `AP6.69`): a problem
/// once for each linked visit `username` may see (`AP6.138`). An allergy is
/// always shown, as in the FHIR API.
async fn found(
    conn: &mut PgConnection,
    username: &str,
    issue: Issue,
    search: Search,
) -> Result<Vec<Found>, openemr_db::Error> {
    let (tables, rows) = match issue {
        Issue::MedicalProblem => (
            vec![Table::Lists, Table::PatientData, Table::FormEncounter],
            None,
        ),
        Issue::Allergy => (
            vec![
                Table::Lists,
                Table::PatientData,
                Table::Users,
                Table::Facility,
            ],
            Some(()),
        ),
    };
    for table in tables {
        records::fill_missing_uuids(conn, table).await?;
    }
    let rows = match rows {
        None => {
            let rows = conditions::search(conn, search).await?;
            Sight::of(username)
                .seen(conn, rows, "encounter_uuid")
                .await?
        }
        Some(()) => conditions::allergies(conn, search).await?,
    };
    let mut out: Vec<Found> = Vec::new();
    for mut row in rows {
        let mut bad = false;
        if let Some(Value::String(diagnosis)) = row.get("diagnosis").cloned()
            && !diagnosis.is_empty()
        {
            row.insert("diagnosis".to_owned(), coding(conn, &diagnosis).await?);
        }
        if issue == Issue::Allergy {
            if !blank(row.get("reaction"))
                && let Some(Value::String(codes)) = row.get("reaction_codes").cloned()
                && !blank(row.get("reaction_codes"))
            {
                row.insert("reaction".to_owned(), coding(conn, &codes).await?);
            }
            for key in ["practitioner_uuid", "organization_uuid"] {
                match raw_uuid(row.get(key)) {
                    Some(value) => {
                        row.insert(key.to_owned(), value);
                    }
                    None => bad = true,
                }
            }
            if out.iter().any(|f| f.row.get("uuid") == row.get("uuid")) {
                continue;
            }
        }
        out.push(Found {
            row: Value::Object(row),
            malformed: bad,
        });
    }
    Ok(out)
}

/// `GET /api/medical_problem`, `GET /api/allergy` and their patients'
/// `GET /api/patient/:puuid/…[/:uuid]` (`AP6.62`, `AP6.69`): `base` is the
/// site address and the request's path; the patient and the issue, when
/// given, must exist (an issue as any `lists` row).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    username: &str,
    issue: Issue,
    (base, site, raw_query): (&str, &str, Option<&str>),
    (puuid, muuid): (Option<&str>, Option<&str>),
) -> Result<Response, openemr_db::Error> {
    let mut search = Search::default();
    if let Some(puuid) = puuid {
        match Uuid::parse_str(puuid) {
            Ok(uuid) if encounters::patient_exists(conn, uuid).await? => search.puuid = Some(uuid),
            _ => return Ok(invalid(puuid)),
        }
    }
    if let Some(muuid) = muuid {
        match Uuid::parse_str(muuid) {
            Ok(uuid) if conditions::exists(conn, uuid).await? => search.uuid = Some(uuid),
            _ => return Ok(invalid(muuid)),
        }
    }
    let rows = found(conn, username, issue, search).await?;
    if rows.iter().any(|f| f.malformed) {
        return Ok(malformed());
    }
    let parameters = with_site(query_parameters(raw_query), site);
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Array(rows.into_iter().map(|f| f.row).collect()),
        paged_links(base, &parameters, (0, 0, false)),
    ))
}

/// The first `issue` `uuid` names, as `getOne` answers it: `status`
/// with it in `data`, else `none` with `[]`.
async fn first(
    conn: &mut PgConnection,
    username: &str,
    issue: Issue,
    uuid: Uuid,
    (status, none): (StatusCode, StatusCode),
) -> Result<Response, openemr_db::Error> {
    let search = Search {
        puuid: None,
        uuid: Some(uuid),
    };
    let rows = found(conn, username, issue, search).await?;
    Ok(match rows.into_iter().next() {
        Some(Found {
            malformed: true, ..
        }) => crate::work::kept(malformed()),
        Some(Found { row, .. }) => processing(status, json!([]), row, json!([])),
        None => processing(none, json!([]), json!([]), json!([])),
    })
}

/// `GET /api/medical_problem/:muuid` and `GET /api/allergy/:auuid`
/// (`AP6.63`, `AP6.69`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(
    conn: &mut PgConnection,
    username: &str,
    issue: Issue,
    muuid: &str,
) -> Result<Response, openemr_db::Error> {
    let Ok(uuid) = Uuid::parse_str(muuid) else {
        return Ok(failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "UUID columns must be a valid UUID string",
            0,
        ));
    };
    let statuses = (StatusCode::OK, StatusCode::NOT_FOUND);
    first(conn, username, issue, uuid, statuses).await
}

/// The columns and values `buildInsertColumns` (`update` false) or
/// `buildUpdateColumns` makes of `data`'s [`Issue::fields`].
fn field_values(
    issue: Issue,
    data: &Map<String, Value>,
    update: bool,
) -> Vec<(&'static str, Option<String>)> {
    let columns: Vec<(String, String)> = issue
        .fields()
        .iter()
        .map(|c| ((*c).to_owned(), (*c).to_owned()))
        .collect();
    column_values(data, &columns, update)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(column, value)| {
            issue
                .fields()
                .iter()
                .find(|c| **c == column)
                .map(|c| (*c, value))
        })
        .collect()
}

/// `ConditionValidator`'s or `AllergyIntoleranceValidator`'s chains:
/// `update` makes every one optional (keeping required ones not empty)
/// and checks `uuid`.
pub(crate) fn chains(issue: Issue, update: bool, patient: bool, listed: bool) -> Vec<Chain> {
    use Rule::{Callback, Date, LengthBetween, Uuid as IsUuid};
    let mut out = vec![
        Chain::required("title", vec![LengthBetween(2, 255)]),
        if issue == Issue::Allergy {
            Chain::optional("begdate", vec![Date])
        } else {
            Chain::required("begdate", vec![Date])
        },
        Chain::optional("diagnosis", vec![LengthBetween(2, 255)]),
        Chain::optional("enddate", vec![Date]),
    ];
    if issue == Issue::Allergy {
        out.push(Chain::optional("comments", vec![]));
    }
    out.push(Chain::required("puuid", vec![Callback(patient)]).named("Patient UUID"));
    if update {
        for chain in &mut out {
            chain.required = false;
        }
        let name = match issue {
            Issue::MedicalProblem => "Condition UUID",
            Issue::Allergy => "Allergy UUID",
        };
        out.push(Chain::required("uuid", vec![Callback(listed), IsUuid]).named(name));
    }
    out
}

/// The `500` PHP ends in for a value Particle cannot read: the first of
/// `data`'s chained fields holding an array or object.
fn unreadable(data: &Map<String, Value>) -> Response {
    let found = ["title", "begdate", "diagnosis", "enddate"]
        .iter()
        .find_map(|key| match data.get(*key) {
            Some(Value::Array(_)) => Some((*key, "array")),
            Some(Value::Object(_)) => Some((*key, "stdClass")),
            _ => None,
        });
    let message = match found {
        Some(("begdate" | "enddate", kind)) => format!(
            "date_create_from_format(): Argument #2 ($datetime) must be of type string, {kind} given"
        ),
        Some((_, kind)) => {
            format!("strlen(): Argument #1 ($string) must be of type string, {kind} given")
        }
        None => "An error occurred".to_owned(),
    };
    failure(StatusCode::INTERNAL_SERVER_ERROR, &message, 0)
}

/// A `400` with `messages` as `validationErrors`.
fn refused(messages: Value) -> Response {
    processing(StatusCode::BAD_REQUEST, messages, json!([]), json!([]))
}

/// The patient `puuid` names, when it is a uuid.
pub(crate) async fn patient_of(
    conn: &mut PgConnection,
    puuid: &str,
) -> Result<Option<Uuid>, openemr_db::Error> {
    Ok(match Uuid::parse_str(puuid) {
        Ok(uuid) if encounters::patient_exists(conn, uuid).await? => Some(uuid),
        _ => None,
    })
}

/// `POST /api/patient/:puuid/medical_problem` and `…/allergy` (`AP6.66`,
/// `AP6.70`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn create(
    conn: &mut PgConnection,
    issue: Issue,
    puuid: &str,
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    let mut data = filter(&body_fields(body), issue.fields());
    data.insert("puuid".to_owned(), json!(puuid));
    let patient = patient_of(conn, puuid).await?;
    let Ok(messages) = validate(&chains(issue, false, patient.is_some(), false), &data) else {
        return Ok(unreadable(&data));
    };
    let (Some(patient), true) = (patient, messages.is_empty()) else {
        return Ok(refused(Value::Object(messages)));
    };
    let pid = encounters::pid_of(conn, patient).await?.unwrap_or_default();
    let (now, _) = openemr_db::patients::now(conn).await?;
    let (id, uuid) =
        conditions::insert(conn, issue, pid, now, &field_values(issue, &data, false)).await?;
    Ok(processing(
        StatusCode::CREATED,
        json!([]),
        json!({ "id": id, "uuid": uuid.to_string() }),
        json!([]),
    ))
}

/// `PUT /api/patient/:puuid/medical_problem/:muuid` and `…/allergy/:auuid`
/// (`AP6.67`, `AP6.70`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn update(
    conn: &mut PgConnection,
    username: &str,
    issue: Issue,
    (puuid, muuid): (&str, &str),
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    let message = match issue {
        Issue::MedicalProblem => "Condition not found",
        Issue::Allergy => "Allergy not found",
    };
    let not_found = || refused(json!({ "uuid": message }));
    let mut data = filter(&body_fields(body), issue.fields());
    let Some(patient) = patient_of(conn, puuid).await? else {
        return Ok(not_found());
    };
    if data.is_empty() {
        return Ok(failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "count(): Argument #1 ($value) must be of type Countable|array, string given",
            0,
        ));
    }
    data.insert("uuid".to_owned(), json!(muuid));
    let problem = Uuid::parse_str(muuid).ok();
    let listed = match problem {
        Some(uuid) => conditions::exists(conn, uuid).await?,
        None => false,
    };
    let Ok(messages) = validate(&chains(issue, true, false, listed), &data) else {
        return Ok(unreadable(&data));
    };
    if !messages.is_empty() {
        return Ok(refused(Value::Object(messages)));
    }
    let Some(problem) = problem else {
        return Ok(not_found());
    };
    let pid = encounters::pid_of(conn, patient).await?;
    let owner = conditions::pid_of(conn, issue, problem).await?;
    let (Some(pid), true) = (pid, owner.is_some() && owner == pid) else {
        return Ok(not_found());
    };
    conditions::update(conn, issue, problem, pid, &field_values(issue, &data, true)).await?;
    let statuses = (StatusCode::OK, StatusCode::OK);
    first(conn, username, issue, problem, statuses).await
}

/// `DELETE /api/patient/:puuid/medical_problem/:muuid` and
/// `…/allergy/:auuid` (`AP6.68`, `AP6.70`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn delete(
    conn: &mut PgConnection,
    issue: Issue,
    puuid: &str,
    muuid: &str,
) -> Result<Response, openemr_db::Error> {
    let problem = match Uuid::parse_str(muuid) {
        Ok(uuid) if conditions::exists(conn, uuid).await? => Some(uuid),
        _ => None,
    };
    let patient = patient_of(conn, puuid).await?;
    let (Some(problem), Some(patient)) = (problem, patient) else {
        return Ok(refused(json!({ "UUID": ["invalid or nonexisting value"] })));
    };
    conditions::delete(conn, issue, patient, problem).await?;
    Ok(processing(
        StatusCode::OK,
        json!([]),
        json!({ "uuid": muuid }),
        json!([]),
    ))
}

#[cfg(test)]
mod tests {
    use super::{php_key, raw_uuid};
    use serde_json::{Value, json};

    #[test]
    fn binary_uuids_are_text_only_when_utf8() {
        let ascii = json!("41424344-4546-4748-494a-4b4c4d4e4f50");
        assert_eq!(raw_uuid(Some(&ascii)), Some(json!("ABCDEFGHIJKLMNOP")));
        let binary = json!("a3660afe-0f9c-4011-af89-e74044836099");
        assert_eq!(raw_uuid(Some(&binary)), None);
        assert_eq!(raw_uuid(Some(&Value::Null)), Some(Value::Null));
    }

    #[test]
    fn keys_are_integers_as_php_makes_them() {
        assert_eq!(php_key("44054006"), Ok(44_054_006));
        assert_eq!(php_key("0"), Ok(0));
        assert_eq!(php_key("-5"), Ok(-5));
        assert_eq!(php_key("05"), Err("05"));
        assert_eq!(php_key("-0"), Err("-0"));
        assert_eq!(php_key("H02.839"), Err("H02.839"));
        assert_eq!(php_key(""), Err(""));
    }
}
