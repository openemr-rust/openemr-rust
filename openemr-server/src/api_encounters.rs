//! The standard API's encounter routes (`AP6.50`–`AP6.55`), as
//! OpenEMR's `EncounterRestController` answers them
//! (`src/RestControllers/EncounterRestController.php`).

use axum::http::StatusCode;
use axum::response::Response;
use openemr_core::access::Wanted;
use openemr_db::access;
use openemr_db::encounters;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::{failure, server_error};
use crate::api_patients::paged_links;
use crate::api_patients::{column_values, empty_text};
use crate::api_records::{processing, query_parameters, with_site};
use crate::api_sensitivity::Sight;
use crate::api_validate::{Chain, Rule, body_fields, php_string, validate};

/// The patient `puuid` when it names one, else `EncounterValidator::validateId`'s
/// answer.
async fn patient(
    conn: &mut PgConnection,
    puuid: &str,
) -> Result<Result<Uuid, Response>, openemr_db::Error> {
    if let Ok(uuid) = Uuid::parse_str(puuid)
        && encounters::patient_exists(conn, uuid).await?
    {
        return Ok(Ok(uuid));
    }
    Ok(Err(processing(
        StatusCode::BAD_REQUEST,
        json!({ "uuid": { "invalid or nonexisting value": format!("value {puuid}") } }),
        json!([]),
        json!([]),
    )))
}

/// The answer for no encounter: 404, as `getAll` and `getOne` give it.
fn none() -> Response {
    processing(StatusCode::NOT_FOUND, json!([]), json!([]), json!([]))
}

/// `GET /api/patient/:puuid/encounter` (`AP6.50`): `base` is the site
/// address and the request's path. Visits the user may not see are left out
/// (`AP6.138`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    username: &str,
    (base, site, raw_query): (&str, &str, Option<&str>),
    puuid: &str,
) -> Result<Response, openemr_db::Error> {
    let uuid = match patient(conn, puuid).await? {
        Ok(uuid) => uuid,
        Err(answer) => return Ok(answer),
    };
    let rows = encounters::of_patient(conn, uuid, None).await?;
    let rows = Sight::of(username).seen(conn, rows, "euuid").await?;
    if rows.is_empty() {
        return Ok(none());
    }
    let parameters = with_site(query_parameters(raw_query), site);
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Array(rows.into_iter().map(Value::Object).collect()),
        paged_links(base, &parameters, (0, 0, false)),
    ))
}

/// `GET /api/patient/:puuid/encounter/:euuid` (`AP6.51`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(
    conn: &mut PgConnection,
    username: &str,
    puuid: &str,
    euuid: &str,
) -> Result<Response, openemr_db::Error> {
    let Ok(encounter) = Uuid::parse_str(euuid) else {
        return Ok(failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "UUID columns must be a valid UUID string",
            0,
        ));
    };
    let uuid = match patient(conn, puuid).await? {
        Ok(uuid) => uuid,
        Err(answer) => return Ok(answer),
    };
    let rows = encounters::of_patient(conn, uuid, Some(encounter)).await?;
    let rows = Sight::of(username).seen(conn, rows, "euuid").await?;
    Ok(match rows.into_iter().next() {
        Some(row) => processing(StatusCode::OK, json!([]), Value::Object(row), json!([])),
        None => none(),
    })
}

/// PHP's `filter_var($value, FILTER_VALIDATE_INT)`.
fn filter_int(value: &Value) -> Option<i64> {
    let text = match value {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                return Some(i);
            }
            let f = n.as_f64()?;
            #[allow(
                clippy::cast_possible_truncation,
                reason = "whole and within i64, as checked"
            )]
            return (f.fract() == 0.0 && f.abs() < 9.2e18).then_some(f as i64);
        }
        Value::String(s) => s.clone(),
        Value::Bool(true) => "1".to_owned(),
        _ => return None,
    };
    let trimmed = text.trim_matches([' ', '\t', '\n', '\r', '\u{b}', '\0']);
    let digits = trimmed.strip_prefix(['-', '+']).unwrap_or(trimmed);
    if digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
    {
        return None;
    }
    trimmed.parse().ok()
}

/// PHP's `empty` of a request value.
fn php_empty(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null | Value::Bool(false)) => true,
        Some(Value::String(s)) => empty_text(s),
        Some(Value::Number(n)) => n.as_f64() == Some(0.0),
        Some(Value::Array(a)) => a.is_empty(),
        Some(Value::Object(o)) => o.is_empty(),
        Some(Value::Bool(true)) => false,
    }
}

/// `UserTaxonomyService::normalize`: upper case, trimmed, and shaped as a
/// taxonomy code.
fn taxonomy_code(raw: &str) -> Option<String> {
    let code = raw.trim().to_uppercase();
    let b = code.as_bytes();
    (b.len() == 10
        && b[..3].iter().all(u8::is_ascii_digit)
        && b[3..9]
            .iter()
            .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        && b[9] == b'X')
        .then_some(code)
}

/// `resolveEncounterTaxonomy` (`AP6.53`): the chosen code when it is one of
/// the provider's additional codes and not the primary, else `""`.
async fn taxonomy(
    conn: &mut PgConnection,
    provider: Option<i64>,
    chosen: Option<&Value>,
) -> Result<String, openemr_db::Error> {
    let (Some(provider), Some(Value::String(chosen))) = (provider, chosen) else {
        return Ok(String::new());
    };
    let Some(code) = taxonomy_code(chosen) else {
        return Ok(String::new());
    };
    let (primary, extras) = encounters::taxonomies(conn, provider).await?;
    if taxonomy_code(&primary).as_deref() == Some(code.as_str()) || !extras.contains(&code) {
        return Ok(String::new());
    }
    Ok(code)
}

/// The patient `puuid` when it is a uuid naming one.
async fn patient_uuid(
    conn: &mut PgConnection,
    puuid: &str,
) -> Result<Option<Uuid>, openemr_db::Error> {
    Ok(match Uuid::parse_str(puuid) {
        Ok(uuid) if encounters::patient_exists(conn, uuid).await? => Some(uuid),
        _ => None,
    })
}

/// Whether `data`'s `class_code` is an `_ActEncounterCode`.
async fn class_ok(
    conn: &mut PgConnection,
    data: &Map<String, Value>,
) -> Result<bool, openemr_db::Error> {
    match data.get("class_code").and_then(php_string) {
        Some(code) => encounters::class_listed(conn, &code).await,
        None => Ok(false),
    }
}

/// A `400` with `messages`.
fn invalid(messages: Map<String, Value>) -> Response {
    processing(
        StatusCode::BAD_REQUEST,
        Value::Object(messages),
        json!([]),
        json!([]),
    )
}

/// `POST /api/patient/:puuid/encounter` (`AP6.53`, `AP6.54`), by the
/// user `username`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn create(
    conn: &mut PgConnection,
    username: &str,
    puuid: &str,
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    Ok(
        match stored_new(conn, username, puuid, body_fields(body)).await? {
            Written::Row(row) => processing(
                StatusCode::CREATED,
                json!([]),
                Value::Object(row),
                json!([]),
            ),
            Written::Refused(messages) => invalid(messages),
            Written::Missing | Written::Failed => server_error(),
        },
    )
}

/// What a write of an encounter came to.
pub(crate) enum Written {
    /// The encounter as `getEncounter` reads it.
    Row(Map<String, Value>),
    /// The validator's messages.
    Refused(Map<String, Value>),
    /// Written, but not found for the patient after.
    Missing,
    /// What OpenEMR answers `500`.
    Failed,
}

/// `EncounterService::insertEncounter` of `data` for the patient `puuid`,
/// by the user `username` (`AP6.53`, `AP6.54`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn stored_new(
    conn: &mut PgConnection,
    username: &str,
    puuid: &str,
    mut data: Map<String, Value>,
) -> Result<Written, openemr_db::Error> {
    use Rule::{Callback, Uuid as IsUuid};
    let patient = patient_uuid(conn, puuid).await?;
    let chains = [
        Chain::required("pc_catid", vec![]),
        Chain::required("class_code", vec![Callback(class_ok(conn, &data).await?)]),
        Chain::required("puuid", vec![Callback(patient.is_some()), IsUuid]).named("Patient UUID"),
    ];
    let mut fields = data.clone();
    fields.insert("puuid".to_owned(), json!(puuid));
    let Ok(messages) = validate(&chains, &fields) else {
        return Ok(Written::Failed);
    };
    let (Some(patient), true) = (patient, messages.is_empty()) else {
        return Ok(Written::Refused(messages));
    };
    let number = encounters::next_number(conn).await?;
    data.insert("encounter".to_owned(), json!(number));
    data.remove("uuid");
    if php_empty(data.get("date")) {
        let (_, today) = openemr_db::patients::now(conn).await?;
        data.insert("date".to_owned(), json!(today));
    }
    let pid = encounters::pid_of(conn, patient).await?.unwrap_or_default();
    data.insert("pid".to_owned(), json!(pid));
    if data.contains_key("provider_taxonomy") {
        let provider = data.get("provider_id").and_then(filter_int);
        let code = taxonomy(conn, provider, data.get("provider_taxonomy")).await?;
        data.insert("provider_taxonomy".to_owned(), json!(code));
    }
    let columns = encounters::column_names(conn).await?;
    let Some(values) = column_values(&data, &columns, false) else {
        return Ok(Written::Failed);
    };
    let form = encounters::EncounterForm {
        date: data.get("date").and_then(php_string),
        encounter: number,
        pid,
        user: username.to_owned(),
        group: encounters::group_of(conn, username).await?,
        authorized: data.get("provider_id").and_then(php_string),
    };
    let euuid = encounters::insert(conn, &values, &form).await?;
    let Some(mut row) = encounters::of_patient(conn, patient, Some(euuid))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(Written::Failed);
    };
    row.insert("encounter".to_owned(), json!(number));
    Ok(Written::Row(row))
}

/// `EncounterValidator`'s update checks, in its order (`AP6.55`).
async fn update_chains(
    conn: &mut PgConnection,
    data: &Map<String, Value>,
    patient: bool,
    encounter: bool,
) -> Result<Vec<Chain>, openemr_db::Error> {
    use Rule::{Callback, IsString, Uuid as IsUuid};
    let user = match data.get("user").and_then(php_string) {
        Some(name) => encounters::username_known(conn, &name).await?,
        None => false,
    };
    Ok(vec![
        Chain {
            required: false,
            ..Chain::required("pc_catid", vec![])
        },
        Chain::optional("class_code", vec![Callback(class_ok(conn, data).await?)]),
        Chain::required("puuid", vec![Callback(patient), IsUuid]).named("Patient UUID"),
        Chain::required("euuid", vec![Callback(encounter), IsUuid]).named("Encounter UUID"),
        Chain::required("user", vec![Callback(user), IsString]).named("Encounter Author"),
        Chain::required("group", vec![IsString]).named("Encounter Provider Group"),
    ])
}

/// `PUT /api/patient/:puuid/encounter/:euuid` (`AP6.55`), by the user
/// `username`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn update(
    conn: &mut PgConnection,
    username: &str,
    ids: (&str, &str),
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    Ok(
        match stored_change(conn, username, ids, body_fields(body)).await? {
            Written::Row(row) => {
                processing(StatusCode::OK, json!([]), Value::Object(row), json!([]))
            }
            Written::Missing => processing(StatusCode::OK, json!([]), json!([]), json!([])),
            Written::Refused(messages) => invalid(messages),
            Written::Failed => server_error(),
        },
    )
}

/// `EncounterService::updateEncounter` of `data` for the patient `puuid`
/// and encounter `euuid`, by the user `username` (`AP6.55`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn stored_change(
    conn: &mut PgConnection,
    username: &str,
    (puuid, euuid): (&str, &str),
    mut data: Map<String, Value>,
) -> Result<Written, openemr_db::Error> {
    let patient = patient_uuid(conn, puuid).await?;
    let found = match Uuid::parse_str(euuid) {
        Ok(uuid) => encounters::number_of(conn, uuid)
            .await?
            .and_then(|(number, sensitivity)| number.map(|n| (uuid, n, sensitivity))),
        Err(_) => None,
    };
    let chains = update_chains(conn, &data, patient.is_some(), found.is_some()).await?;
    let mut fields = data.clone();
    fields.insert("puuid".to_owned(), json!(puuid));
    fields.insert("euuid".to_owned(), json!(euuid));
    let Ok(messages) = validate(&chains, &fields) else {
        return Ok(Written::Failed);
    };
    let (Some(patient), Some((euuid, number, sensitivity)), true) =
        (patient, found, messages.is_empty())
    else {
        return Ok(Written::Refused(messages));
    };
    let pid = encounters::pid_of(conn, patient).await?.unwrap_or_default();
    let facility = match data.get("facility_id") {
        Some(id) if !php_empty(Some(id)) => match php_string(id) {
            Some(id) => encounters::facility_name(conn, &id).await?,
            None => None,
        },
        _ => None,
    };
    if let Some(sensitivity) = sensitivity.filter(|s| !empty_text(s))
        && !access::check(conn, username, "sensitivities", &sensitivity, Wanted::Any).await?
    {
        return Ok(Written::Failed);
    }
    if !access::check(conn, username, "encounters", "date_a", Wanted::Any).await? {
        data.remove("date");
    }
    data.insert(
        "facility".to_owned(),
        facility.map_or(Value::Null, Value::String),
    );
    settle_taxonomy(conn, &mut data, number, pid).await?;
    // The number names the visit in its forms, notes and charges.
    data.remove("encounter");
    let columns = encounters::column_names(conn).await?;
    let Some(values) = column_values(&data, &columns, true) else {
        return Ok(Written::Failed);
    };
    encounters::update(conn, &values, number, pid).await?;
    Ok(encounters::of_patient(conn, patient, Some(euuid))
        .await?
        .into_iter()
        .next()
        .map_or(Written::Missing, Written::Row))
}

/// `updateEncounter`'s taxonomy: a given one resolved against the provider
/// (given, else stored); without one, a changed provider clears it.
async fn settle_taxonomy(
    conn: &mut PgConnection,
    data: &mut Map<String, Value>,
    number: i64,
    pid: i64,
) -> Result<(), openemr_db::Error> {
    let given = data.get("provider_id").filter(|v| !v.is_null()).cloned();
    if data.contains_key("provider_taxonomy") {
        let provider = match &given {
            Some(value) => filter_int(value),
            None => encounters::provider_of(conn, number, pid).await?,
        };
        let code = taxonomy(conn, provider, data.get("provider_taxonomy")).await?;
        data.insert("provider_taxonomy".to_owned(), json!(code));
    } else if let Some(value) = given {
        let stored = encounters::provider_of(conn, number, pid).await?;
        if stored != filter_int(&value) {
            data.insert("provider_taxonomy".to_owned(), json!(""));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{filter_int, php_empty, taxonomy_code};
    use serde_json::json;

    #[test]
    fn integers_are_read_as_filter_var_reads_them() {
        assert_eq!(filter_int(&json!(9601)), Some(9601));
        assert_eq!(filter_int(&json!("9601")), Some(9601));
        assert_eq!(filter_int(&json!(" 9601\n")), Some(9601));
        assert_eq!(filter_int(&json!("-3")), Some(-3));
        assert_eq!(filter_int(&json!(9601.0)), Some(9601));
        assert_eq!(filter_int(&json!(true)), Some(1));
        for no in [
            json!("007"),
            json!("9a"),
            json!(""),
            json!(1.5),
            json!(null),
            json!(false),
        ] {
            assert_eq!(filter_int(&no), None, "{no}");
        }
    }

    #[test]
    fn empty_is_php_empty() {
        assert!(php_empty(None));
        for yes in [
            json!(null),
            json!(""),
            json!("0"),
            json!(0),
            json!(false),
            json!([]),
        ] {
            assert!(php_empty(Some(&yes)), "{yes}");
        }
        assert!(!php_empty(Some(&json!("2025-01-01"))));
    }

    #[test]
    fn taxonomy_codes_are_normalized() {
        assert_eq!(taxonomy_code(" 207q00000x "), Some("207Q00000X".to_owned()));
        assert_eq!(taxonomy_code("207Q00000"), None);
        assert_eq!(taxonomy_code("A07Q00000X"), None);
    }
}
