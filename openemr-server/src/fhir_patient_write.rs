//! `POST /fhir/Patient` and `PUT /fhir/Patient/:uuid` (`spec/fhir`
//! `FH7.200`–`FH7.207`): `FhirValidationService`, `FhirPatientSerializer`
//! and `FhirPatientService::parseFhirResource`, then the standard API's
//! patient writes.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::api::{failure, server_error};
use crate::api_patients::{Written, insert_fields, update_fields};
use crate::api_validate::php_string;
use crate::fhir_patient;
use crate::fhir_write::outcome;

/// The members `FHIRPatient` has, with those of `FHIRDomainResource` and
/// `FHIRResource` (`FH7.201`).
const MEMBERS: [&str; 26] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "active",
    "name",
    "telecom",
    "gender",
    "birthDate",
    "deceasedBoolean",
    "deceasedDateTime",
    "address",
    "maritalStatus",
    "multipleBirthBoolean",
    "multipleBirthInteger",
    "photo",
    "contact",
    "communication",
    "generalPractitioner",
    "managingOrganization",
    "link",
];

/// The members whose constructor takes only a list (`FH7.201`).
const LISTS: [&str; 12] = [
    "identifier",
    "name",
    "telecom",
    "address",
    "photo",
    "contact",
    "communication",
    "generalPractitioner",
    "link",
    "contained",
    "extension",
    "modifierExtension",
];

/// PHP's `is_array` of a decoded value.
pub(crate) fn is_array(value: &Value) -> bool {
    matches!(value, Value::Array(_) | Value::Object(_))
}

/// A set member: present and not `null` (`isset`).
pub(crate) fn set<'a>(value: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    match value? {
        Value::Object(members) => members.get(key).filter(|v| !v.is_null()),
        _ => None,
    }
}

/// The items of a PHP array, in order.
pub(crate) fn items(value: Option<&Value>) -> Vec<&Value> {
    match value {
        Some(Value::Array(list)) => list.iter().collect(),
        Some(Value::Object(members)) => members.values().collect(),
        _ => Vec::new(),
    }
}

/// PHP's `empty`.
pub(crate) fn empty(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null | Value::Bool(false)) => true,
        Some(Value::Number(n)) => n.as_f64() == Some(0.0),
        Some(Value::String(s)) => s.is_empty() || s == "0",
        Some(Value::Array(list)) => list.is_empty(),
        Some(Value::Object(members)) => members.is_empty(),
        Some(Value::Bool(true)) => false,
    }
}

/// The type PHP's `gettype` names.
pub(crate) fn gettype(value: &Value) -> &'static str {
    match value {
        Value::Null => "NULL",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_i64() => "integer",
        Value::Number(_) => "double",
        Value::String(_) => "string",
        Value::Array(_) | Value::Object(_) => "array",
    }
}

/// The value as PHP 8.5's errors name it (`zend_zval_value_name`).
pub(crate) fn value_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(true) => "true",
        Value::Bool(false) => "false",
        Value::Number(n) if n.is_i64() => "int",
        Value::Number(_) => "float",
        Value::String(_) => "string",
        Value::Array(_) | Value::Object(_) => "array",
    }
}

/// PHP's `(string)` of a value.
pub(crate) fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::Array(_) | Value::Object(_)) => "Array".to_owned(),
        Some(value) => php_string(value).unwrap_or_default(),
        None => String::new(),
    }
}

/// The 500 OpenEMR's error handler answers to what PHP throws (`FH7.205`).
pub(crate) fn thrown(message: &str) -> Response {
    failure(StatusCode::INTERNAL_SERVER_ERROR, message, 0)
}

/// A generated element's constructor (`FHIRElement` and its subclasses):
/// `$data` an array or `null`, each of `lists` set only to a list, then
/// `extension` (`FH7.205`).
pub(crate) fn construct(data: Option<&Value>, lists: &[&str]) -> Result<(), String> {
    let Some(data) = data.filter(|v| !v.is_null()) else {
        return Ok(());
    };
    if !is_array(data) {
        return Err(format!(
            "$data expected to be array of values, saw \"{}\"",
            gettype(data)
        ));
    }
    for member in lists.iter().chain(&["extension"]) {
        if let Some(value) = set(Some(data), member)
            && !is_array(value)
        {
            return Err(format!(
                "\"{member}\" must be array of objects or null, {} seen.",
                gettype(value)
            ));
        }
    }
    Ok(())
}

/// `FhirValidationService::validate` for a `Patient` route (`FH7.201`,
/// `FH7.202`).
pub(crate) fn validated(
    body: &Map<String, Value>,
    (wanted, members, lists): (&str, &[&str], &[&str]),
) -> Result<(), Response> {
    let invalid = |severity: &str, text: &str| {
        Err(outcome(StatusCode::BAD_REQUEST, severity, "invalid", text))
    };
    let kind = match body.get("resourceType") {
        Some(Value::String(kind)) if !kind.is_empty() => kind,
        _ => return invalid("error", "resourceType Not Found"),
    };
    let mut chars = kind.chars();
    let well_formed = chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_alphanumeric());
    if !well_formed {
        return invalid("error", "Invalid resourceType");
    }
    if kind != wanted {
        return invalid("error", "Unsupported resourceType");
    }
    let wrapped = Value::Object(body.clone());
    if lists
        .iter()
        .any(|member| set(Some(&wrapped), member).is_some_and(|v| !is_array(v)))
    {
        return invalid("fatal", "Invalid FHIR resource");
    }
    if let Some(unknown) = body
        .keys()
        .find(|key| *key != "resourceType" && !members.contains(&key.as_str()))
    {
        return invalid("error", &format!("Invalid content {unknown} Found"));
    }
    Ok(())
}

/// The period an element is given: `FHIRPeriod`'s constructor when it is
/// not empty (`FhirPatientSerializer`).
pub(crate) fn period(item: Option<&Value>) -> Result<(), String> {
    let period = set(item, "period");
    if empty(period) {
        return Ok(());
    }
    construct(period, &[])
}

/// `FhirPatientSerializer::deserialize`'s failures, in its order (`FH7.205`).
fn deserialized(body: &Value) -> Result<(), String> {
    for item in items(set(Some(body), "telecom")) {
        construct(Some(item), &[])?;
        period(Some(item))?;
    }
    for item in items(set(Some(body), "address")) {
        construct(Some(item), &["line"])?;
        period(Some(item))?;
    }
    for item in items(set(Some(body), "identifier")) {
        construct(Some(item), &[])?;
        match set(Some(item), "type") {
            None | Some(Value::Array(_) | Value::Object(_)) => {}
            Some(Value::String(_)) => return Err("Cannot unset string offsets".to_owned()),
            Some(Value::Bool(false)) => construct(Some(&Value::Bool(false)), &[])?,
            Some(_) => return Err("Cannot unset offset in a non-array variable".to_owned()),
        }
        let kind = set(Some(item), "type");
        construct(kind, &[])?;
        if let Some(Value::Array(_) | Value::Object(_)) = set(kind, "coding") {
            for coding in items(set(kind, "coding")) {
                construct(Some(coding), &[])?;
            }
        }
    }
    for item in items(set(Some(body), "name")) {
        construct(Some(item), &["given", "prefix", "suffix"])?;
    }
    Ok(())
}

/// A `deceasedDateTime` as `fhirDateTimeToLocal` reads it: the date and
/// time to convert, or a date already local (`FH7.203`).
enum Instant {
    /// A date: midnight, as it is.
    Local(String),
    /// A date and time with its offset, for PostgreSQL to make local.
    Zoned(String),
}

fn digits(text: &str, min: usize, max: usize) -> Option<u32> {
    (min..=max)
        .contains(&text.len())
        .then_some(())
        .filter(|()| text.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|()| text.parse().ok())
}

fn days_in(year: u32, month: u32) -> u32 {
    match month {
        2 if (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// `checkdate` and `createFromFormat('!Y-m-d\\TH:i:s[.u]P')` with no warning.
fn instant(value: &str) -> Option<Instant> {
    // Every form is ASCII, and the slices below count bytes.
    if !value.is_ascii() {
        return None;
    }
    let date = |text: &str, flexible: bool| {
        let mut parts = text.split('-');
        let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
        let short = usize::from(flexible) + 1;
        let year = digits(y, 4, 4)?;
        let month = digits(m, if flexible { 1 } else { 2 }, 2).filter(|m| (1..=12).contains(m))?;
        let day = digits(d, short.min(2), 2).filter(|d| *d >= 1 && *d <= days_in(year, month))?;
        parts
            .next()
            .is_none()
            .then(|| format!("{year:04}-{month:02}-{day:02}"))
    };
    if value.len() == 10 {
        return date(value, false).map(|_| Instant::Local(format!("{value} 00:00:00")));
    }
    let (day, rest) = value.split_once('T')?;
    let day = date(day, true)?;
    let (clock, zone) = if let Some(clock) = rest.strip_suffix('Z') {
        (clock, "+00:00".to_owned())
    } else {
        let at = rest.rfind(['+', '-'])?;
        let (clock, zone) = rest.split_at(at);
        let (h, m) = match zone[1..].split_once(':') {
            Some((h, m)) => (h, m),
            None if zone.len() == 5 => (&zone[1..3], &zone[3..]),
            None => return None,
        };
        let (h, m) = (digits(h, 2, 2)?, digits(m, 2, 2)?);
        (clock, format!("{}{h:02}:{m:02}", &zone[..1]))
    };
    let (clock, fraction) = match clock.split_once('.') {
        Some((clock, fraction)) => {
            let kept: String = fraction.chars().take(6).collect();
            digits(fraction, 1, usize::MAX)?;
            (clock, format!(".{kept}"))
        }
        None => (clock, String::new()),
    };
    let mut parts = clock.split(':');
    let hour = digits(parts.next()?, 1, 2).filter(|h| *h < 24)?;
    let minute = digits(parts.next()?, 2, 2).filter(|m| *m < 60)?;
    let second = digits(parts.next()?, 2, 2).filter(|s| *s < 60)?;
    if parts.next().is_some() {
        return None;
    }
    Some(Instant::Zoned(format!(
        "{day} {hour:02}:{minute:02}:{second:02}{fraction}{zone}"
    )))
}

/// `invalidDeceasedDateResult`: a `deceasedDateTime` that is text and
/// neither a year, a year and month, nor a date or time (`FH7.203`).
fn deceased_invalid(body: &Value) -> bool {
    let Some(Value::String(value)) = set(Some(body), "deceasedDateTime") else {
        return false;
    };
    let bytes = value.as_bytes();
    let year_month = bytes.len() >= 4
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && (bytes.len() == 4
            || (bytes.len() == 7 && bytes[4] == b'-' && bytes[5..].iter().all(u8::is_ascii_digit)));
    !year_month && instant(value).is_none()
}

/// `UtilsService::getPeriodTimestamps`: the end and start as `strtotime`
/// reads them (`FH7.203`, `FH7.205`).
pub(crate) fn ends(period: &Value) -> Result<(Option<i64>, Option<i64>), String> {
    // A period set but empty is kept as it came, not made a `FHIRPeriod`.
    if empty(Some(period)) || !is_array(period) {
        return Err(format!(
            "OpenEMR\\Services\\FHIR\\UtilsService::getPeriodTimestamps(): Argument #1 ($period) must be of type ?OpenEMR\\FHIR\\R4\\FHIRElement\\FHIRPeriod, {} given",
            value_name(period)
        ));
    }
    let read = |member: &str| -> Result<Option<i64>, String> {
        let value = set(Some(period), member);
        if empty(value) {
            return Ok(None);
        }
        match value {
            Some(Value::String(text)) => Ok(strtotime(text)),
            Some(other) => Err(format!(
                "Call to a member function getValue() on {}",
                value_name(other)
            )),
            None => Ok(None),
        }
    };
    let end = read("end")?;
    let start = read("start")?;
    Ok((end, start))
}

/// `strtotime` of a FHIR date or date and time, in seconds; `None` for
/// anything else. A year and month is its first day, as PHP reads it; so is
/// a year, which PHP reads as a time of today (`FH7.203`).
fn strtotime(text: &str) -> Option<i64> {
    let day = match text.len() {
        4 => format!("{text}-01-01"),
        7 => format!("{text}-01"),
        _ => text.get(..10)?.to_owned(),
    };
    let mut parts = day.split('-');
    let year: i64 = digits(parts.next()?, 4, 4)?.into();
    let month: i64 = digits(parts.next()?, 2, 2).filter(|m| *m <= 12)?.into();
    let date: i64 = digits(parts.next()?, 2, 2).filter(|d| *d <= 31)?.into();
    let days = {
        let (y, m) = if month <= 2 {
            (year - 1, month + 9)
        } else {
            (year, month - 3)
        };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * m + 2) / 5 + date - 1;
        era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
    };
    let mut seconds = days * 86_400;
    if let Some(Instant::Zoned(zoned)) = (text.len() > 10).then(|| instant(text)).flatten() {
        let clock = &zoned[11..19];
        let h: i64 = clock[..2].parse().ok()?;
        let m: i64 = clock[3..5].parse().ok()?;
        let s: i64 = clock[6..8].parse().ok()?;
        let zone = &zoned[zoned.len() - 6..];
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        let offset =
            sign * (zone[1..3].parse::<i64>().ok()? * 3600 + zone[4..].parse::<i64>().ok()? * 60);
        seconds += h * 3600 + m * 60 + s - offset;
    }
    Some(seconds)
}

/// The address a write keeps (`FH7.203`, `FH7.209`, `FH7.214`): the last
/// whose period has no end; else, when the first has an end, the one ending
/// last; else the first. One without a period says nothing of when it was
/// used, unless `bare_is_open`: then it is one with no end.
pub(crate) fn chosen_address<'a>(
    addresses: &[&'a Value],
    bare_is_open: bool,
) -> Result<Option<&'a Value>, String> {
    let (mut open, mut latest) = (None, None);
    for (i, &address) in addresses.iter().enumerate() {
        let end = match set(Some(address), "period") {
            Some(period) => ends(period)?.0,
            None if bare_is_open => None,
            None => continue,
        };
        match (end, latest) {
            (None, _) => open = Some(address),
            (Some(end), None) if i == 0 => latest = Some((end, address)),
            (Some(end), Some((most, _))) if end > most => latest = Some((end, address)),
            _ => {}
        }
    }
    Ok(open
        .or(latest.map(|(_, address)| address))
        .or_else(|| addresses.first().copied()))
}

/// `FhirPatientService::parseFhirResource` (`FH7.203`): the fields, the
/// `deceasedDateTime` still to make local; or what PHP throws (`FH7.205`).
fn fields(body: &Value) -> Result<(Map<String, Value>, Option<Instant>), String> {
    let mut data = Map::new();
    data.insert("uuid".to_owned(), json!(text(set(Some(body), "id"))));
    if let Some(Value::Bool(active)) = set(Some(body), "active") {
        data.insert("active".to_owned(), json!(i32::from(*active)));
    }
    let deceased = match set(Some(body), "deceasedDateTime") {
        Some(Value::String(value)) => instant(value),
        _ => None,
    };
    if deceased.is_none() && set(Some(body), "deceasedBoolean") == Some(&Value::Bool(false)) {
        data.insert("deceased_date".to_owned(), Value::Null);
    }
    let names = items(set(Some(body), "name"));
    if !names.is_empty() {
        let official = names
            .iter()
            .find(|name| text(set(Some(name), "use")) == "official")
            .copied();
        let given = items(set(official, "given"));
        data.insert("lname".to_owned(), json!(text(set(official, "family"))));
        data.insert("fname".to_owned(), json!(text(given.first().copied())));
        data.insert("mname".to_owned(), json!(text(given.get(1).copied())));
        let prefix = items(set(official, "prefix"));
        data.insert(
            "title".to_owned(),
            prefix.first().map_or(Value::Null, |p| (*p).clone()),
        );
    }
    let addresses = items(set(Some(body), "address"));
    if let Some(address) = chosen_address(&addresses, false)? {
        let lines: Vec<String> = items(set(Some(address), "line"))
            .into_iter()
            .map(|line| text(Some(line)))
            .collect();
        data.insert("street".to_owned(), json!(lines.join("\n")));
        for (member, column) in [
            ("postalCode", "postal_code"),
            ("city", "city"),
            ("state", "state"),
        ] {
            data.insert(column.to_owned(), json!(text(set(Some(address), member))));
        }
    }
    for point in items(set(Some(body), "telecom")) {
        let system = text(set(Some(point), "system"));
        let value = json!(text(set(Some(point), "value")));
        let used = text(set(Some(point), "use"));
        let column = match (system.as_str(), used.as_str()) {
            ("email", "mobile") => "email_direct",
            ("email", _) => "email",
            ("phone", "mobile") => "phone_cell",
            ("phone", "home") => "phone_home",
            ("phone", "work") => "phone_biz",
            _ => continue,
        };
        data.insert(column.to_owned(), value);
    }
    data.insert("DOB".to_owned(), json!(text(set(Some(body), "birthDate"))));
    data.insert("sex".to_owned(), json!(text(set(Some(body), "gender"))));
    if let Some(first) = items(set(Some(body), "extension")).first() {
        return Err(format!(
            "Call to a member function getUrl() on {}",
            value_name(first)
        ));
    }
    for identifier in items(set(Some(body), "identifier")) {
        let kind = set(Some(identifier), "type");
        for coding in items(set(kind, "coding")) {
            let code = text(set(Some(coding), "code"));
            let value = match set(Some(identifier), "value") {
                Some(Value::String(value)) => value.clone(),
                other => {
                    return Err(format!(
                        "Call to a member function getValue() on {}",
                        value_name(other.unwrap_or(&Value::Null))
                    ));
                }
            };
            match code.as_str() {
                "SS" => data.insert("ss".to_owned(), json!(value)),
                "PT" => data.insert("pubpid".to_owned(), json!(value)),
                _ => None,
            };
        }
    }
    if let Some(reference) = items(set(Some(body), "generalPractitioner"))
        .into_iter()
        .find(|item| !item.is_null())
    {
        return Err(format!(
            "OpenEMR\\Services\\FHIR\\UtilsService::parseReference(): Argument #1 ($reference) must be of type ?OpenEMR\\FHIR\\R4\\FHIRElement\\FHIRReference, {} given",
            value_name(reference)
        ));
    }
    Ok((data, deceased))
}

/// The fields of `body`, with `deceased_date` made local; or the answer.
async fn prepared(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Result<Map<String, Value>, Response>, openemr_db::Error> {
    if let Err(refused) = validated(body, ("Patient", &MEMBERS, &LISTS)) {
        return Ok(Err(refused));
    }
    let body = Value::Object(body.clone());
    if let Err(message) = deserialized(&body) {
        return Ok(Err(thrown(&message)));
    }
    if deceased_invalid(&body) {
        let messages = json!({ "deceasedDateTime": "deceasedDateTime is not a valid date" });
        return Ok(Err(invalid(&messages)));
    }
    let (mut data, deceased) = match fields(&body) {
        Ok(parsed) => parsed,
        Err(message) => return Ok(Err(thrown(&message))),
    };
    let local = match deceased {
        Some(Instant::Local(local)) => Some(local),
        Some(Instant::Zoned(zoned)) => Some(
            sqlx::query_scalar("SELECT to_char($1::timestamptz, 'YYYY-MM-DD HH24:MI:SS')")
                .bind(zoned)
                .fetch_one(&mut *conn)
                .await?,
        ),
        None => None,
    };
    if let Some(local) = local {
        data.insert("deceased_date".to_owned(), json!(local));
    }
    Ok(Ok(data))
}

pub(crate) fn invalid(messages: &Value) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "validationErrors": messages })),
    )
        .into_response()
}

/// `POST /fhir/Patient` (`FH7.204`), by the user `username`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    username: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let data = match prepared(conn, body).await? {
        Ok(data) => data,
        Err(answer) => return Ok(answer),
    };
    Ok(match insert_fields(conn, username, data).await? {
        Some(Written::Invalid(messages)) => invalid(&Value::Object(messages)),
        Some(Written::Stored(pid, uuid)) => (
            StatusCode::CREATED,
            Json(json!({ "pid": pid, "uuid": uuid.to_string() })),
        )
            .into_response(),
        Some(Written::Unstorable) | None => server_error(),
    })
}

/// `PUT /fhir/Patient/:uuid` (`FH7.204`), by the user `username`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn update(
    conn: &mut PgConnection,
    username: &str,
    uuid: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let data = match prepared(conn, body).await? {
        Ok(data) => data,
        Err(answer) => return Ok(answer),
    };
    match update_fields(conn, username, uuid, data).await? {
        Some(Written::Invalid(messages)) => Ok(invalid(&Value::Object(messages))),
        Some(Written::Stored(_, stored)) => fhir_patient::one(conn, &stored.to_string()).await,
        Some(Written::Unstorable) | None => Ok(server_error()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{
        Instant, chosen_address, deceased_invalid, deserialized, fields, instant, strtotime,
        validated,
    };

    fn object(value: &Value) -> serde_json::Map<String, Value> {
        value.as_object().cloned().unwrap_or_default()
    }

    /// `FH7.203`: a date is text from the request, in any characters.
    #[test]
    fn a_date_that_is_not_ascii_is_refused() {
        for value in [
            "abc\u{e9}",
            "2020-05-06T07:08:09+1\u{e9}2",
            "\u{e9}\u{e9}",
            "202\u{e9}-05",
        ] {
            assert!(instant(value).is_none(), "{value}");
            assert!(
                deceased_invalid(&json!({"deceasedDateTime": value})),
                "{value}"
            );
        }
        assert!(!deceased_invalid(&json!({"deceasedDateTime": "2020-05"})));
    }

    #[test]
    fn a_resource_is_checked_as_openemr_checks_it() {
        let text = |value: Value| {
            validated(&object(&value), ("Patient", &super::MEMBERS, &super::LISTS))
                .err()
                .map(|_| ())
                .is_some()
        };
        assert!(!text(json!({"resourceType": "Patient", "name": []})));
        assert!(text(json!({"resourceType": "Patient", "bogus": 1})));
        assert!(text(json!({"resourceType": "Patient", "telecom": "x"})));
        assert!(text(json!({"resourceType": "patient"})));
        assert!(text(json!({"resourceType": "Observation"})));
        assert!(text(json!({"resourceType": 5})));
        assert!(text(json!({})));
    }

    #[test]
    fn what_php_throws_is_reproduced() {
        let thrown = |value: Value| deserialized(&value).err();
        assert_eq!(
            thrown(json!({"name": [{"given": "Fhir"}]})).as_deref(),
            Some("\"given\" must be array of objects or null, string seen.")
        );
        assert_eq!(
            thrown(json!({"name": {"a": "x"}})).as_deref(),
            Some("$data expected to be array of values, saw \"string\"")
        );
        assert_eq!(
            thrown(json!({"identifier": [{"type": "x"}]})).as_deref(),
            Some("Cannot unset string offsets")
        );
        assert_eq!(
            thrown(json!({"identifier": [{"type": 5}]})).as_deref(),
            Some("Cannot unset offset in a non-array variable")
        );
        assert_eq!(
            thrown(json!({"identifier": [{"type": false}]})).as_deref(),
            Some("$data expected to be array of values, saw \"boolean\"")
        );
        assert_eq!(
            thrown(json!({"address": [{"line": ["x"], "period": []}]})),
            None
        );
        let failed = |value: Value| fields(&value).err();
        assert_eq!(
            failed(json!({"extension": [true]})).as_deref(),
            Some("Call to a member function getUrl() on true")
        );
        assert!(
            failed(json!({"address": [{"period": false}]}))
                .is_some_and(|m| m.ends_with("false given"))
        );
        assert_eq!(
            failed(json!({"identifier": [{"type": {"coding": [{"code": "ZZ"}]}}]})).as_deref(),
            Some("Call to a member function getValue() on null")
        );
        assert!(failed(json!({"generalPractitioner": [null]})).is_none());
    }

    #[test]
    fn the_fields_are_those_openemr_takes() {
        let (data, _) = fields(&json!({
            "name": [{"family": "Other"}, {"use": "official", "family": "Golden", "given": ["Fhir", "M"], "prefix": ["Dr."]}],
            "active": false,
            "address": [
                {"line": ["1 Main", "Apt 2"], "city": "C", "period": {"start": "2000-01-01"}},
                {"line": ["Old"], "period": {"start": "1990-01-01", "end": "1999-01-01"}}
            ],
            "telecom": [{"system": "phone", "value": "1", "use": "home"}, {"system": "email", "value": "d", "use": "mobile"}, {"system": "phone", "value": "2", "use": "temp"}],
            "identifier": [{"type": {"coding": [{"code": "SS"}]}, "value": "123"}],
            "gender": "female",
            "birthDate": "1980-02-03"
        }))
        .unwrap();
        assert_eq!(data["lname"], "Golden");
        assert_eq!(data["fname"], "Fhir");
        assert_eq!(data["mname"], "M");
        assert_eq!(data["title"], "Dr.");
        assert_eq!(data["active"], 0);
        assert_eq!(data["street"], "1 Main\nApt 2");
        assert_eq!(data["phone_home"], "1");
        assert_eq!(data["email_direct"], "d");
        assert_eq!(data["ss"], "123");
        assert!(data.get("phone_biz").is_none());
        let (none, _) = fields(&json!({"name": [{"family": "X"}]})).unwrap();
        assert_eq!(none["lname"], "");
        let (absent, _) = fields(&json!({})).unwrap();
        assert!(absent.get("lname").is_none());
        assert_eq!(absent["DOB"], "");
    }

    /// The values PHP 8.5's `strtotime` gives, in UTC.
    #[test]
    fn a_periods_dates_are_read_as_php_reads_them() {
        for (text, seconds) in [
            ("2020-05-06", Some(1_588_723_200)),
            ("2020-05", Some(1_588_291_200)),
            ("2020-02-30", Some(1_583_020_800)),
            ("2020-00-10", Some(1_575_936_000)),
            ("1969-12-31", Some(-86_400)),
            ("2020-05-06T07:08:09Z", Some(1_588_748_889)),
            ("2020-05-06T07:08:09-05:00", Some(1_588_766_889)),
            ("2020-05-06T07:08:09.123+02:00", Some(1_588_741_689)),
            ("2020-13", None),
            ("2020-13-01", None),
            ("2020-05-32", None),
            ("junk", None),
            ("", None),
            // PHP takes a year for a time of today.
            ("2020", Some(1_577_836_800)),
        ] {
            assert_eq!(strtotime(text), seconds, "{text}");
        }
    }

    /// `FH7.203`: the last address with a period and no end, else the latest
    /// to end, else the first.
    #[test]
    fn a_past_address_does_not_replace_the_present_one() {
        let chosen = |periods: &[Value]| {
            let addresses: Vec<Value> = periods
                .iter()
                .enumerate()
                .map(|(i, period)| match period {
                    Value::Null => json!({ "city": i }),
                    period => json!({ "city": i, "period": period }),
                })
                .collect();
            let addresses: Vec<&Value> = addresses.iter().collect();
            let city =
                |open: bool| chosen_address(&addresses, open).map(|a| a.map(|a| a["city"].clone()));
            (city(false), city(true))
        };
        let end = |end: &str| json!({ "end": end });
        let open = json!({ "start": "2021-01-01" });
        for (periods, city) in [
            (vec![json!(null), end("2020-05-06")], 0),
            (vec![json!(null), end("2020-05")], 0),
            (vec![json!(null), end("2020")], 0),
            (vec![open.clone(), end("2020-05")], 0),
            (vec![end("2020-05"), open.clone(), end("2022")], 1),
            (vec![end("2019"), end("2020-05"), end("2020-04-30")], 1),
            (
                vec![
                    end("2020-05-06T07:08:09Z"),
                    end("2020-05-06T07:08:09-05:00"),
                ],
                1,
            ),
            (vec![open.clone(), open.clone()], 1),
        ] {
            let kept = || Ok(Some(json!(city)));
            assert_eq!(chosen(&periods), (kept(), kept()), "{periods:?}");
        }
        assert_eq!(chosen(&[]), (Ok(None), Ok(None)));
        let thrown = || Err("Call to a member function getValue() on int".to_owned());
        assert_eq!(chosen(&[json!({ "end": 5 })]), (thrown(), thrown()));
        // An address with no period: open to a practitioner's or an
        // organization's write, of no known time to a patient's.
        assert_eq!(
            chosen(&[open.clone(), json!(null)]),
            (Ok(Some(json!(0))), Ok(Some(json!(1))))
        );
    }

    #[test]
    fn php_names_the_type_it_was_given() {
        for (value, named) in [
            (json!(null), ("NULL", "null")),
            (json!(true), ("boolean", "true")),
            (json!(5), ("integer", "int")),
            (json!(1.5), ("double", "float")),
            (json!("x"), ("string", "string")),
            (json!([]), ("array", "array")),
        ] {
            let names = (super::gettype(&value), super::value_name(&value));
            assert_eq!(names, named);
        }
        assert_eq!(super::text(Some(&json!(["x"]))), "Array");
        assert_eq!(super::text(None), "");
    }

    #[test]
    fn deceased_dates_are_read_as_php_reads_them() {
        for (value, real) in [
            ("2021-02-29", false),
            ("2021-02-28", true),
            ("1900-02-29", false),
            ("2000-02-29", true),
            ("2021-04-31", false),
            ("2021-05-31", true),
            ("2020-05-06T07:08:09+0200", true),
            ("2020-05-06T07:08:09+02", false),
            ("2020-05-06T07:08:09:10Z", false),
        ] {
            assert_eq!(instant(value).is_some(), real, "{value}");
        }
        assert!(
            matches!(instant("2020-02-29"), Some(Instant::Local(s)) if s == "2020-02-29 00:00:00")
        );
        assert!(instant("2020-02-30").is_none());
        assert!(matches!(
            instant("2020-05-06T07:08:09Z"),
            Some(Instant::Zoned(_))
        ));
        assert!(
            matches!(instant("2020-05-06T07:08:09.1234567+02:00"), Some(Instant::Zoned(s)) if s == "2020-05-06 07:08:09.123456+02:00")
        );
        assert!(instant("2020-05-06T24:00:00+00:00").is_none());
        assert!(instant("2020-05-06T07:08:09").is_none());
        assert!(instant("2020-13-06T07:08:09+00:00").is_none());
        let bad = |v: &str| deceased_invalid(&json!({"deceasedDateTime": v}));
        assert!(!bad("2020-05"));
        assert!(!bad("2020"));
        assert!(bad("2020-02-30"));
        assert!(!deceased_invalid(&json!({"deceasedDateTime": 5})));
    }
}
