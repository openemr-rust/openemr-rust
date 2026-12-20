//! The standard API's appointment routes (`AP6.73`–`AP6.76`), as
//! OpenEMR's `AppointmentRestController` answers them
//! (`src/RestControllers/AppointmentRestController.php`).

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use openemr_db::appointments::{self, New};
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::api::server_error;
use crate::api_soap::nothing;
use crate::api_validate::{
    Chain, Rule, body_fields, is_numeric, mysql_number, php_string, validate,
};

/// Give uuids to the rows `AppointmentService` does when it is made
/// (`AP6.73`).
pub(crate) async fn prepare(conn: &mut PgConnection) -> Result<(), openemr_db::Error> {
    for table in [
        Table::Events,
        Table::PatientData,
        Table::Users,
        Table::Facility,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    Ok(())
}

/// `calendarPid`: trimmed, and digits without their leading zeros.
fn calendar_pid(pid: &str) -> String {
    let pid = pid.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0b']);
    if !digits(pid) {
        return pid.to_owned();
    }
    let plain = pid.trim_start_matches('0');
    if plain.is_empty() { "0" } else { plain }.to_owned()
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// A row as an unprepared MySQL query answers it: every value text.
fn as_text(row: Map<String, Value>) -> Value {
    Value::Object(
        row.into_iter()
            .map(|(name, value)| match value {
                Value::Number(n) => (name, Value::String(n.to_string())),
                other => (name, other),
            })
            .collect(),
    )
}

/// `GET /api/appointment` (no `pid`) and
/// `GET /api/patient/:pid/appointment` (`AP6.73`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    pid: Option<&str>,
    query: Option<&str>,
) -> Result<Response, openemr_db::Error> {
    let Ok(date) = day_asked(query) else {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "message": "date must be a day, written YYYY-MM-DD" })),
        )
            .into_response());
    };
    let date = date.as_deref();
    prepare(conn).await?;
    let rows: Vec<Value> = match pid.filter(|pid| *pid != "0") {
        None => appointments::list(conn, None, date)
            .await?
            .into_iter()
            .map(as_text)
            .collect(),
        Some(pid) => {
            let pid = calendar_pid(pid);
            if pid.is_empty() || pid == "0" {
                Vec::new()
            } else {
                appointments::list(conn, Some(&pid), date)
                    .await?
                    .into_iter()
                    .map(Value::Object)
                    .collect()
            }
        }
    };
    Ok(Json(rows).into_response())
}

/// The day of the query's last `date` (`AP6.130`): none when it is absent
/// or empty, `Err` when it is not a real day written `YYYY-MM-DD`.
fn day_asked(query: Option<&str>) -> Result<Option<String>, ()> {
    let Some(date) = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .filter(|(name, _)| name == "date")
        .last()
        .map(|(_, value)| value.into_owned())
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    let parts: Vec<&str> = date.split('-').collect();
    let [year, month, day] = parts[..] else {
        return Err(());
    };
    if year.len() != 4
        || month.len() != 2
        || day.len() != 2
        || !(digits(year) && digits(month) && digits(day))
    {
        return Err(());
    }
    let (year, month, day): (u32, u32, u32) = (
        year.parse().map_err(|_| ())?,
        month.parse().map_err(|_| ())?,
        day.parse().map_err(|_| ())?,
    );
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Err(()),
    };
    if year == 0 || day == 0 || day > days {
        return Err(());
    }
    Ok(Some(date))
}

/// `GET /api/visit_category` (`AP6.131`): the categories `username` may
/// give a new encounter, in a bare JSON array.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn visit_categories(
    conn: &mut PgConnection,
    username: &str,
) -> Result<Response, openemr_db::Error> {
    Ok(Json(appointments::visit_categories(conn, username).await?).into_response())
}

/// `GET /api/appointment/:eid` (`AP6.74`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(conn: &mut PgConnection, eid: &str) -> Result<Response, openemr_db::Error> {
    prepare(conn).await?;
    let found = appointments::one(conn, mysql_number(eid)).await?;
    Ok(found.map_or_else(nothing, |row| Json(vec![row]).into_response()))
}

fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({ "message": "record not found" })),
    )
        .into_response()
}

/// The integer value of numeric text, as PHP's `(int)` reads it.
fn whole(text: &str) -> f64 {
    mysql_number(text).trunc()
}

/// The appointment `eid` if it is patient `pid`'s (`AP6.74`).
async fn owned(
    conn: &mut PgConnection,
    pid: &str,
    eid: &str,
) -> Result<Option<Map<String, Value>>, openemr_db::Error> {
    let found = appointments::one(conn, mysql_number(eid)).await?;
    Ok(found.filter(|row| {
        let owner = row.get("pid").and_then(Value::as_f64);
        is_numeric(pid) && owner.is_some_and(|owner| (owner - whole(pid)).abs() < 0.5)
    }))
}

/// `GET /api/patient/:pid/appointment/:eid` (`AP6.74`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn patient_one(
    conn: &mut PgConnection,
    pid: &str,
    eid: &str,
) -> Result<Response, openemr_db::Error> {
    prepare(conn).await?;
    let found = owned(conn, pid, eid).await?;
    Ok(found.map_or_else(not_found, |row| Json(vec![row]).into_response()))
}

/// `DELETE /api/patient/:pid/appointment/:eid` (`AP6.76`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn delete(
    conn: &mut PgConnection,
    pid: &str,
    eid: &str,
) -> Result<Response, openemr_db::Error> {
    prepare(conn).await?;
    let gone = owned(conn, pid, eid).await?.is_some()
        && appointments::delete(conn, mysql_number(eid), whole(pid)).await?;
    Ok(if gone {
        Json(json!({ "message": "record deleted" })).into_response()
    } else {
        not_found()
    })
}

/// `AppointmentService::validate`'s chains (`AP6.75`), with what its two
/// callbacks found.
pub(crate) fn chains(aid_is_user: bool, pid_is_patient: bool) -> Vec<Chain> {
    let thrown = |passed, field: &str, kind: &str| {
        Rule::Thrown(
            passed,
            field.to_owned(),
            format!("{field} must be for a valid {kind}"),
        )
    };
    vec![
        Chain::required("pc_catid", vec![Rule::Numeric]),
        Chain::required("pc_title", vec![Rule::LengthBetween(2, 150)]),
        Chain::required("pc_duration", vec![Rule::Numeric]),
        Chain::required("pc_hometext", vec![Rule::IsString]),
        Chain::required("pc_apptstatus", vec![Rule::IsString]),
        Chain::required("pc_eventDate", vec![Rule::Date]),
        Chain::required("pc_startTime", vec![Rule::Length(5)]),
        Chain::required("pc_facility", vec![Rule::Numeric]),
        Chain::required("pc_billing_location", vec![Rule::Numeric]),
        Chain::optional(
            "pc_aid",
            vec![Rule::Numeric, thrown(aid_is_user, "pc_aid", "user")],
        ),
        Chain::optional("pid", vec![thrown(pid_is_patient, "pid", "patient")]),
        Chain::optional("pc_website", vec![Rule::IsString]),
    ]
}

/// The seconds into the day of `H:MM` or `HH:MM`; midnight otherwise
/// (`AP6.75`).
fn seconds_of(start: &str) -> i64 {
    let read = |text: &str| digits(text).then(|| text.parse::<i64>().ok()).flatten();
    start
        .trim()
        .split_once(':')
        .filter(|(h, m)| h.len() <= 2 && m.len() == 2)
        .and_then(|(h, m)| Some((read(h)?, read(m)?)))
        .filter(|&(h, m)| h <= 24 && m < 60)
        .map_or(0, |(h, m)| (h * 3600 + m * 60) % 86_400)
}

fn clock(seconds: i64) -> String {
    let s = seconds.rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// The row to insert from checked `data`.
pub(crate) fn new_appointment(data: &Map<String, Value>) -> New {
    let text = |key: &str| data.get(key).and_then(php_string);
    let cut = |key: &str, max: usize| text(key).map(|t| t.chars().take(max).collect::<String>());
    #[allow(
        clippy::cast_possible_truncation,
        reason = "MySQL rounds, and outside strict mode stops at the column's limit; \
                  a float cast to an integer in Rust saturates the same way"
    )]
    let number = |key: &str| mysql_number(&text(key).unwrap_or_default()).round() as i64;
    let small = |key: &str| {
        i16::try_from(number(key).clamp(i16::MIN.into(), i16::MAX.into())).unwrap_or_default()
    };
    let int = |key: &str| {
        i32::try_from(number(key).clamp(i32::MIN.into(), i32::MAX.into())).unwrap_or_default()
    };
    let start = seconds_of(&text("pc_startTime").unwrap_or_default());
    #[allow(
        clippy::cast_possible_truncation,
        reason = "PHP's interval takes the whole seconds; the cast saturates as MySQL does"
    )]
    let length = mysql_number(&text("pc_duration").unwrap_or_default()).trunc() as i64;
    New {
        pid: calendar_pid(&text("pid").unwrap_or_default()),
        catid: int("pc_catid"),
        title: cut("pc_title", 150).unwrap_or_default(),
        duration: number("pc_duration"),
        hometext: text("pc_hometext").unwrap_or_default(),
        date: text("pc_eventDate").unwrap_or_default(),
        apptstatus: cut("pc_apptstatus", 15).unwrap_or_default(),
        start: clock(start),
        end: clock(start.saturating_add(length % 86_400)),
        facility: int("pc_facility"),
        billing_location: small("pc_billing_location"),
        aid: cut("pc_aid", 30),
        website: cut("pc_website", 255),
    }
}

/// `POST /api/patient/:pid/appointment` (`AP6.75`), by the user
/// `username`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn create(
    conn: &mut PgConnection,
    username: &str,
    pid: &str,
    body: &[u8],
) -> Result<Response, openemr_db::Error> {
    prepare(conn).await?;
    let mut data = body_fields(body);
    data.insert("pid".to_owned(), Value::String(pid.to_owned()));
    let aid = data.get("pc_aid").and_then(php_string).unwrap_or_default();
    let aid_is_user = appointments::user_exists(conn, mysql_number(&aid)).await?;
    let plain = calendar_pid(pid);
    let pid_is_patient =
        digits(&plain) && appointments::patient_exists(conn, mysql_number(&plain)).await?;
    let Ok(messages) = validate(&chains(aid_is_user, pid_is_patient), &data) else {
        return Ok(server_error());
    };
    if !messages.is_empty() {
        return Ok((StatusCode::BAD_REQUEST, Json(Value::Object(messages))).into_response());
    }
    let eid = appointments::insert(conn, username, &new_appointment(&data)).await?;
    Ok(Json(json!({ "id": eid })).into_response())
}

#[cfg(test)]
mod tests {
    use super::{calendar_pid, chains, clock, new_appointment, seconds_of};
    use crate::api_validate::{body_fields, validate};

    #[test]
    fn a_pid_is_reduced_as_openemr_reduces_it() {
        assert_eq!(calendar_pid(" 009802\n"), "9802");
        assert_eq!(calendar_pid("00"), "0");
        assert_eq!(calendar_pid("9802x"), "9802x");
        assert_eq!(calendar_pid("  "), "");
    }

    #[test]
    fn times_stay_within_a_day() {
        assert_eq!(clock(seconds_of("09:30")), "09:30:00");
        assert_eq!(clock(seconds_of(" 9:30")), "09:30:00");
        assert_eq!(clock(seconds_of("ab:cd")), "00:00:00");
        assert_eq!(clock(seconds_of("23:59") + 900), "00:14:00");
    }

    #[test]
    fn a_body_is_checked_with_openemrs_messages() {
        let data = body_fields(br#"{"pc_startTime": "9:30", "pc_aid": "7", "pc_hometext": 1}"#);
        let messages = validate(&chains(false, true), &data).expect("readable");
        assert_eq!(
            messages["pc_startTime"]["Length::TOO_SHORT"],
            "pc startTime is too short and must be 5 characters long"
        );
        assert_eq!(
            messages["pc_aid"]["pc_aid"],
            "pc_aid must be for a valid user"
        );
        assert_eq!(
            messages["pc_hometext"]["IsString::NOT_A_STRING"],
            "pc hometext must be a string"
        );
        assert!(messages.contains_key("pc_catid"));
    }

    #[test]
    fn values_are_cut_and_bounded_as_mysql_stores_them() {
        let data = body_fields(
            br#"{"pid": "09802", "pc_billing_location": 99999, "pc_duration": "60",
                 "pc_startTime": "23:59", "pc_apptstatus": "abcdefghijklmnop"}"#,
        );
        let new = new_appointment(&data);
        assert_eq!(new.pid, "9802");
        assert_eq!(new.billing_location, i16::MAX);
        assert_eq!(new.end, "00:00:00");
        assert_eq!(new.apptstatus.len(), 15);
        assert_eq!(new.aid, None);
    }
}
