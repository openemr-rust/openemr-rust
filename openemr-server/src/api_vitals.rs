//! The standard API's vitals routes (`AP6.59`–`AP6.61`), as OpenEMR's
//! `EncounterRestController` answers them
//! (`src/RestControllers/EncounterRestController.php`).

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use openemr_db::login::global;
use openemr_db::vitals::{self, By};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::api::failure;
use crate::api_sensitivity::Sight;
use crate::api_soap::{nothing, stored_int};
use crate::api_validate::{Chain, Rule, body_fields, is_numeric, php_string, validate};

/// Whether the `units_of_measurement` global converts records to metric
/// (`2`, persist in metric; `4`, metric only).
async fn metric_units(conn: &mut PgConnection) -> Result<bool, openemr_db::Error> {
    let units = global(conn, "units_of_measurement", "1").await?;
    Ok(matches!(units.trim(), "2" | "4"))
}

/// PHP 8's `$number == $text`: equal as numbers when `text` is numeric.
#[allow(clippy::float_cmp, reason = "PHP compares the two floats exactly")]
fn loosely_equal(number: Option<&Value>, text: &str) -> bool {
    let Some(n) = number.and_then(Value::as_f64) else {
        return false;
    };
    is_numeric(text) && text.trim().parse::<f64>().is_ok_and(|t| t == n)
}

/// `GET /api/patient/:pid/encounter/:eid/vital` (`AP6.59`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    username: &str,
    (pid, eid): (&str, &str),
) -> Result<Response, openemr_db::Error> {
    let metric = metric_units(conn).await?;
    let records = vitals::records(vitals::rows(conn, By::Encounter(pid, eid)).await?, metric);
    let records = Sight::of(username).seen(conn, records, "euuid").await?;
    Ok(if records.is_empty() {
        nothing()
    } else {
        Json(Value::Array(
            records.into_iter().map(Value::Object).collect(),
        ))
        .into_response()
    })
}

/// `GET /api/patient/:pid/encounter/:eid/vital/:vid` (`AP6.59`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(
    conn: &mut PgConnection,
    username: &str,
    (pid, eid, vid): (&str, &str, &str),
) -> Result<Response, openemr_db::Error> {
    let metric = metric_units(conn).await?;
    let records = vitals::records(vitals::rows(conn, By::Form(vid)).await?, metric);
    let records = Sight::of(username).seen(conn, records, "euuid").await?;
    Ok(match records.into_iter().next() {
        Some(record)
            if loosely_equal(record.get("eid"), eid) && loosely_equal(record.get("pid"), pid) =>
        {
            Json(Value::Object(record)).into_response()
        }
        _ => nothing(),
    })
}

/// PHP's `is_numeric` of a request value.
fn numeric(value: &Value) -> bool {
    match value {
        Value::Number(_) => true,
        Value::String(s) => is_numeric(s),
        _ => false,
    }
}

/// PHP's `empty` of a request value.
fn empty(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => true,
        Value::String(s) => s.is_empty() || s == "0",
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::Bool(true) => false,
    }
}

/// `FormVitals::set_date`: the text without `-`, `:` and spaces, padded
/// with `0` to 14 characters, as MySQL reads `YYYYMMDDHHMMSS`; null when
/// that is no date and time (MySQL stores its zero date).
fn vitals_date(text: &str) -> Option<String> {
    let mut digits: String = text
        .chars()
        .filter(|c| !matches!(c, '-' | ':' | ' '))
        .collect();
    while digits.len() < 14 {
        digits.push('0');
    }
    if digits.len() != 14 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = |r: std::ops::Range<usize>| digits[r].parse::<u32>().unwrap_or(0);
    let (year, month, day) = (n(0..4), n(4..6), n(6..8));
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if year == 0 || day == 0 || day > days || n(8..10) > 23 || n(10..12) > 59 || n(12..14) > 59 {
        return None;
    }
    Some(format!(
        "{}-{}-{} {}:{}:{}",
        &digits[0..4],
        &digits[4..6],
        &digits[6..8],
        &digits[8..10],
        &digits[10..12],
        &digits[12..14]
    ))
}

/// Ramsey's `Uuid::fromString` check: 8-4-4-4-12 hex digits, after taking
/// out `urn:`, `uuid:` and braces.
fn ramsey_uuid(text: &str) -> bool {
    let mut s = text.to_owned();
    for strip in ["urn:", "uuid:", "URN:", "UUID:", "{", "}"] {
        s = s.replace(strip, "");
    }
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(p, n)| p.len() == n && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The values `FormVitals::populate_array` and `get_data_for_save` make of
/// `data` (a later key of a setter, which matches any case, wins), with
/// `forced` (`pid`, and on update `date` and `activity`) set last, as
/// [`vitals::SAVED`] orders them.
fn saved_values(data: &Map<String, Value>, forced: &[(&str, Value)]) -> [Option<String>; 24] {
    let mut values: [Option<String>; 24] = Default::default();
    let slot = |name: &str| vitals::SAVED.iter().position(|c| *c == name);
    let entries = data
        .iter()
        .filter(|(k, _)| !forced.iter().any(|(f, _)| k.eq_ignore_ascii_case(f)))
        .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
        .chain(forced.iter().map(|(k, v)| ((*k).to_owned(), v.clone())));
    for (key, value) in entries {
        if !numeric(&value) && empty(&value) {
            continue;
        }
        let Some(index) = slot(&key) else {
            continue;
        };
        let text = php_string(&value);
        values[index] = match key.as_str() {
            "date" => text.as_deref().and_then(vitals_date),
            "pid" | "activity" => {
                if numeric(&value) && !empty(&value) {
                    text
                } else {
                    continue;
                }
            }
            "user" | "groupname" | "note" => {
                if empty(&value) {
                    continue;
                }
                text
            }
            "temp_method" | "bmi_status" => text,
            "oxygen_flow_rate"
            | "inhaled_oxygen_concentration"
            | "ped_weight_height"
            | "ped_bmi"
            | "ped_head_circ" => {
                if numeric(&value) {
                    text
                } else {
                    Some("0".to_owned())
                }
            }
            _ => {
                if numeric(&value) {
                    text
                } else {
                    continue;
                }
            }
        };
    }
    values
}

/// `validateVital` (`AP6.60`): the fields, or the answer as
/// [`crate::api_soap`]'s checks give it.
fn vitals_checked(body: &[u8]) -> Result<Map<String, Value>, Response> {
    let data = body_fields(body);
    let mut chains: Vec<Chain> = ["temp_method", "note", "BMI_status"]
        .iter()
        .map(|key| Chain::optional(key, vec![Rule::LengthBetween(1, 255)]))
        .collect();
    for key in [
        "bps",
        "bpd",
        "weight",
        "height",
        "temperature",
        "pulse",
        "respiration",
        "BMI",
        "waist_circ",
        "head_circ",
        "oxygen_saturation",
    ] {
        chains.push(Chain::optional(key, vec![Rule::Numeric]));
    }
    match validate(&chains, &data) {
        Err(_) => {
            let kind = ["temp_method", "note", "BMI_status"]
                .iter()
                .find_map(|key| match data.get(*key) {
                    Some(Value::Object(_)) => Some("stdClass"),
                    _ => None,
                })
                .unwrap_or("array");
            Err(failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("strlen(): Argument #1 ($string) must be of type string, {kind} given"),
                0,
            ))
        }
        Ok(messages) if !messages.is_empty() => {
            Err((StatusCode::BAD_REQUEST, Json(Value::Object(messages))).into_response())
        }
        Ok(_) => Ok(data),
    }
}

/// The `500` `saveVitalDetails` ends in: a request's details set no
/// `vitals_column`, which may not be null.
fn details_refused(data: &Map<String, Value>) -> Option<Response> {
    let refused = match data.get("details") {
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        _ => false,
    };
    refused.then(|| {
        failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Insert failed. SQL error Column 'vitals_column' cannot be null Query: INSERT INTO \
             form_vital_details SET `form_id` = ?,`vitals_column` = ?,`interpretation_list_id` = ?,\
             `interpretation_option_id` = ?,`interpretation_codes` = ?,`interpretation_title` = ?,\
             `reason_code` = ?,`reason_description` = ?,`reason_status` = ?",
            0,
        )
    })
}

/// `POST /api/patient/:pid/encounter/:eid/vital` (`AP6.60`), by the user
/// `username`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn create(
    conn: &mut PgConnection,
    username: &str,
    (pid, eid): (&str, &str),
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    let data = match vitals_checked(body) {
        Ok(data) => data,
        Err(answer) => return Ok(answer),
    };
    let uuid = data
        .iter()
        .filter(|(k, v)| k.eq_ignore_ascii_case("uuid") && !empty(v))
        .filter_map(|(_, v)| php_string(v))
        .next_back();
    if let Some(uuid) = uuid.filter(|u| !ramsey_uuid(u)) {
        return Ok(failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("Invalid UUID string: {uuid}"),
            0,
        ));
    }
    let (now, _) = openemr_db::patients::now(conn).await?;
    let mut values = saved_values(&data, &[("pid", Value::String(pid.to_owned()))]);
    let dated = data
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("date") && !empty(v));
    if !dated {
        values[0] = Some(now);
    }
    if values[4].is_none() {
        values[4] = Some("1".to_owned());
    }
    let form = vitals::VitalsForm {
        encounter: stored_int(eid),
        pid: values[1].as_deref().map(stored_int),
        user: username.to_owned(),
        group: openemr_db::encounters::group_of(conn, username)
            .await?
            .unwrap_or_default(),
    };
    let (vid, fid) = vitals::insert(conn, &values, &form).await?;
    if let Some(refused) = details_refused(&data) {
        return Ok(refused);
    }
    Ok((StatusCode::CREATED, Json(json!({ "vid": vid, "fid": fid }))).into_response())
}

/// `PUT /api/patient/:pid/encounter/:eid/vital/:vid` (`AP6.61`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn update(
    conn: &mut PgConnection,
    (pid, eid, vid): (&str, &str, &str),
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    let data = match vitals_checked(body) {
        Ok(data) => data,
        Err(answer) => return Ok(answer),
    };
    let metric = metric_units(conn).await?;
    let found = vitals::records(vitals::rows(conn, By::Form(vid)).await?, metric)
        .into_iter()
        .next()
        .filter(|r| loosely_equal(r.get("eid"), eid) && loosely_equal(r.get("pid"), pid));
    let Some(record) = found else {
        return Ok(nothing());
    };
    let id = record.get("id").and_then(Value::as_i64).unwrap_or_default();
    let (now, _) = openemr_db::patients::now(conn).await?;
    let values = saved_values(
        &data,
        &[
            ("date", Value::String(now)),
            ("activity", json!(1)),
            ("pid", Value::String(pid.to_owned())),
        ],
    );
    vitals::update(conn, id, &values).await?;
    if let Some(refused) = details_refused(&data) {
        return Ok(refused);
    }
    Ok(Json(json!({ "vid": vid })).into_response())
}

#[cfg(test)]
mod tests {
    use super::{loosely_equal, ramsey_uuid, saved_values, vitals_date};
    use serde_json::{Value, json};

    #[test]
    fn dates_are_read_as_set_date_and_mysql_read_them() {
        assert_eq!(
            vitals_date("2025-03-01 08:00").as_deref(),
            Some("2025-03-01 08:00:00")
        );
        assert_eq!(vitals_date("20250229").as_deref(), None);
        assert_eq!(
            vitals_date("2024-02-29").as_deref(),
            Some("2024-02-29 00:00:00")
        );
        assert_eq!(vitals_date("2025-03-01T08:00"), None);
    }

    #[test]
    fn uuids_are_checked_as_ramsey_checks_them() {
        assert!(ramsey_uuid("{00000000-0000-4000-8000-000000009801}"));
        assert!(!ramsey_uuid("nope"));
        assert!(!ramsey_uuid("00000000000040008000000000009801"));
    }

    #[test]
    fn values_are_saved_as_form_vitals_saves_them() {
        let Value::Object(data) = json!({"BPS": 120.5, "bps": "abc", "note": "0", "ped_bmi": "x",
            "oxygen_flow_rate": "", "BMI_status": 5, "activity": 0, "user": "u"})
        else {
            unreachable!()
        };
        let values = saved_values(&data, &[("pid", json!("9801"))]);
        let at = |c: &str| {
            values[openemr_db::vitals::SAVED
                .iter()
                .position(|s| *s == c)
                .unwrap()]
            .clone()
        };
        assert_eq!(at("bps").as_deref(), Some("120.5"));
        assert_eq!(at("note"), None);
        assert_eq!(at("ped_bmi").as_deref(), Some("0"));
        assert_eq!(at("oxygen_flow_rate"), None);
        assert_eq!(at("bmi_status").as_deref(), Some("5"));
        assert_eq!(at("activity"), None);
        assert_eq!(at("pid").as_deref(), Some("9801"));
        assert_eq!(at("user").as_deref(), Some("u"));
    }

    #[test]
    fn path_values_compare_as_php_compares_them() {
        assert!(loosely_equal(Some(&json!(98011)), "98011"));
        assert!(loosely_equal(Some(&json!(98011)), "098011"));
        assert!(!loosely_equal(Some(&json!(98011)), "98011x"));
        assert!(!loosely_equal(Some(&json!(null)), "0"));
    }
}
