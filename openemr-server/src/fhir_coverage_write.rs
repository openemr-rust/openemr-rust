//! `POST /fhir/Coverage` and `PUT /fhir/Coverage/:uuid` (`spec/fhir`
//! `FH7.275`–`FH7.279`): `FhirGenericRestController` (8.6.0), then
//! `FhirCoverageService` (`src/Services/FHIR/FhirCoverageService.php`) and
//! `InsuranceService` (`src/Services/InsuranceService.php`), an
//! `insurance_data` row.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::insurance_policies::{self as policies, Record};
use openemr_db::login::global;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api_insurance_policies::{stored_change, stored_new};
use crate::fhir_coverage;
use crate::fhir_encounter::Asking;
use crate::fhir_generic_write::{
    checked, fhir_address, first_code, matched, member, partial_date, reference_uuid, safe_error,
    stored, string, uuid_text,
};
use crate::fhir_patient_write::{invalid, items};
use crate::fhir_write::outcome;

/// The members `FHIRCoverage` has, with those of `FHIRDomainResource` and
/// `FHIRResource` (`FH7.275`).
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
    "status",
    "type",
    "policyHolder",
    "subscriber",
    "subscriberId",
    "beneficiary",
    "dependent",
    "relationship",
    "period",
    "payor",
    "class",
    "order",
    "network",
    "costToBeneficiary",
    "subrogation",
    "contract",
];

/// The members whose constructor takes only a list (`FH7.275`).
const LISTS: [&str; 8] = [
    "identifier",
    "payor",
    "class",
    "costToBeneficiary",
    "contract",
    "contained",
    "extension",
    "modifierExtension",
];

/// The patient's columns that fill a subscriber who is the patient
/// (`applyDefaults`, `FH7.277`).
const SUBSCRIBER: [(&str, &str); 12] = [
    ("subscriber_fname", "fname"),
    ("subscriber_mname", "mname"),
    ("subscriber_lname", "lname"),
    ("subscriber_DOB", "to_char(dob, 'YYYY-MM-DD')"),
    ("subscriber_sex", "sex"),
    ("subscriber_street", "street"),
    ("subscriber_city", "city"),
    ("subscriber_state", "state"),
    ("subscriber_postal_code", "postal_code"),
    ("subscriber_country", "country_code"),
    ("subscriber_phone", "phone_home"),
    ("subscriber_ss", "ss"),
];

/// What `parseFhirResource` reads (`FH7.276`): the record's fields, the
/// patient's and the insurer's uuids, and the status given.
#[derive(Default)]
struct Parsed {
    fields: Record,
    puuid: Option<String>,
    insurer: Option<String>,
    status: Option<String>,
}

/// `toDbPeriodEndDate`: a year ends on 31 December and a month on its
/// last day.
async fn period_end(
    conn: &mut PgConnection,
    value: Option<&Value>,
) -> Result<Result<Option<String>, String>, openemr_db::Error> {
    let day = match partial_date(value, "Coverage.period.end") {
        Ok(Some(day)) => day,
        Ok(None) => return Ok(Ok(None)),
        Err(why) => return Ok(Err(why)),
    };
    let text = value.and_then(Value::as_str).unwrap_or_default().trim();
    Ok(Ok(Some(match matched(text) {
        Some((year, None, ..)) => format!("{year:04}-12-31"),
        Some((year, Some(month), None, _)) => sqlx::query_scalar(
            "SELECT to_char(make_date($1, $2, 1) + interval '1 month' - interval '1 day', 'YYYY-MM-DD')",
        )
        .bind(i32::try_from(year).unwrap_or_default())
        .bind(i32::try_from(month).unwrap_or_default())
        .fetch_one(&mut *conn)
        .await?,
        _ => stored(conn, day, false).await?,
    })))
}

/// A number as PHP's `is_numeric` and `(int)` read it.
fn whole(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(trunc)),
        Value::String(s) => s
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .map(trunc),
        _ => None,
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "PHP's (int) truncates, and saturates as the cast does"
)]
fn trunc(value: f64) -> i64 {
    value.trunc() as i64
}

/// `(string)` of a number PHP's `is_numeric` takes.
fn numeric_text(value: &Value) -> Option<String> {
    match value {
        Value::Number(n) => Some(
            n.as_f64()
                .filter(|f| f.fract() == 0.0 && n.is_f64())
                .map_or_else(|| n.to_string(), |f| format!("{f:.0}")),
        ),
        Value::String(s) if s.trim().parse::<f64>().is_ok_and(f64::is_finite) => Some(s.clone()),
        _ => None,
    }
}

/// `FhirCoverageService::parseFhirResource` (`FH7.276`); what it throws.
async fn parsed(
    conn: &mut PgConnection,
    body: &Value,
    fhir: &str,
) -> Result<Result<Parsed, String>, openemr_db::Error> {
    let at = |key: &str| member(Some(body), key);
    let mut out = Parsed::default();
    let fields = &mut out.fields;
    let reference = |value: Option<&Value>, kind: &str| {
        string(value, "reference")
            .and_then(|r| reference_uuid(r, kind, fhir))
            .filter(|u| uuid_text(u))
    };
    out.puuid = reference(at("beneficiary"), "Patient");
    out.insurer = reference(items(at("payor")).first().copied(), "Organization");
    if let Some(Value::String(number)) = at("subscriberId")
        && !number.is_empty()
    {
        fields.insert("policy_number".into(), json!(number));
    }
    if let Some(code) = first_code(at("relationship")) {
        fields.insert("subscriber_relationship".into(), json!(code));
    }
    if let Some(order) = at("order").and_then(whole) {
        let kind = match order {
            2 => "secondary",
            3 => "tertiary",
            _ => "primary",
        };
        fields.insert("type".into(), json!(kind));
    }
    let period = at("period").filter(|p| p.is_object() || p.is_array());
    match partial_date(member(period, "start"), "Coverage.period.start") {
        Ok(Some(day)) => {
            let date = stored(conn, day, false).await?;
            fields.insert("date".into(), json!(date));
        }
        Ok(None) => {}
        Err(why) => return Ok(Err(why)),
    }
    let end = match period_end(conn, member(period, "end")).await? {
        Ok(end) => end,
        Err(why) => return Ok(Err(why)),
    };
    if period.is_some() {
        fields.insert("date_end".into(), json!(end));
    }
    for class in items(at("class")) {
        let value = match member(Some(class), "value") {
            Some(Value::String(v)) if !v.is_empty() => v,
            _ => continue,
        };
        match first_code(member(Some(class), "type")) {
            Some("group") => fields.insert("group_number".into(), json!(value)),
            Some("plan") => fields.insert("plan_name".into(), json!(value)),
            _ => None,
        };
    }
    out.status = string(Some(body), "status").map(str::to_owned);
    for cost in items(at("costToBeneficiary")) {
        if !cost.is_object() && !cost.is_array()
            || first_code(member(Some(cost), "type")) != Some("copay")
        {
            continue;
        }
        if let Some(copay) =
            member(member(Some(cost), "valueMoney"), "value").and_then(numeric_text)
        {
            out.fields.insert("copay".into(), json!(copay));
            break;
        }
    }
    Ok(Ok(out))
}

/// `determineStatus`: from the dates, against today.
async fn derived(
    conn: &mut PgConnection,
    fields: &Record,
) -> Result<&'static str, openemr_db::Error> {
    let text = |key: &str| match fields.get(key) {
        Some(Value::String(s)) if !s.is_empty() && s != "0" => Some(s.clone()),
        _ => None,
    };
    let Some(start) = text("date") else {
        return Ok("active");
    };
    let today: String = sqlx::query_scalar("SELECT to_char(CURRENT_DATE, 'YYYY-MM-DD')")
        .fetch_one(&mut *conn)
        .await?;
    Ok(if start > today {
        "draft"
    } else if text("date_end").is_some_and(|end| end < today) {
        "cancelled"
    } else {
        "active"
    })
}

/// `validateStatusAgainstDates` (`FH7.277`): the refusal of a status the
/// dates do not give.
async fn status_refused(
    conn: &mut PgConnection,
    given: Option<&str>,
    fields: &Record,
) -> Result<Option<Response>, openemr_db::Error> {
    let Some(given) = given.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if given == "entered-in-error" {
        let text = "FHIR Coverage.status=\"entered-in-error\" is not writable; OpenEMR has no equivalent state.";
        return Ok(Some(invalid(&json!({ "status": text }))));
    }
    let derived = derived(conn, fields).await?;
    if given == derived {
        return Ok(None);
    }
    let text = format!(
        "FHIR Coverage.status='{given}' disagrees with the status derived from period dates \
         ('{derived}'). OpenEMR derives status from period.start / period.end at read time; \
         adjust the dates or omit status."
    );
    Ok(Some(invalid(&json!({ "status": text }))))
}

/// `resolveReferences` (`FH7.277`): the patient's pid and the insurer's
/// id set, or the refusal of one that names nothing.
async fn resolved(
    conn: &mut PgConnection,
    parsed: &mut Parsed,
) -> Result<Option<Response>, openemr_db::Error> {
    if let Some(puuid) = &parsed.puuid {
        let pid: Option<i64> =
            sqlx::query_scalar("SELECT pid::bigint FROM patient_data WHERE uuid = $1::uuid")
                .bind(puuid)
                .fetch_optional(&mut *conn)
                .await?;
        let Some(pid) = pid else {
            let text = format!("Patient reference could not be resolved: {puuid}");
            return Ok(Some(invalid(&json!({ "beneficiary": text }))));
        };
        parsed.fields.insert("pid".into(), json!(pid));
    }
    if let Some(insurer) = &parsed.insurer {
        let id: Option<i64> =
            sqlx::query_scalar("SELECT id::bigint FROM insurance_companies WHERE uuid = $1::uuid")
                .bind(insurer)
                .fetch_optional(&mut *conn)
                .await?;
        let Some(id) = id else {
            let text = format!(
                "Organization reference could not be resolved to an insurance company: {insurer}"
            );
            return Ok(Some(invalid(&json!({ "payor": text }))));
        };
        parsed.fields.insert("provider".into(), json!(id));
    }
    Ok(None)
}

/// `applyDefaults` (`FH7.277`): accepted assignment, no policy type, and
/// a subscriber who is the patient filled from the patient.
async fn defaults(conn: &mut PgConnection, fields: &mut Record) -> Result<(), openemr_db::Error> {
    for (key, value) in [("accept_assignment", "TRUE"), ("policy_type", "")] {
        if fields.get(key).is_none_or(Value::is_null) {
            fields.insert(key.into(), json!(value));
        }
    }
    let pid = fields.get("pid").and_then(Value::as_i64).filter(|p| *p > 0);
    let (Some(pid), Some("self")) = (
        pid,
        fields
            .get("subscriber_relationship")
            .and_then(Value::as_str),
    ) else {
        return Ok(());
    };
    let countries = global(conn, "country_list", "country").await?;
    for (key, column) in SUBSCRIBER {
        if fields.get(key).is_some_and(|v| !v.is_null()) {
            continue;
        }
        // Safe: the column is a constant; the pid is bound.
        let value: Option<Option<String>> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT trim({column}::text) FROM patient_data WHERE pid = $1 ORDER BY id LIMIT 1"
        )))
        .bind(pid)
        .fetch_optional(&mut *conn)
        .await?;
        let Some(value) = value.flatten().filter(|v| !v.is_empty()) else {
            continue;
        };
        if key == "subscriber_country"
            && (countries.is_empty() || !policies::listed(conn, &countries, &value).await?)
        {
            continue;
        }
        fields.insert(key.into(), json!(value));
    }
    Ok(())
}

/// The body checked and parsed; the `400` for what fails.
async fn read(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Result<Parsed, Response>, openemr_db::Error> {
    if let Err(refused) = checked(body, ("Coverage", &MEMBERS, &LISTS)) {
        return Ok(Err(refused));
    }
    let fhir = fhir_address(conn).await?;
    Ok(parsed(conn, &Value::Object(body.clone()), &fhir)
        .await?
        .map_err(|_| safe_error(StatusCode::BAD_REQUEST, "invalid", "Invalid FHIR resource")))
}

/// `POST /fhir/Coverage` (`FH7.278`): the policy as the standard API's
/// `GET` reads it (`AP6.103`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let mut parsed = match read(conn, body).await? {
        Ok(parsed) => parsed,
        Err(refused) => return Ok(refused),
    };
    if let Some(refused) = status_refused(conn, parsed.status.as_deref(), &parsed.fields).await? {
        return Ok(refused);
    }
    if let Some(refused) = resolved(conn, &mut parsed).await? {
        return Ok(refused);
    }
    let mut fields = parsed.fields;
    defaults(conn, &mut fields).await?;
    let pid = fields
        .get("pid")
        .and_then(Value::as_i64)
        .unwrap_or_default();
    Ok(match stored_new(conn, &fields, pid).await {
        Ok(Ok(record)) => (StatusCode::CREATED, Json(Value::Object(record))).into_response(),
        Ok(Err(messages)) => invalid(&messages),
        Err(refused) => refused,
    })
}

/// `PUT /fhir/Coverage/:uuid` (`FH7.279`): the policy changed, answered
/// as `GET /fhir/Coverage/:uuid` reads it.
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
    let mut parsed = match read(conn, body).await? {
        Ok(parsed) => parsed,
        Err(refused) => return Ok(refused),
    };
    if let Some(refused) = resolved(conn, &mut parsed).await? {
        return Ok(refused);
    }
    let stored_record = match Uuid::try_parse(id).ok().filter(|_| uuid_text(id)) {
        Some(uuid) => {
            // Every column is written back, so no other change may come
            // between this read and that write (`FH7.279`).
            policies::lock(conn, uuid).await?;
            policies::record(conn, uuid).await?
        }
        None => None,
    };
    let Some(mut fields) = stored_record else {
        return Ok(invalid(&json!({ "uuid": "Coverage not found" })));
    };
    let held = fields.get("pid").and_then(Value::as_i64);
    if let Some(asked) = parsed.fields.get("pid").and_then(Value::as_i64)
        && held.is_some_and(|held| held != asked)
    {
        let text = "Coverage.beneficiary does not match the stored coverage's patient";
        return Ok(invalid(&json!({ "beneficiary": text })));
    }
    fields.remove("id");
    fields.extend(parsed.fields);
    fields.insert("uuid".into(), json!(id));
    if let Some(refused) = status_refused(conn, parsed.status.as_deref(), &fields).await? {
        return Ok(refused);
    }
    defaults(conn, &mut fields).await?;
    let pid = fields
        .get("pid")
        .and_then(Value::as_i64)
        .unwrap_or_default();
    match stored_change(conn, &fields, pid).await {
        Ok(None) => fhir_coverage::one(conn, id, Asking::Staff(user)).await,
        Ok(Some(messages)) => Ok(invalid(&messages)),
        Err(refused) => Ok(refused),
    }
}

#[cfg(test)]
mod tests {
    use super::{numeric_text, whole};
    use serde_json::json;

    #[test]
    fn numbers_are_read_as_php_reads_them() {
        assert_eq!(whole(&json!(2)), Some(2));
        assert_eq!(whole(&json!("3")), Some(3));
        assert_eq!(whole(&json!(2.9)), Some(2));
        assert_eq!(whole(&json!("x")), None);
        assert_eq!(numeric_text(&json!(25.5)).as_deref(), Some("25.5"));
        assert_eq!(numeric_text(&json!(25)).as_deref(), Some("25"));
        assert_eq!(numeric_text(&json!(25.0)).as_deref(), Some("25"));
        assert_eq!(numeric_text(&json!("7.50")).as_deref(), Some("7.50"));
        assert_eq!(numeric_text(&json!(true)), None);
    }
}
