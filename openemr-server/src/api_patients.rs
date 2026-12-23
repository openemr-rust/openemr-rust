//! The standard API's patient reads (`spec/api` `AP6.44`–`AP6.46`).

use axum::http::StatusCode;
use axum::response::Response;
use openemr_db::login::global;
use openemr_db::patients::{self, Match, Search};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::api::{failure, server_error};
use crate::api_records::{processing, query_parameters};
use crate::api_validate::{
    Chain, Rule, body_fields, is_email_unicode, mysql_number, php_string, validate,
};
use crate::authorize::form_encode;

/// The search parameters `GET /api/patient` takes, the column each names,
/// and how it compares (`PatientRestController::SUPPORTED_SEARCH_FIELDS`,
/// `PatientService::getAll`). `postal_contact` names no column and is left
/// out (`AP6.44`).
const SEARCH_FIELDS: [(&str, &str, Match); 14] = [
    ("fname", "fname", Match::Contains),
    ("lname", "lname", Match::Contains),
    ("ss", "ss", Match::Exact),
    ("street", "street", Match::Contains),
    ("postal_code", "postal_code", Match::Contains),
    ("city", "city", Match::Contains),
    ("state", "state", Match::Contains),
    ("phone_home", "phone_home", Match::Exact),
    ("phone_biz", "phone_biz", Match::Exact),
    ("phone_cell", "phone_cell", Match::Exact),
    ("sex", "sex", Match::Exact),
    ("country_code", "country_code", Match::Exact),
    ("email", "email", Match::Exact),
    ("DOB", "dob", Match::Exact),
];

/// The sort fields and their columns (`PatientService::ALLOWED_SORT_COLUMNS`).
const SORT_FIELDS: [(&str, &str); 22] = [
    ("id", "id"),
    ("pid", "pid"),
    ("pubpid", "pubpid"),
    ("title", "title"),
    ("fname", "fname"),
    ("lname", "lname"),
    ("mname", "mname"),
    ("DOB", "dob"),
    ("sex", "sex"),
    ("street", "street"),
    ("city", "city"),
    ("state", "state"),
    ("postal_code", "postal_code"),
    ("country_code", "country_code"),
    ("phone_home", "phone_home"),
    ("phone_cell", "phone_cell"),
    ("phone_biz", "phone_biz"),
    ("email", "email"),
    ("status", "status"),
    ("date", "date"),
    ("regdate", "regdate"),
    ("last_updated", "last_updated"),
];

/// The most patients one page holds (`QueryPagination::MAX_LIMIT`).
const MAX_LIMIT: i64 = 200;

/// PHP's `intval` of text: the number it begins with, toward zero.
#[must_use]
pub fn php_intval(text: &str) -> i64 {
    let number = mysql_number(text).trunc();
    if number >= 9.223_372_036_854_775e18 {
        i64::MAX
    } else if number <= -9.223_372_036_854_775e18 {
        i64::MIN
    } else {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "whole and within i64, as checked"
        )]
        let whole = number as i64;
        whole
    }
}

/// The search, sort, and page of `parameters`
/// (`SearchQueryConfig::createConfigFromQueryParams`), or the message of
/// OpenEMR's refusal of the page.
///
/// # Errors
///
/// A negative `_offset` or limit.
pub fn search_of(parameters: &[(String, String)]) -> Result<Search, &'static str> {
    let get = |name: &str| {
        parameters
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    let offset = get("_offset").map_or(0, php_intval);
    if offset < 0 {
        return Err("Offset Id must be greater than or equal to 0");
    }
    let limit = get("_maxresults")
        .or_else(|| get("_limit"))
        .map_or(0, php_intval)
        .min(MAX_LIMIT);
    if limit < 0 {
        return Err("Limit must be greater than or equal to 0");
    }
    let mut search = Search {
        limit,
        offset,
        ..Search::default()
    };
    if let Some(sort) = get("_sort").filter(|s| !s.is_empty() && *s != "0") {
        for field in sort.split(',') {
            let (field, ascending) = field
                .strip_prefix('-')
                .map_or((field, true), |f| (f, false));
            if let Some((_, column)) = SORT_FIELDS.iter().find(|(name, _)| *name == field) {
                search.sort.push((column, ascending));
            }
        }
    }
    for (name, value) in parameters {
        if let Some((_, column, how)) = SEARCH_FIELDS.iter().find(|(n, _, _)| n == name) {
            search.conditions.push((column, *how, value.clone()));
        }
    }
    Ok(search)
}

/// A page's `links` (`QueryPagination::getLinks`, `AP6.44`): `first`;
/// `previous` after the first page; `next` when there is more.
#[must_use]
pub fn paged_links(
    base: &str,
    parameters: &[(String, String)],
    (limit, offset, more): (i64, i64, bool),
) -> Value {
    let query: Vec<String> = parameters
        .iter()
        .filter(|(name, _)| name != "_limit" && name != "_offset")
        .map(|(name, value)| format!("{}={}", form_encode(name), form_encode(value)))
        .collect();
    let uri = format!("{base}?{}", query.join("&"));
    let mut links = serde_json::Map::new();
    links.insert(
        "first".to_owned(),
        json!(format!("{uri}&_offset=0&_count={limit}")),
    );
    if offset > 0 {
        let previous = (offset - limit).max(0);
        links.insert(
            "previous".to_owned(),
            json!(format!("{uri}&_offset={previous}&_count={limit}")),
        );
    }
    if more {
        let next = offset + limit;
        links.insert(
            "next".to_owned(),
            json!(format!("{uri}&_offset={next}&_count={limit}")),
        );
    }
    Value::Object(links)
}

/// The `date_display_format` global as a number.
async fn date_format(conn: &mut PgConnection) -> Result<u8, openemr_db::Error> {
    let format = global(conn, "date_display_format", "0").await?;
    Ok(u8::try_from(php_intval(&format)).unwrap_or(0))
}

/// `GET /api/patient` (`AP6.44`, `AP6.45`): `base` is the site address
/// and the request's path.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    base: &str,
    raw_query: Option<&str>,
) -> Result<Response, openemr_db::Error> {
    let parameters = query_parameters(raw_query);
    let search = match search_of(&parameters) {
        Ok(search) => search,
        Err(message) => return Ok(failure(StatusCode::INTERNAL_SERVER_ERROR, message, 0)),
    };
    let empty = || {
        processing(
            StatusCode::OK,
            json!([]),
            json!([]),
            paged_links(base, &parameters, (0, 0, false)),
        )
    };
    if patients::count(conn, &search).await? <= 0 {
        return Ok(empty());
    }
    let format = date_format(conn).await?;
    let mut rows = patients::page(conn, &search, format).await?;
    if rows.is_empty() {
        return Ok(empty());
    }
    let limit = usize::try_from(search.limit).unwrap_or(0);
    let more = limit > 0 && rows.len() > limit;
    if more {
        rows.truncate(limit);
    }
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Array(rows.into_iter().map(Value::Object).collect()),
        paged_links(base, &parameters, (search.limit, search.offset, more)),
    ))
}

/// `GET /api/patient/:puuid` (`AP6.46`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(conn: &mut PgConnection, puuid: &str) -> Result<Response, openemr_db::Error> {
    let format = date_format(conn).await?;
    let found = match uuid::Uuid::parse_str(puuid) {
        Ok(uuid) => patients::by_uuid(conn, uuid, format).await?,
        Err(_) => None,
    };
    Ok(match found {
        Some(patient) => processing(StatusCode::OK, json!([]), Value::Object(patient), json!([])),
        None => processing(
            StatusCode::BAD_REQUEST,
            json!({ "uuid": { "invalid or nonexisting value": format!(" value {puuid}") } }),
            json!([]),
            json!([]),
        ),
    })
}

/// `PatientValidator`'s insert checks, in its order (`AP6.47`).
fn patient_chains(fields: &Map<String, Value>) -> Vec<Chain> {
    use Rule::{Date, IsString, LengthBetween, Thrown};
    let email = |key: &str, message: &str| {
        let ok = fields
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(is_email_unicode);
        Thrown(ok, key.to_owned(), message.to_owned())
    };
    vec![
        Chain::required("fname", vec![LengthBetween(1, 255)]).named("First Name"),
        Chain::required("lname", vec![LengthBetween(2, 255)]).named("Last Name"),
        Chain::required("sex", vec![LengthBetween(4, 30)]).named("Gender"),
        Chain::required("DOB", vec![Date]).named("Date of Birth"),
        Chain::optional(
            "email",
            vec![IsString, email("email", "Email is not a valid email")],
        )
        .named("Email"),
        Chain::optional(
            "email_direct",
            vec![
                IsString,
                email("email_direct", "Trusted Email is not a valid email"),
            ],
        )
        .named("Trusted Email"),
    ]
}

/// PHP's `empty` of a value already made text.
pub(crate) fn empty_text(text: &str) -> bool {
    text.is_empty() || text == "0"
}

/// The columns and values `buildInsertColumns` (`update` false) or
/// `buildUpdateColumns` (`update` true) makes of `data` (`AP6.48`,
/// `AP6.49`); `columns` from [`patients::column_names`]. `None` when a
/// value is an array or object.
pub(crate) fn column_values(
    data: &Map<String, Value>,
    columns: &[(String, String)],
    update: bool,
) -> Option<Vec<(String, Option<String>)>> {
    let mut out = Vec::new();
    for (key, value) in data {
        if key == "id" || (update && (key == "uuid" || key == "pid")) {
            continue;
        }
        let Some((_, column)) = columns.iter().find(|(upstream, _)| upstream == key) else {
            continue;
        };
        let dated = key.contains("date");
        if update && !dated && matches!(value, Value::Null | Value::Bool(false)) {
            continue;
        }
        let blank = match value {
            Value::Null | Value::Bool(_) => true,
            Value::String(s) => s == "YYYY-MM-DD" || s == "MM/DD/YYYY" || (!update && s == "NULL"),
            _ => false,
        };
        let text = if blank {
            String::new()
        } else {
            php_string(value)?
        };
        let stored = if dated && empty_text(&text) {
            None
        } else {
            Some(text)
        };
        out.push((column.clone(), stored));
    }
    Some(out)
}

/// The `users.id` of `username`.
async fn user_id(
    conn: &mut PgConnection,
    username: &str,
) -> Result<Option<i64>, openemr_db::Error> {
    Ok(
        sqlx::query_scalar("SELECT id::bigint FROM users WHERE username = $1")
            .bind(username)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// What a patient write came to.
pub(crate) enum Written {
    /// Refused by `PatientValidator`, with its messages.
    Invalid(Map<String, Value>),
    /// A value no column takes (an array or object).
    Unstorable,
    /// Stored: the patient's `pid` and uuid.
    Stored(i64, uuid::Uuid),
}

/// `PatientService::insert` of `data` (`AP6.47`, `AP6.48`), by the user
/// `username`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn insert_fields(
    conn: &mut PgConnection,
    username: &str,
    mut data: Map<String, Value>,
) -> Result<Option<Written>, openemr_db::Error> {
    let Ok(messages) = validate(&patient_chains(&data), &data) else {
        return Ok(None);
    };
    if !messages.is_empty() {
        return Ok(Some(Written::Invalid(messages)));
    }
    let pid = patients::fresh_pid(conn).await?;
    let (now, today) = patients::now(conn).await?;
    let user = user_id(conn, username).await?;
    data.remove("uuid");
    for (key, value) in [
        ("pid", json!(pid)),
        ("date", json!(now)),
        ("regdate", json!(now)),
        ("created_by", json!(user)),
        ("updated_by", json!(user)),
    ] {
        data.insert(key.to_owned(), value);
    }
    let pubpid = data.get("pubpid").and_then(php_string).unwrap_or_default();
    if empty_text(&pubpid) || matches!(data.get("pubpid"), Some(Value::Bool(false) | Value::Null)) {
        data.insert("pubpid".to_owned(), json!(pid));
    }
    patients::settle_status(&mut data, &Map::new(), &today);
    let columns = patients::column_names(conn).await?;
    let Some(values) = column_values(&data, &columns, false) else {
        return Ok(Some(Written::Unstorable));
    };
    let uuid = patients::insert(conn, &values).await?;
    Ok(Some(Written::Stored(pid, uuid)))
}

/// `POST /api/patient` (`AP6.47`, `AP6.48`), by the user `username`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn create(
    conn: &mut PgConnection,
    username: &str,
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    Ok(
        match insert_fields(conn, username, body_fields(body)).await? {
            Some(Written::Invalid(messages)) => processing(
                StatusCode::BAD_REQUEST,
                Value::Object(messages),
                json!([]),
                json!([]),
            ),
            Some(Written::Stored(pid, uuid)) => processing(
                StatusCode::CREATED,
                json!([]),
                json!({ "pid": pid, "uuid": uuid.to_string() }),
                json!([]),
            ),
            Some(Written::Unstorable) | None => server_error(),
        },
    )
}

/// `PatientService::update` of the patient `puuid` with `data`
/// (`AP6.47`, `AP6.49`), by the user `username`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn update_fields(
    conn: &mut PgConnection,
    username: &str,
    puuid: &str,
    mut data: Map<String, Value>,
) -> Result<Option<Written>, openemr_db::Error> {
    let found = match uuid::Uuid::parse_str(puuid) {
        Ok(uuid) => patients::pid_by_uuid(conn, uuid)
            .await?
            .map(|pid| (pid, uuid)),
        Err(_) => None,
    };
    data.insert("uuid".to_owned(), json!(puuid));
    let mut chains: Vec<Chain> = patient_chains(&data)
        .into_iter()
        .map(|chain| Chain {
            required: false,
            ..chain
        })
        .collect();
    chains.push(Chain {
        key: "uuid",
        name: Some("uuid"),
        required: true,
        allow_empty: false,
        rules: vec![
            Rule::Thrown(
                found.is_some(),
                puuid.to_owned(),
                format!("UUID {puuid} does not exist"),
            ),
            Rule::IsString,
        ],
    });
    let Ok(messages) = validate(&chains, &data) else {
        return Ok(None);
    };
    let Some((pid, uuid)) = found.filter(|_| messages.is_empty()) else {
        return Ok(Some(Written::Invalid(messages)));
    };
    let (now, today) = patients::now(conn).await?;
    let user = user_id(conn, username).await?;
    data.remove("uuid");
    data.insert("pid".to_owned(), json!(pid));
    data.insert("date".to_owned(), json!(now));
    data.insert("updated_by".to_owned(), json!(user));
    let current = patients::row_by_pid(conn, pid).await?.unwrap_or_default();
    patients::settle_status(&mut data, &current, &today);
    let columns = patients::column_names(conn).await?;
    let Some(values) = column_values(&data, &columns, true) else {
        return Ok(Some(Written::Unstorable));
    };
    let portal = data.get("allow_patient_portal").and_then(Value::as_str) == Some("YES");
    patients::update(conn, &values, pid, portal).await?;
    Ok(Some(Written::Stored(pid, uuid)))
}

/// `PUT /api/patient/:puuid` (`AP6.47`, `AP6.49`), by the user `username`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn update(
    conn: &mut PgConnection,
    username: &str,
    puuid: &str,
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    match update_fields(conn, username, puuid, body_fields(body)).await? {
        Some(Written::Invalid(messages)) => Ok(processing(
            StatusCode::BAD_REQUEST,
            Value::Object(messages),
            json!([]),
            json!([]),
        )),
        Some(Written::Stored(..)) => one(conn, puuid).await,
        Some(Written::Unstorable) | None => Ok(server_error()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    }

    #[test]
    fn pages_and_sorts_are_read_as_openemr_reads_them() {
        let search = search_of(&params(&[
            ("_maxresults", "1"),
            ("_limit", "3"),
            ("_sort", "DOB,-pid,bogus"),
        ]))
        .expect("valid");
        assert_eq!((search.limit, search.offset), (1, 0));
        assert_eq!(search.sort, vec![("dob", true), ("pid", false)]);
        assert_eq!(
            search_of(&params(&[("_limit", "999")]))
                .expect("valid")
                .limit,
            200
        );
        assert_eq!(
            search_of(&params(&[("_limit", "2x"), ("_offset", " 3")])).map(|s| (s.limit, s.offset)),
            Ok((2, 3))
        );
        assert_eq!(
            search_of(&params(&[("_limit", "-1")])).err(),
            Some("Limit must be greater than or equal to 0")
        );
        assert_eq!(
            search_of(&params(&[("_offset", "-1"), ("_limit", "-1")])).err(),
            Some("Offset Id must be greater than or equal to 0")
        );
        let search = search_of(&params(&[
            ("lname", "a"),
            ("DOB", "1980-02-03"),
            ("postal_contact", "x"),
            ("dob", "y"),
        ]))
        .expect("valid");
        assert_eq!(
            search.conditions,
            vec![
                ("lname", Match::Contains, "a".to_owned()),
                ("dob", Match::Exact, "1980-02-03".to_owned())
            ]
        );
    }

    #[test]
    fn values_are_stored_as_openemr_builds_its_columns() {
        let columns = vec![
            ("DOB".to_owned(), "dob".to_owned()),
            ("fname".to_owned(), "fname".to_owned()),
            ("deceased_date".to_owned(), "deceased_date".to_owned()),
            ("street".to_owned(), "street".to_owned()),
            ("mname".to_owned(), "mname".to_owned()),
            ("pid".to_owned(), "pid".to_owned()),
            ("id".to_owned(), "id".to_owned()),
        ];
        let data = match json!({"id": 5, "pid": 7, "DOB": "1999-12-31", "dob": "x", "fname": 7, "deceased_date": "",
                                 "street": "YYYY-MM-DD", "mname": null, "bogus": 1})
        {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        let some = |s: &str| Some(s.to_owned());
        assert_eq!(
            column_values(&data, &columns, false),
            Some(vec![
                ("pid".to_owned(), some("7")),
                ("dob".to_owned(), some("1999-12-31")),
                ("fname".to_owned(), some("7")),
                ("deceased_date".to_owned(), None),
                ("street".to_owned(), some("")),
                ("mname".to_owned(), some("")),
            ])
        );
        assert_eq!(
            column_values(&data, &columns, true),
            Some(vec![
                ("dob".to_owned(), some("1999-12-31")),
                ("fname".to_owned(), some("7")),
                ("deceased_date".to_owned(), None),
                ("street".to_owned(), some("")),
            ])
        );
    }

    #[test]
    fn page_links_go_back_and_on() {
        let links = paged_links(
            "https://x/api/patient",
            &params(&[("lname", "o"), ("_limit", "2"), ("_offset", "3")]),
            (2, 3, true),
        );
        assert_eq!(
            links,
            json!({
                "first": "https://x/api/patient?lname=o&_offset=0&_count=2",
                "previous": "https://x/api/patient?lname=o&_offset=1&_count=2",
                "next": "https://x/api/patient?lname=o&_offset=5&_count=2"
            })
        );
        assert_eq!(
            paged_links("b", &[], (0, 0, false)),
            json!({"first": "b?&_offset=0&_count=0"})
        );
    }
}
