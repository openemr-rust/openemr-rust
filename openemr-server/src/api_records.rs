//! The standard API's record routes: facilities and practitioners
//! (`spec/api`, `AP6.29`–`AP6.35`).

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use openemr_db::records::{self, Filter, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::api_validate::{Chain, Rule, body_fields, filter, mysql_number, php_string, validate};
use crate::authorize::form_encode;

/// The search fields `GET /api/facility` takes
/// (`FacilityRestController::WHITELISTED_FIELDS`, `AP6.31`).
pub const FACILITY_FIELDS: [&str; 17] = [
    "name",
    "phone",
    "fax",
    "street",
    "city",
    "state",
    "postal_code",
    "country_code",
    "federal_ein",
    "website",
    "email",
    "domain_identifier",
    "facility_npi",
    "facility_taxonomy",
    "facility_code",
    "billing_location",
    "accepts_assignment",
];

/// A service's answer (`RestControllerHelper::createProcessingResultResponse`,
/// `AP6.29`).
#[must_use]
pub fn processing(status: StatusCode, validation: Value, data: Value, links: Value) -> Response {
    (
        status,
        Json(Value::Object(Map::from_iter([
            ("validationErrors".to_owned(), validation),
            ("internalErrors".to_owned(), json!([])),
            ("data".to_owned(), data),
            ("links".to_owned(), links),
        ]))),
    )
        .into_response()
}

/// A service's answer when it has an internal error (`AP6.29`).
#[must_use]
pub fn internal_error(message: &str) -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({
            "validationErrors": [],
            "internalErrors": [message],
            "data": [],
            "links": [],
        })),
    )
        .into_response()
}

/// A query string's parameters as PHP reads them: decoded, a repeated name
/// keeping its first place and its last value (`AP6.30`).
#[must_use]
pub fn query_parameters(raw: Option<&str>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, value) in form_urlencoded::parse(raw.unwrap_or("").as_bytes()) {
        // PHP's names: `.` and space become `_`.
        let name = name.replace(['.', ' '], "_");
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = value.into_owned(),
            None => out.push((name, value.into_owned())),
        }
    }
    out
}

/// A collection's `links` (`QueryPagination::getLinks`, `AP6.30`).
#[must_use]
pub fn collection_links(site_address: &str, path: &str, parameters: &[(String, String)]) -> Value {
    let query: Vec<String> = parameters
        .iter()
        .filter(|(name, _)| name != "_limit" && name != "_offset")
        .map(|(name, value)| format!("{}={}", form_encode(name), form_encode(value)))
        .collect();
    json!({ "first": format!("{site_address}{path}?{}&_offset=0&_count=0", query.join("&")) })
}

/// Every number in `row` as a string, as MySQL's text protocol returns an
/// unbound query's values (`AP6.29`).
fn as_text(mut row: Map<String, Value>) -> Map<String, Value> {
    for value in row.values_mut() {
        if let Value::Number(n) = value {
            *value = Value::String(n.to_string());
        }
    }
    row
}

/// `GET /api/facility` (`AP6.31`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    site_address: &str,
    path: &str,
    raw_query: Option<&str>,
) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Facility).await?;
    let parameters = query_parameters(raw_query);
    let filter = search(&FACILITY_FIELDS, &parameters);
    let bound = !filter.equal.is_empty();
    let rows = records::rows(conn, Table::Facility, &filter).await?;
    let data: Vec<Value> = rows
        .into_iter()
        .map(|row| Value::Object(if bound { row } else { as_text(row) }))
        .collect();
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Array(data),
        collection_links(site_address, path, &parameters),
    ))
}

/// `GET /api/facility/:fuuid` (`AP6.32`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(conn: &mut PgConnection, fuuid: &str) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Facility).await?;
    let invalid = || {
        processing(
            StatusCode::BAD_REQUEST,
            json!({ "uuid": { "invalid or nonexisting value": format!("value {fuuid}") } }),
            json!([]),
            json!([]),
        )
    };
    let Ok(uuid) = uuid::Uuid::parse_str(fuuid) else {
        return Ok(invalid());
    };
    let filter = Filter {
        equal: Vec::new(),
        uuid: Some(uuid),
    };
    let Some(row) = records::rows(conn, Table::Facility, &filter)
        .await?
        .into_iter()
        .next()
    else {
        return Ok(invalid());
    };
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Object(row),
        json!([]),
    ))
}

/// The search fields `GET /api/practitioner` takes
/// (`PractitionerRestController::WHITELISTED_FIELDS`, `AP6.34`).
pub const PRACTITIONER_FIELDS: [&str; 29] = [
    "title",
    "fname",
    "lname",
    "mname",
    "federaltaxid",
    "federaldrugid",
    "upin",
    "facility_id",
    "facility",
    "npi",
    "email",
    "specialty",
    "billname",
    "url",
    "assistant",
    "organization",
    "valedictory",
    "street",
    "streetb",
    "city",
    "state",
    "zip",
    "phone",
    "fax",
    "phonew1",
    "phonecell",
    "notes",
    "state_license_number",
    "username",
];

/// The search filter for `fields` from the query's parameters.
fn search(fields: &[&'static str], parameters: &[(String, String)]) -> Filter {
    let mut filter = Filter::default();
    for field in fields {
        if let Some((_, value)) = parameters.iter().find(|(name, _)| name == field) {
            filter.equal.push((field, value.clone()));
        }
    }
    filter
}

/// `GET /api/practitioner` (`AP6.34`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn practitioners(
    conn: &mut PgConnection,
    site_address: &str,
    path: &str,
    raw_query: Option<&str>,
) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Users).await?;
    let parameters = query_parameters(raw_query);
    let filter = search(&PRACTITIONER_FIELDS, &parameters);
    let data: Vec<Value> = records::practitioners(conn, &filter)
        .await?
        .into_iter()
        .map(Value::Object)
        .collect();
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Array(data),
        collection_links(site_address, path, &parameters),
    ))
}

/// `GET /api/practitioner/:pruuid` (`AP6.35`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn practitioner(
    conn: &mut PgConnection,
    pruuid: &str,
) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Users).await?;
    let invalid = || {
        processing(
            StatusCode::BAD_REQUEST,
            json!({ "uuid": { "invalid or nonexisting value": format!(" value {pruuid}") } }),
            json!([]),
            json!([]),
        )
    };
    let Ok(uuid) = uuid::Uuid::parse_str(pruuid) else {
        return Ok(invalid());
    };
    if !records::uuid_exists(conn, Table::Users, uuid).await? {
        return Ok(invalid());
    }
    let filter = Filter {
        equal: Vec::new(),
        uuid: Some(uuid),
    };
    Ok(
        match records::practitioners(conn, &filter)
            .await?
            .into_iter()
            .next()
        {
            Some(row) => processing(StatusCode::OK, json!([]), Value::Object(row), json!([])),
            None => processing(StatusCode::NOT_FOUND, json!([]), json!([]), json!([])),
        },
    )
}

/// The search fields `GET /api/user` takes
/// (`UserRestController::WHITELISTED_FIELDS`, `AP6.36`).
pub const USER_FIELDS: [&str; 30] = [
    "id",
    "title",
    "fname",
    "lname",
    "mname",
    "federaltaxid",
    "federaldrugid",
    "upin",
    "facility_id",
    "facility",
    "npi",
    "email",
    "specialty",
    "billname",
    "url",
    "assistant",
    "organization",
    "valedictory",
    "street",
    "streetb",
    "city",
    "state",
    "zip",
    "phone",
    "fax",
    "phonew1",
    "phonecell",
    "notes",
    "state_license_number",
    "username",
];

/// The query's parameters with `site` set to `site`, as OpenEMR sets
/// `$_GET['site']` (in its place when given, else last; `AP6.36`).
#[must_use]
pub fn with_site(mut parameters: Vec<(String, String)>, site: &str) -> Vec<(String, String)> {
    match parameters.iter_mut().find(|(name, _)| name == "site") {
        Some(slot) => site.clone_into(&mut slot.1),
        None => parameters.push(("site".to_owned(), site.to_owned())),
    }
    parameters
}

/// `GET /api/user` (`AP6.36`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn users(
    conn: &mut PgConnection,
    site_address: &str,
    site: &str,
    path: &str,
    raw_query: Option<&str>,
) -> Result<Response, openemr_db::Error> {
    let parameters = query_parameters(raw_query);
    let filter = search(&USER_FIELDS, &parameters);
    let bound = !filter.equal.is_empty();
    let data: Vec<Value> = records::users(conn, &filter)
        .await?
        .into_iter()
        .map(|row| Value::Object(if bound { row } else { as_text(row) }))
        .collect();
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Array(data),
        collection_links(site_address, path, &with_site(parameters, site)),
    ))
}

/// `GET /api/user/:uuid` (`AP6.37`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn user(conn: &mut PgConnection, uuid: &str) -> Result<Response, openemr_db::Error> {
    let Ok(parsed) = uuid::Uuid::parse_str(uuid) else {
        return Ok(crate::api::failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("Invalid UUID string: {uuid}"),
            0,
        ));
    };
    let filter = Filter {
        equal: Vec::new(),
        uuid: Some(parsed),
    };
    Ok(
        match records::rows(conn, Table::Users, &filter)
            .await?
            .into_iter()
            .next()
        {
            Some(row) => processing(StatusCode::OK, json!([]), Value::Object(row), json!([])),
            None => processing(StatusCode::NOT_FOUND, json!([]), json!([]), json!([])),
        },
    )
}

/// `FacilityValidator`'s insert checks, in its order (`AP6.38`).
fn facility_chains() -> Vec<Chain> {
    use Rule::{Email, LengthBetween, Numeric, Url};
    vec![
        Chain::required("name", vec![LengthBetween(2, 255)]),
        Chain::required("facility_npi", vec![Numeric, LengthBetween(10, 15)]),
        Chain::optional("domain_identifier", vec![Numeric, LengthBetween(2, 60)]),
        Chain::optional("phone", vec![LengthBetween(3, 30)]),
        Chain::optional("city", vec![LengthBetween(2, 255)]),
        Chain::optional("state", vec![LengthBetween(2, 50)]),
        Chain::optional("street", vec![LengthBetween(2, 255)]),
        Chain::optional("postal_code", vec![LengthBetween(2, 11)]),
        Chain::optional("email", vec![Email]),
        Chain::optional("fax", vec![LengthBetween(3, 30)]),
        Chain::optional("country_code", vec![LengthBetween(2, 30)]),
        Chain::optional("federal_ein", vec![LengthBetween(2, 15)]),
        Chain::optional("website", vec![Url]),
        Chain::optional("color", vec![LengthBetween(4, 7)]),
        Chain::optional("service_location", vec![Numeric]),
        Chain::optional("billing_location", vec![Numeric]),
        Chain::optional("accepts_assignment", vec![Numeric]),
        Chain::optional("pos_code", vec![Numeric]),
        Chain::optional("attn", vec![LengthBetween(2, 65)]),
        Chain::optional("tax_id_type", vec![LengthBetween(2, 31)]),
        Chain::optional("primary_business_entity", vec![Numeric]),
        Chain::optional("facility_code", vec![LengthBetween(2, 31)]),
        Chain::optional("facility_taxonomy", vec![LengthBetween(2, 15)]),
        Chain::optional("iban", vec![LengthBetween(2, 34)]),
    ]
}

/// A refusal of the body's fields: `400` with the messages (`AP6.29`).
fn refused(messages: Value) -> Response {
    processing(StatusCode::BAD_REQUEST, messages, json!([]), json!([]))
}

/// A value as `buildInsertColumns` and `buildUpdateColumns` store it:
/// PHP's text, `"YYYY-MM-DD"` and `"MM/DD/YYYY"` (and `true`, which PHP
/// finds equal to them) made empty; `None` for null and `false`.
fn column_text(value: &Value) -> Option<String> {
    match value {
        Value::Null | Value::Bool(false) => None,
        Value::Bool(true) => Some(String::new()),
        Value::String(s) if s == "YYYY-MM-DD" || s == "MM/DD/YYYY" => Some(String::new()),
        other => Some(php_string(other).unwrap_or_default()),
    }
}

/// The whitelisted field named `name`, as the constant `allowed` holds it.
fn allowed_field(allowed: &[&'static str], name: &str) -> Option<&'static str> {
    allowed.iter().copied().find(|f| *f == name)
}

/// What a create or update came to.
pub(crate) enum Recorded {
    /// Refused, with the validation messages.
    Refused(Value),
    /// A check that could not run.
    Broken,
    /// Inserted: the row's id and uuid.
    Created(i64, uuid::Uuid),
    /// Updated.
    Updated,
}

impl Recorded {
    /// The standard API's answer to a refusal or failure; `None` otherwise.
    fn refusal(self) -> Option<Response> {
        match self {
            Recorded::Refused(messages) => Some(refused(messages)),
            Recorded::Broken => Some(crate::api::server_error()),
            Recorded::Created(..) | Recorded::Updated => None,
        }
    }
}

/// A create (`AP6.38`, `AP6.39`): the body's `allowed` fields checked by
/// `chains`, then inserted into `table`.
async fn create_rows(
    conn: &mut PgConnection,
    table: Table,
    allowed: &[&'static str],
    chains: &[Chain],
    fields: &Map<String, Value>,
) -> Result<Recorded, openemr_db::Error> {
    let Ok(messages) = validate(chains, fields) else {
        return Ok(Recorded::Broken);
    };
    if !messages.is_empty() {
        return Ok(Recorded::Refused(Value::Object(messages)));
    }
    let values: Vec<(&'static str, Option<String>)> = fields
        .iter()
        .filter_map(|(name, value)| {
            let text = match value {
                Value::String(s) if s == "NULL" => String::new(),
                other => column_text(other).unwrap_or_default(),
            };
            allowed_field(allowed, name).map(|field| (field, Some(text)))
        })
        .collect();
    let (id, uuid) = records::insert(conn, table, &values).await?;
    Ok(Recorded::Created(id, uuid))
}

async fn create_record(
    conn: &mut PgConnection,
    table: Table,
    allowed: &[&'static str],
    chains: &[Chain],
    fields: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    Ok(
        match create_rows(conn, table, allowed, chains, fields).await? {
            Recorded::Created(id, uuid) => processing(
                StatusCode::CREATED,
                json!([]),
                json!({ "id": id, "uuid": uuid.to_string() }),
                json!([]),
            ),
            other => other.refusal().unwrap_or_else(crate::api::server_error),
        },
    )
}

/// An update (`AP6.40`): the body's `allowed` fields checked by `chains`,
/// none required, and the path's uuid (named `uuid_name`), then set on
/// the row of `table`.
async fn update_rows(
    conn: &mut PgConnection,
    table: Table,
    (allowed, chains): (&[&'static str], Vec<Chain>),
    (uuid_name, given): (&'static str, &str),
    mut fields: Map<String, Value>,
) -> Result<Recorded, openemr_db::Error> {
    if fields.is_empty() {
        return Ok(Recorded::Refused(json!("Invalid Data")));
    }
    let parsed = uuid::Uuid::parse_str(given).ok();
    let exists = match parsed {
        Some(uuid) => records::uuid_exists(conn, table, uuid).await?,
        None => false,
    };
    let values: Vec<(&'static str, String)> = fields
        .iter()
        .filter_map(|(name, value)| Some((allowed_field(allowed, name)?, column_text(value)?)))
        .collect();
    fields.insert("uuid".to_owned(), json!(given));
    let mut chains: Vec<Chain> = chains
        .into_iter()
        .map(|chain| Chain {
            required: false,
            ..chain
        })
        .collect();
    chains.push(Chain {
        key: "uuid",
        name: Some(uuid_name),
        required: true,
        allow_empty: false,
        rules: vec![Rule::Callback(exists), Rule::Uuid],
    });
    let Ok(messages) = validate(&chains, &fields) else {
        return Ok(Recorded::Broken);
    };
    if !messages.is_empty() {
        return Ok(Recorded::Refused(Value::Object(messages)));
    }
    let Some(uuid) = parsed else {
        return Ok(Recorded::Refused(json!([])));
    };
    records::update_by_uuid(conn, table, &values, uuid).await?;
    Ok(Recorded::Updated)
}

/// [`update_rows`]; `None` when it was set, for the caller to answer the
/// row.
async fn update_record(
    conn: &mut PgConnection,
    table: Table,
    checks: (&[&'static str], Vec<Chain>),
    target: (&'static str, &str),
    fields: Map<String, Value>,
) -> Result<Option<Response>, openemr_db::Error> {
    Ok(update_rows(conn, table, checks, target, fields)
        .await?
        .refusal())
}

/// `POST /api/facility` (`AP6.38`, `AP6.39`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn create_facility(
    conn: &mut PgConnection,
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Facility).await?;
    let fields = filter(&body_fields(body), &FACILITY_FIELDS);
    create_record(
        conn,
        Table::Facility,
        &FACILITY_FIELDS,
        &facility_chains(),
        &fields,
    )
    .await
}

/// `FacilityService::insert` of `fields` (`AP6.38`, `AP6.39`), for FHIR.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn insert_facility(
    conn: &mut PgConnection,
    fields: &Map<String, Value>,
) -> Result<Recorded, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Facility).await?;
    let fields = filter(fields, &FACILITY_FIELDS);
    create_rows(
        conn,
        Table::Facility,
        &FACILITY_FIELDS,
        &facility_chains(),
        &fields,
    )
    .await
}

/// `FacilityService::update` of `fields` (`AP6.38`, `AP6.40`), for FHIR.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn change_facility(
    conn: &mut PgConnection,
    fuuid: &str,
    fields: &Map<String, Value>,
) -> Result<Recorded, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Facility).await?;
    let fields = filter(fields, &FACILITY_FIELDS);
    let chains = (&FACILITY_FIELDS[..], facility_chains());
    update_rows(
        conn,
        Table::Facility,
        chains,
        ("Facility UUID", fuuid),
        fields,
    )
    .await
}

/// Whether `uuid` names a facility.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn is_facility(
    conn: &mut PgConnection,
    uuid: uuid::Uuid,
) -> Result<bool, openemr_db::Error> {
    records::uuid_exists(conn, Table::Facility, uuid).await
}

/// `PUT /api/facility/:fuuid` (`AP6.38`, `AP6.40`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn update_facility(
    conn: &mut PgConnection,
    fuuid: &str,
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Facility).await?;
    let fields = filter(&body_fields(body), &FACILITY_FIELDS);
    let chains = (&FACILITY_FIELDS[..], facility_chains());
    match update_record(
        conn,
        Table::Facility,
        chains,
        ("Facility UUID", fuuid),
        fields,
    )
    .await?
    {
        Some(refusal) => Ok(refusal),
        None => one(conn, fuuid).await,
    }
}

/// `PractitionerValidator`'s insert checks, in its order (`AP6.41`);
/// `facility` is whether `facility_id` names a facility.
fn practitioner_chains(facility: bool) -> Vec<Chain> {
    use Rule::{Callback, Email, LengthBetween, Numeric};
    vec![
        Chain::required("fname", vec![LengthBetween(2, 255)]).named("First Name"),
        Chain::required("lname", vec![LengthBetween(2, 255)]).named("Last Name"),
        Chain::required("npi", vec![Numeric, LengthBetween(10, 15)]).named("NPI"),
        Chain::optional("facility_id", vec![Numeric, Callback(facility)]).named("Facility Id"),
        Chain::optional("email", vec![Email]).named("Email"),
    ]
}

/// Whether the body's `facility_id` names a facility, as MySQL compares
/// `id = '<text>'`: by the number its text begins with (`AP6.41`).
async fn facility_named(
    conn: &mut PgConnection,
    fields: &Map<String, Value>,
) -> Result<bool, openemr_db::Error> {
    let Some(text) = fields.get("facility_id").and_then(php_string) else {
        return Ok(false);
    };
    let number = mysql_number(&text);
    if number.fract() != 0.0 || number < 1.0 || number > f64::from(i32::MAX) {
        return Ok(false);
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "whole, and within i32 as checked above"
    )]
    let id = number as i64;
    records::id_exists(conn, Table::Facility, id).await
}

/// Why the body's `username` is refused (`AP6.41`): a new user's, when
/// another user has it; an existing user's (`pruuid`), when it is not the
/// one they have. The name is how sign-in, tokens and the ACL find a user,
/// so changing it here would give one user's rights to another.
async fn username_refused(
    conn: &mut PgConnection,
    pruuid: Option<&str>,
    fields: &Map<String, Value>,
) -> Result<Option<Recorded>, openemr_db::Error> {
    let Some(name) = fields.get("username").and_then(column_text) else {
        return Ok(None);
    };
    let allowed = match pruuid {
        None => name.is_empty() || !records::username_taken(conn, &name).await?,
        Some(pruuid) => match uuid::Uuid::parse_str(pruuid) {
            Ok(uuid) => records::username_of(conn, uuid)
                .await?
                .is_none_or(|stored| stored.unwrap_or_default() == name),
            // The uuid's own check answers.
            Err(_) => true,
        },
    };
    Ok((!allowed).then(|| {
        Recorded::Refused(json!({
            "username": {"Callback::INVALID_VALUE": "Username is invalid"}
        }))
    }))
}

/// `POST /api/practitioner` (`AP6.41`, `AP6.42`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn create_practitioner(
    conn: &mut PgConnection,
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Users).await?;
    let fields = filter(&body_fields(body), &PRACTITIONER_FIELDS);
    if let Some(taken) = username_refused(conn, None, &fields).await? {
        return Ok(taken.refusal().unwrap_or_else(crate::api::server_error));
    }
    let chains = practitioner_chains(facility_named(conn, &fields).await?);
    create_record(conn, Table::Users, &PRACTITIONER_FIELDS, &chains, &fields).await
}

/// `PractitionerService::insert` of `fields` (`AP6.41`, `AP6.42`), for FHIR.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn insert_practitioner(
    conn: &mut PgConnection,
    fields: &Map<String, Value>,
) -> Result<Recorded, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Users).await?;
    let fields = filter(fields, &PRACTITIONER_FIELDS);
    if let Some(taken) = username_refused(conn, None, &fields).await? {
        return Ok(taken);
    }
    let chains = practitioner_chains(facility_named(conn, &fields).await?);
    create_rows(conn, Table::Users, &PRACTITIONER_FIELDS, &chains, &fields).await
}

/// `PractitionerService::update` of `fields` (`AP6.41`, `AP6.43`), for FHIR.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn change_practitioner(
    conn: &mut PgConnection,
    pruuid: &str,
    fields: &Map<String, Value>,
) -> Result<Recorded, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Users).await?;
    let fields = filter(fields, &PRACTITIONER_FIELDS);
    if let Some(changed) = username_refused(conn, Some(pruuid), &fields).await? {
        return Ok(changed);
    }
    let chains = (
        &PRACTITIONER_FIELDS[..],
        practitioner_chains(facility_named(conn, &fields).await?),
    );
    update_rows(
        conn,
        Table::Users,
        chains,
        ("Practitioner UUID", pruuid),
        fields,
    )
    .await
}

/// `PUT /api/practitioner/:pruuid` (`AP6.41`, `AP6.43`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn update_practitioner(
    conn: &mut PgConnection,
    pruuid: &str,
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Users).await?;
    let fields = filter(&body_fields(body), &PRACTITIONER_FIELDS);
    if let Some(changed) = username_refused(conn, Some(pruuid), &fields).await? {
        return Ok(changed.refusal().unwrap_or_else(crate::api::server_error));
    }
    let chains = (
        &PRACTITIONER_FIELDS[..],
        practitioner_chains(facility_named(conn, &fields).await?),
    );
    match update_record(
        conn,
        Table::Users,
        chains,
        ("Practitioner UUID", pruuid),
        fields,
    )
    .await?
    {
        Some(refusal) => Ok(refusal),
        None => practitioner(conn, pruuid).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_parameters_are_read_as_php_reads_them() {
        let read = query_parameters(Some("name=a+b&city=x&name=c%20d&empty="));
        assert_eq!(
            read,
            vec![
                ("name".to_owned(), "c d".to_owned()),
                ("city".to_owned(), "x".to_owned()),
                ("empty".to_owned(), String::new()),
            ]
        );
        assert_eq!(query_parameters(None), Vec::new());
    }

    #[test]
    fn links_drop_limit_and_offset_and_keep_count() {
        let parameters = query_parameters(Some("name=Your Clinic&_count=5&_offset=1&_limit=1"));
        assert_eq!(
            collection_links(
                "https://emr.example",
                "/apis/default/api/facility",
                &parameters
            ),
            json!({"first": "https://emr.example/apis/default/api/facility?name=Your+Clinic&_count=5&_offset=0&_count=0"})
        );
        assert_eq!(
            collection_links("", "/apis/default/api/facility", &[]),
            json!({"first": "/apis/default/api/facility?&_offset=0&_count=0"})
        );
    }

    #[test]
    fn site_is_set_in_place_or_last() {
        let given = query_parameters(Some("site=x&fname=a"));
        assert_eq!(
            with_site(given, "default"),
            vec![
                ("site".to_owned(), "default".to_owned()),
                ("fname".to_owned(), "a".to_owned())
            ]
        );
        assert_eq!(
            with_site(query_parameters(Some("fname=a")), "default"),
            vec![
                ("fname".to_owned(), "a".to_owned()),
                ("site".to_owned(), "default".to_owned())
            ]
        );
    }

    #[test]
    fn an_unbound_query_answers_text() {
        let row = as_text(
            json!({"id": 3, "name": "a", "website": null})
                .as_object()
                .cloned()
                .unwrap_or_default(),
        );
        assert_eq!(
            Value::Object(row),
            json!({"id": "3", "name": "a", "website": null})
        );
    }
}
