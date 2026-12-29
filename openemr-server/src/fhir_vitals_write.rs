//! The vital-signs `Observation` write (`spec/fhir` `FH7.293`–`FH7.296`):
//! `FhirObservationVitalsService::parseFhirResource`,
//! `insertOpenEMRRecord` and `updateOpenEMRRecord`
//! (`src/Services/FHIR/Observation/FhirObservationVitalsService.php`),
//! `VitalsStorageUnits` and `VitalsService::saveVitalsArray`, a
//! `form_vitals` row and its `Vitals` form.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::encounters;
use openemr_db::fhir_vitals::{self, Source};
use serde_json::{Map, Value, json};
use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

use crate::fhir_encounter::Asking;
use crate::fhir_generic_write::{
    codings, db_date, fhir_address, member, outcome_internal, reference_uuid, stored, string,
    uuid_text,
};
use crate::fhir_observation;
use crate::fhir_patient_write::{invalid, items};

const LOINC: &str = "http://loinc.org";
const CATEGORIES: &str = "http://terminology.hl7.org/CodeSystem/observation-category";

/// Why a zero is refused.
const NON_POSITIVE: &str = "form_vitals records 0 as \"not recorded\", so a zero or negative value would read back as missing";

/// A stored column: its name, its unit, and the largest value taken.
type Column = (&'static str, &'static str, f64);

/// `VITALS_WRITE_COLUMNS`: the columns each code stores, the first the
/// one `valueQuantity` fills.
fn columns(code: &str) -> Option<&'static [Column]> {
    const OXIMETRY: &[Column] = &[
        ("oxygen_saturation", "%", 100.0),
        ("oxygen_flow_rate", "L/min", 100.0),
        ("inhaled_oxygen_concentration", "%", 100.0),
    ];
    Some(match code {
        "9279-1" => &[("respiration", "/min", 200.0)],
        "8867-4" => &[("pulse", "/min", 500.0)],
        "8310-5" => &[("temperature", "degF", 120.0)],
        "8302-2" => &[("height", "in", 120.0)],
        "9843-4" => &[("head_circ", "in", 40.0)],
        "29463-7" => &[("weight", "lb", 2000.0)],
        "85354-9" => &[("bps", "mm[Hg]", 400.0), ("bpd", "mm[Hg]", 300.0)],
        "59408-5" | "2708-6" => OXIMETRY,
        "8289-1" => &[("ped_head_circ", "%", 100.0)],
        "59576-9" => &[("ped_bmi", "%", 100.0)],
        "77606-2" => &[("ped_weight_height", "%", 100.0)],
        _ => return None,
    })
}

/// `VITALS_UNWRITABLE_CODES`.
fn unwritable(code: &str) -> Option<&'static str> {
    Some(match code {
        "85353-1" => {
            "the vital signs panel is assembled from its members on read; post the individual vital signs instead"
        }
        "39156-5" => "BMI is derived from height and weight; post those instead",
        "96607-7" => "average blood pressure is calculated across encounters and is not stored",
        "8327-9" => "temperature location is recorded with the temperature reading, not on its own",
        _ => return None,
    })
}

/// `VITALS_COMPONENT_COLUMNS`.
fn component_column(code: &str) -> Option<&'static str> {
    Some(match code {
        "8480-6" => "bps",
        "8462-4" => "bpd",
        "2708-6" => "oxygen_saturation",
        "3151-8" => "oxygen_flow_rate",
        "3150-0" => "inhaled_oxygen_concentration",
        _ => return None,
    })
}

/// PHP's `round($value, 6)`.
fn round6(value: f64) -> f64 {
    (value * 1e6).round() / 1e6
}

/// `VitalsStorageUnits::convert`: `value` in `from` as the storage unit
/// `to`, or `None` when it cannot be.
fn convert(value: f64, from: &str, to: &str) -> Option<f64> {
    let from = from.trim().to_lowercase();
    let from = match from.as_str() {
        "[lb_av]" | "lbs" | "lb_av" | "pound" | "pounds" => "lb",
        "[in_i]" | "[in_us]" | "inch" | "inches" => "in",
        "[degf]" | "f" | "deg f" | "°f" => "degf",
        "cel" | "c" | "degc" | "deg c" | "°c" => "cel",
        "kilogram" | "kilograms" => "kg",
        "centimeter" | "centimeters" | "centimetre" | "centimetres" => "cm",
        "1/min" | "bpm" | "beats/min" | "breaths/min" => "/min",
        "%%" => "%",
        other => other,
    };
    let to = to.to_lowercase();
    if from == to {
        return Some(value);
    }
    match (from, to.as_str()) {
        ("kg", "lb") => Some(round6(value * 2.204_622_621_85)),
        ("g", "lb") => Some(round6((value / 1000.0) * 2.204_622_621_85)),
        ("cm", "in") => Some(round6(value / 2.54)),
        ("m", "in") => Some(round6((value * 100.0) / 2.54)),
        ("cel", "degf") => Some(round6(((9.0 / 5.0) * value) + 32.0)),
        _ => None,
    }
}

/// PHP's text of a float.
fn php_float(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else {
        format!("{value}")
    }
}

/// `readQuantity`: a number and its unit (`code`, else `unit`).
fn quantity(value: Option<&Value>) -> Option<(f64, String)> {
    let number = match member(value, "value")? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite())?,
        _ => return None,
    };
    let unit = string(value, "code")
        .or_else(|| string(value, "unit"))
        .unwrap_or_default();
    Some((number, unit.to_owned()))
}

/// The codes of a concept's codings of `system`.
fn codes_of(concept: Option<&Value>, system: &str) -> Vec<String> {
    codings(concept)
        .into_iter()
        .filter(|coding| string(Some(coding), "system") == Some(system))
        .filter_map(|coding| string(Some(coding), "code").map(str::to_owned))
        .collect()
}

/// A stored value checked against its column (`FH7.294`); `what` names it.
fn checked_value(
    value: f64,
    unit: &str,
    (_, storage, max): Column,
    what: &str,
    field: &'static str,
) -> Result<f64, (&'static str, String)> {
    let Some(converted) = convert(value, unit, storage) else {
        return Err((
            field,
            format!("{what} has unit \"{unit}\" which cannot be converted to \"{storage}\""),
        ));
    };
    if converted <= 0.0 {
        return Err((
            field,
            format!("{what} must be greater than zero; {NON_POSITIVE}"),
        ));
    }
    if converted > max {
        return Err((
            field,
            format!(
                "{what} is above the largest value accepted ({} {storage})",
                php_float(max)
            ),
        ));
    }
    Ok(converted)
}

/// What `parseFhirResource` makes of a vital sign (`FH7.294`).
#[derive(Debug)]
pub(crate) struct Reading {
    code: String,
    puuid: String,
    euuid: String,
    date: String,
    values: Vec<(&'static str, f64)>,
}

/// The values the body gives for `code`'s columns.
fn values(
    body: &Value,
    code: &str,
    spec: &'static [Column],
) -> Result<Vec<(&'static str, f64)>, (&'static str, String)> {
    let mut out: Vec<(&'static str, f64)> = Vec::new();
    let mut put = |column: &'static str, value: f64| {
        if let Some(slot) = out.iter_mut().find(|(c, _)| *c == column) {
            slot.1 = value;
        } else {
            out.push((column, value));
        }
    };
    for component in items(member(Some(body), "component"))
        .into_iter()
        .filter(|c| c.is_object())
    {
        let found = codes_of(member(Some(component), "code"), LOINC)
            .into_iter()
            .find_map(|c| component_column(&c).map(|column| (c, column)));
        let Some((component_code, column)) = found else {
            continue;
        };
        let Some(spec_column) = spec.iter().find(|(c, ..)| *c == column).copied() else {
            continue;
        };
        let Some((value, unit)) = quantity(member(Some(component), "valueQuantity")) else {
            continue;
        };
        let what = format!("Observation.component \"{component_code}\"");
        put(
            column,
            checked_value(value, &unit, spec_column, &what, "component")?,
        );
    }
    let given = quantity(member(Some(body), "valueQuantity"));
    if given.is_some() && code == "85354-9" {
        return Err(("valueQuantity", "Observation.valueQuantity is not used for blood pressure; send the systolic and diastolic values in Observation.component".to_owned()));
    }
    if let Some((value, unit)) = given {
        let first = spec[0];
        put(
            first.0,
            checked_value(
                value,
                &unit,
                first,
                "Observation.valueQuantity",
                "valueQuantity",
            )?,
        );
    }
    if out.is_empty() {
        return Err((
            "value",
            format!(
                "Observation for code \"{code}\" carries no value OpenEMR can store; expected valueQuantity or a recognized component"
            ),
        ));
    }
    Ok(out)
}

/// `parseFhirResource` (`FH7.294`): the reading, or the field and message
/// refusing it.
async fn reading(
    conn: &mut PgConnection,
    body: &Value,
) -> Result<Result<Reading, (&'static str, String)>, openemr_db::Error> {
    let at = |key: &str| member(Some(body), key);
    let loinc = codes_of(at("code"), LOINC);
    let Some(first) = loinc.first() else {
        return Ok(Err((
            "code",
            format!(
                "Observation.code has no coding from {LOINC}; vital signs are identified by their LOINC code"
            ),
        )));
    };
    let code = loinc
        .iter()
        .find(|c| columns(c).is_some() || unwritable(c).is_some())
        .unwrap_or(first)
        .clone();
    let vital = items(at("category"))
        .into_iter()
        .filter(|c| c.is_object())
        .any(|concept| {
            codes_of(Some(concept), CATEGORIES)
                .iter()
                .any(|c| c == "vital-signs")
        });
    if !vital {
        return Ok(Err((
            "category",
            format!(
                "Observation.category must include \"vital-signs\" from {CATEGORIES} to be written as a vital sign"
            ),
        )));
    }
    if let Some(reason) = unwritable(&code) {
        return Ok(Err((
            "code",
            format!("Observation.code \"{code}\" cannot be written: {reason}"),
        )));
    }
    let Some(spec) = columns(&code) else {
        return Ok(Err((
            "code",
            format!("Observation.code \"{code}\" is not a vital sign OpenEMR can store"),
        )));
    };
    let fhir = fhir_address(conn).await?;
    let reference = |key: &str, kind: &str| {
        string(at(key), "reference")
            .and_then(|r| reference_uuid(r, kind, &fhir))
            .filter(|u| uuid_text(u))
    };
    let Some(puuid) = reference("subject", "Patient") else {
        return Ok(Err((
            "subject",
            "Observation.subject must reference a Patient (FHIR R4 vital signs profile 1..1)"
                .to_owned(),
        )));
    };
    let Some(euuid) = reference("encounter", "Encounter") else {
        return Ok(Err(("encounter", "Observation.encounter must reference an Encounter; vitals are stored as an encounter form".to_owned())));
    };
    let date = match db_date(at("effectiveDateTime"), "Observation.effectiveDateTime") {
        Ok(Some(day)) => stored(conn, day, true).await?,
        Ok(None) => return Ok(Err(("effectiveDateTime", "Observation.effectiveDateTime is required; it identifies the vitals reading being written".to_owned()))),
        Err(why) => return Ok(Err(("effectiveDateTime", why))),
    };
    Ok(values(body, &code, spec).map(|values| Reading {
        code,
        puuid,
        euuid,
        date,
        values,
    }))
}

/// `resolveVitalsWriteContext` (`FH7.295`): the patient and the
/// encounter number, or the refusal.
async fn context(
    conn: &mut PgConnection,
    reading: &Reading,
) -> Result<Result<(i64, i64), Response>, openemr_db::Error> {
    let pid: Option<i64> =
        sqlx::query_scalar("SELECT pid::bigint FROM patient_data WHERE uuid = $1::uuid")
            .bind(&reading.puuid)
            .fetch_optional(&mut *conn)
            .await?;
    let Some(pid) = pid else {
        let why = format!("Patient reference could not be resolved: {}", reading.puuid);
        return Ok(Err(invalid(&json!({ "subject": why }))));
    };
    let visit: Option<(i64, i64)> = sqlx::query_as(
        "SELECT fe.encounter::bigint, fe.pid::bigint FROM form_encounter fe WHERE fe.uuid = $1::uuid \
           AND NOT EXISTS (SELECT 1 FROM forms f WHERE f.encounter = fe.encounter \
             AND f.pid = fe.pid AND f.formdir COLLATE openemr_ci = 'newpatient' AND f.deleted <> 0) LIMIT 1",
    )
    .bind(&reading.euuid)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((encounter, owner)) = visit else {
        let why = format!(
            "Encounter reference could not be resolved: {}",
            reading.euuid
        );
        return Ok(Err(invalid(&json!({ "encounter": why }))));
    };
    if owner != pid {
        let why = "Encounter does not belong to the patient named in Observation.subject";
        return Ok(Err(invalid(&json!({ "encounter": why }))));
    }
    Ok(Ok((pid, encounter)))
}

/// Update only the named patient's vitals (`FH7.295`–`FH7.296`).
async fn set_values(
    conn: &mut PgConnection,
    id: i64,
    pid: i64,
    values: &[(&'static str, f64)],
) -> Result<(), openemr_db::Error> {
    for (column, value) in values {
        let cast = if matches!(*column, "bps" | "bpd") {
            ""
        } else {
            "::numeric"
        };
        // Safe: the column is a constant of [`columns`]; values are bound.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE form_vitals SET \"{column}\" = $1{cast}, last_updated = LOCALTIMESTAMP(0) WHERE pid = $2 AND id = $3 RETURNING id"
        )))
        .bind(php_float(*value))
        .bind(pid)
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    }
    Ok(())
}

/// What a create came to.
enum Saved {
    Row(Uuid),
    Conflict(Uuid),
}

/// The vitals row of the reading's encounter and time, made or filled
/// (`FH7.295`).
async fn save(
    conn: &mut PgConnection,
    user: &str,
    reading: &Reading,
    (pid, encounter): (i64, i64),
) -> Result<Saved, openemr_db::Error> {
    let mut tx = conn.begin().await?;
    // One reading of an encounter at a time (`FH7.295`): measurements sent
    // together would else each make a row, or miss a value just recorded.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('form_vitals', $1))")
        .bind(encounter)
        .execute(&mut *tx)
        .await?;
    let existing: Option<(i64, Uuid)> = sqlx::query_as(
        "SELECT v.id::bigint, v.uuid FROM form_vitals v \
           JOIN forms f ON f.form_id = v.id AND f.pid = v.pid \
             AND f.formdir COLLATE openemr_ci = 'vitals' \
         WHERE f.encounter = $1 AND f.pid = $2 \
           AND to_char(v.date, 'YYYY-MM-DD HH24:MI:SS') = $3 \
           AND (f.deleted IS NULL OR f.deleted = 0) ORDER BY v.id LIMIT 1",
    )
    .bind(encounter)
    .bind(pid)
    .bind(&reading.date)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((id, uuid)) = existing {
        for (column, _) in &reading.values {
            // Safe: the column is a constant of [`columns`].
            let held: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT \"{column}\"::text FROM form_vitals WHERE id = $1"
            )))
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
            let recorded =
                held.is_some_and(|h| !h.is_empty() && (h.trim().parse::<f64>() != Ok(0.0)));
            if recorded {
                return Ok(Saved::Conflict(uuid));
            }
        }
        set_values(&mut tx, id, pid, &reading.values).await?;
        tx.commit().await?;
        return Ok(Saved::Row(uuid));
    }
    let uuid = openemr_db::password::comb_uuid();
    let group = encounters::group_of(&mut tx, user).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO form_vitals (uuid, pid, date, activity, \"user\", groupname) \
         VALUES ($1, $2, $3::timestamp, 1, $4, $5) RETURNING id::bigint",
    )
    .bind(uuid)
    .bind(pid)
    .bind(&reading.date)
    .bind(user)
    .bind(&group)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created) \
         VALUES ($1, 'form_vitals', 'id', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
    )
    .bind(uuid)
    .execute(&mut *tx)
    .await?;
    set_values(&mut tx, id, pid, &reading.values).await?;
    sqlx::query(
        "INSERT INTO forms (date, encounter, form_name, form_id, pid, \"user\", groupname, \
           authorized, formdir, therapy_group_id) \
         VALUES (LOCALTIMESTAMP(0), $1, 'Vitals', $2, $3, $4, $5, 1, 'vitals', NULL)",
    )
    .bind(encounter)
    .bind(id)
    .bind(pid)
    .bind(user)
    .bind(group.unwrap_or_default())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Saved::Row(uuid))
}

/// The refusal of a reading's field.
fn refused((field, why): (&'static str, String)) -> Response {
    invalid(&json!({ field: why }))
}

/// `POST` of a vital sign (`FH7.295`), by the user `user`: `201`
/// `{"uuid": …}`, the observation's id.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    user: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let reading = match reading(conn, &Value::Object(body.clone())).await? {
        Ok(reading) => reading,
        Err(why) => return Ok(refused(why)),
    };
    let ids = match context(conn, &reading).await? {
        Ok(ids) => ids,
        Err(refusal) => return Ok(refusal),
    };
    match save(conn, user, &reading, ids).await? {
        Saved::Row(row) => {
            let mapped =
                fhir_vitals::observation_ids(conn, Source::Vitals, row, &[&reading.code]).await?;
            let Some(uuid) = mapped.first() else {
                return Ok(outcome_internal());
            };
            Ok((
                StatusCode::CREATED,
                Json(json!({ "uuid": uuid.to_string() })),
            )
                .into_response())
        }
        Saved::Conflict(row) => {
            let mapped =
                fhir_vitals::observation_ids(conn, Source::Vitals, row, &[&reading.code]).await?;
            let named = mapped
                .first()
                .map_or_else(String::new, |u| format!(" (Observation/{u})"));
            let why = format!(
                "A \"{}\" reading already exists for this encounter at this effectiveDateTime{named}; POST does not overwrite a stored reading -- update that Observation with PUT",
                reading.code
            );
            Ok(invalid(&json!({ "code": why })))
        }
    }
}

/// `PUT` of the vital sign `id` (`FH7.296`), by the user `user`: the
/// observation as `GET /fhir/Observation/:uuid` reads it.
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
    let reading = match reading(conn, &Value::Object(body.clone())).await? {
        Ok(reading) => reading,
        Err(why) => return Ok(refused(why)),
    };
    let not_found = || invalid(&json!({ "uuid": "Observation not found for that id" }));
    let Some(uuid) = Uuid::try_parse(id).ok().filter(|_| uuid_text(id)) else {
        return Ok(invalid(&json!({ "uuid": "Invalid Observation id" })));
    };
    let Some((row, code)) = fhir_vitals::observation(conn, Source::Vitals, uuid).await? else {
        return Ok(not_found());
    };
    if code != reading.code {
        let why = format!(
            "Observation.code \"{}\" does not match the code this id identifies (\"{code}\")",
            reading.code
        );
        return Ok(invalid(&json!({ "code": why })));
    }
    let (pid, encounter) = match context(conn, &reading).await? {
        Ok(ids) => ids,
        Err(refusal) => return Ok(refusal),
    };
    let held: Option<(i64, i64, String, i64)> = sqlx::query_as(
        "SELECT v.id::bigint, coalesce(v.pid, 0)::bigint, coalesce(to_char(v.date, 'YYYY-MM-DD HH24:MI:SS'), ''), \
           coalesce(f.encounter, 0)::bigint \
         FROM form_vitals v JOIN forms f ON f.form_id = v.id AND f.pid = v.pid \
             AND f.formdir COLLATE openemr_ci = 'vitals' \
         WHERE v.uuid = $1 AND (f.deleted IS NULL OR f.deleted = 0) LIMIT 1",
    )
    .bind(row)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((vitals, owner, date, visit)) = held else {
        return Ok(not_found());
    };
    if owner != pid {
        return Ok(not_found());
    }
    if visit != encounter {
        let why = "Observation.encounter does not match the vitals record this id identifies";
        return Ok(invalid(&json!({ "encounter": why })));
    }
    if date != reading.date {
        let why = "Observation.effectiveDateTime is shared by every vital sign on this record and cannot be changed through one Observation";
        return Ok(invalid(&json!({ "effectiveDateTime": why })));
    }
    set_values(conn, vitals, pid, &reading.values).await?;
    fhir_observation::one(conn, id, Asking::Staff(user), None).await
}

#[cfg(test)]
mod tests {
    use super::{convert, php_float, values};
    use serde_json::json;

    #[test]
    fn units_convert_as_openemr_converts_them() {
        assert_eq!(convert(70.0, "kg", "lb"), Some(154.323_584));
        assert_eq!(convert(37.0, "Cel", "degF"), Some(98.6));
        assert_eq!(convert(170.0, "cm", "in"), Some(66.929_134));
        assert_eq!(convert(72.0, "bpm", "/min"), Some(72.0));
        assert_eq!(convert(72.0, "kg", "/min"), None);
        assert_eq!(php_float(120.0), "120");
        assert_eq!(php_float(154.323_584), "154.323584");
    }

    /// `FH7.294`: every spelling `VitalsStorageUnits::convert` takes, and
    /// nothing else: a bare number in an unknown unit is never stored.
    #[test]
    fn every_spelling_of_a_unit_is_converted() {
        for (value, spellings, to, stored) in [
            (
                150.0,
                &["lb", "[lb_av]", "LBS", "lb_av", "pound", " pounds "][..],
                "lb",
                150.0,
            ),
            (
                500.0,
                &["kg", "kilogram", "Kilograms"][..],
                "lb",
                1_102.311_311,
            ),
            (3_500.0, &["g"][..], "lb", 7.716_179),
            (
                60.0,
                &["in", "[in_i]", "[in_us]", "inch", "inches"][..],
                "in",
                60.0,
            ),
            (
                50.8,
                &[
                    "cm",
                    "centimeter",
                    "centimeters",
                    "centimetre",
                    "centimetres",
                ][..],
                "in",
                20.0,
            ),
            (1.8, &["m"][..], "in", 70.866_142),
            (
                98.6,
                &["degF", "[degF]", "F", "deg F", "°F"][..],
                "degF",
                98.6,
            ),
            (
                40.0,
                &["Cel", "C", "degC", "deg C", "°C"][..],
                "degF",
                104.0,
            ),
            (
                16.0,
                &["/min", "1/min", "bpm", "beats/min", "breaths/min"][..],
                "/min",
                16.0,
            ),
            (97.0, &["%", "%%"][..], "%", 97.0),
        ] {
            for unit in spellings {
                assert_eq!(convert(value, unit, to), Some(stored), "{unit}");
            }
        }
        for (unit, to) in [
            ("", "lb"),
            ("stone", "lb"),
            ("[oz_av]", "lb"),
            ("ft", "in"),
            ("mm", "in"),
            ("K", "degF"),
            ("kg", "in"),
            ("cm", "lb"),
            ("lb", "%"),
            ("kPa", "mm[Hg]"),
        ] {
            assert_eq!(convert(70.0, unit, to), None, "{unit} as {to}");
        }
    }

    /// `FH7.294`: each code's column, unit and largest value are
    /// `VITALS_WRITE_COLUMNS`', and a value above it is refused.
    #[test]
    fn each_code_has_openemrs_column_and_limit() {
        for (code, column, unit, max) in [
            ("9279-1", "respiration", "/min", 200.0),
            ("8867-4", "pulse", "/min", 500.0),
            ("8310-5", "temperature", "degF", 120.0),
            ("8302-2", "height", "in", 120.0),
            ("9843-4", "head_circ", "in", 40.0),
            ("29463-7", "weight", "lb", 2000.0),
            ("59408-5", "oxygen_saturation", "%", 100.0),
            ("2708-6", "oxygen_saturation", "%", 100.0),
            ("8289-1", "ped_head_circ", "%", 100.0),
            ("59576-9", "ped_bmi", "%", 100.0),
            ("77606-2", "ped_weight_height", "%", 100.0),
        ] {
            let spec = super::columns(code).expect(code);
            assert!(super::unwritable(code).is_none(), "{code}");
            let of = |value: f64| {
                let body = json!({ "valueQuantity": { "value": value, "code": unit } });
                values(&body, code, spec)
            };
            assert_eq!(of(max).ok(), Some(vec![(column, max)]), "{code}");
            for refused in [max + 0.5, 0.0, -1.0] {
                let (field, _) = of(refused).expect_err(code);
                assert_eq!(field, "valueQuantity", "{code} {refused}");
            }
        }
        for code in ["85353-1", "39156-5", "96607-7", "8327-9"] {
            assert!(super::unwritable(code).is_some(), "{code}");
            assert!(super::columns(code).is_none(), "{code}");
        }
    }

    /// `FH7.294`: the oximetry components fill their own columns; one that is
    /// no column of the code, or holds no number, is passed over.
    #[test]
    fn components_fill_their_own_columns() {
        let component = |code: &str, value: serde_json::Value| {
            json!({
                "code": { "coding": [{ "system": "http://loinc.org", "code": code }] },
                "valueQuantity": value,
            })
        };
        let spec = super::columns("59408-5").expect("oximetry");
        let body = json!({ "component": [
            component("2708-6", json!({ "value": 95, "unit": "%" })),
            component("3151-8", json!({ "value": "2.5", "code": "L/min" })),
            component("3150-0", json!({ "value": 40, "code": "%" })),
            component("8480-6", json!({ "value": 120, "code": "mm[Hg]" })),
            component("718-7", json!({ "value": 13, "code": "g/dL" })),
            component("3151-8", json!({ "value": "much", "code": "L/min" })),
            component("3151-8", json!({ "value": true, "code": "L/min" })),
        ], "valueQuantity": { "value": 97, "code": "%" } });
        assert_eq!(
            values(&body, "59408-5", spec).ok(),
            Some(vec![
                ("oxygen_saturation", 97.0),
                ("oxygen_flow_rate", 2.5),
                ("inhaled_oxygen_concentration", 40.0),
            ])
        );
        let empty = json!({ "component": [component("718-7", json!({ "value": 13 }))] });
        let (field, _) = values(&empty, "59408-5", spec).expect_err("no value");
        assert_eq!(field, "value");
    }

    #[test]
    fn values_are_checked_against_their_column() {
        let pulse = super::columns("8867-4").expect("pulse");
        let body = json!({ "valueQuantity": { "value": 600, "code": "/min" } });
        assert_eq!(
            values(&body, "8867-4", pulse).err().map(|(_, why)| why),
            Some(
                "Observation.valueQuantity is above the largest value accepted (500 /min)"
                    .to_owned()
            )
        );
        let bp = super::columns("85354-9").expect("bp");
        let body = json!({ "component": [
            { "code": { "coding": [{ "system": "http://loinc.org", "code": "8480-6" }] }, "valueQuantity": { "value": 120, "code": "mm[Hg]" } },
        ] });
        assert_eq!(
            values(&body, "85354-9", bp).ok(),
            Some(vec![("bps", 120.0)])
        );
    }
}
