//! Vitals as OpenEMR's `VitalsService::search` reads them
//! (`src/Services/VitalsService.php`), for `getVitalsForPatientEncounter`
//! and `getVitalsForForm`.

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::password::comb_uuid;
use crate::records::{Bind, Table, objects, stored};

/// `VitalsService::search`'s select, its joins flattened; the decimals as
/// MySQL writes them, at their scale.
const SELECT: &str = "SELECT p.pid, p.uuid::text AS puuid, e.encounter AS eid, \
    e.uuid::text AS euuid, u.uuid::text AS user_uuid, u.npi AS user_npi, v.id, fo.form_id, \
    v.uuid::text AS uuid, to_char(v.date, 'YYYY-MM-DD HH24:MI:SS') AS \"date\", v.external_id, \
    v.note, v.bps, v.bpd, v.weight::text AS weight, v.height::text AS height, \
    v.temperature::text AS temperature, v.temp_method, v.pulse::text AS pulse, \
    v.respiration::text AS respiration, v.bmi::text AS \"BMI\", v.bmi_status AS \"BMI_status\", \
    v.waist_circ::text AS waist_circ, v.head_circ::text AS head_circ, \
    v.oxygen_saturation::text AS oxygen_saturation, v.oxygen_flow_rate::text AS oxygen_flow_rate, \
    v.ped_weight_height::text AS ped_weight_height, v.ped_bmi::text AS ped_bmi, \
    v.ped_head_circ::text AS ped_head_circ, \
    v.inhaled_oxygen_concentration::text AS inhaled_oxygen_concentration, \
    to_char(v.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS last_updated, \
    to_char(fo.date, 'YYYY-MM-DD HH24:MI:SS') AS date_created, \
    d.id AS details_id, d.interpretation_list_id, d.interpretation_option_id, \
    d.interpretation_codes, d.interpretation_title, d.reason_code, d.reason_status, \
    d.reason_description, d.vitals_column \
  FROM form_vitals v \
  JOIN forms fo ON v.id = fo.form_id AND v.pid = fo.pid AND fo.formdir COLLATE openemr_ci = 'vitals' \
  LEFT JOIN form_encounter e ON e.pid = fo.pid AND e.encounter = fo.encounter \
  LEFT JOIN patient_data p ON fo.pid = p.pid \
  LEFT JOIN users u ON v.\"user\" = u.username COLLATE openemr_ci AND u.username <> '' \
  LEFT JOIN form_vital_details d ON d.form_id = v.id \
  WHERE fo.deleted = 0";

/// The vitals rows, one per detail, of the active `vitals` forms whose
/// patient's `pid` and encounter number are written `pid` and `eid`
/// (`BINARY` matches), or of the form whose vitals id is written `id`;
/// by encounter date, then vitals date, newest first.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn rows(conn: &mut PgConnection, by: By<'_>) -> Result<Vec<Map<String, Value>>, Error> {
    let (clause, binds) = match by {
        By::Encounter(pid, eid) => (
            " AND p.pid::text = $1 AND e.encounter::text = $2",
            vec![Bind::Text(pid.to_owned()), Bind::Text(eid.to_owned())],
        ),
        By::Form(id) => (" AND v.id::text = $1", vec![Bind::Text(id.to_owned())]),
        By::Uuid(uuid) => (" AND v.uuid = $1", vec![Bind::Uuid(uuid)]),
        By::Patient(uuid) => (" AND p.uuid = $1", vec![Bind::Uuid(uuid)]),
        By::All => ("", Vec::new()),
    };
    // Only the standard API adds SearchModifier::EXACT on top of the
    // ordinary directory join (AP6.59, FH7.59).
    let directory = match by {
        By::Encounter(..) | By::Form(_) => " AND fo.formdir = 'vitals'",
        By::Uuid(_) | By::Patient(_) | By::All => "",
    };
    let select = format!(
        "{SELECT}{directory}{clause} ORDER BY e.date DESC NULLS LAST, v.date DESC NULLS LAST, v.id, d.id"
    );
    objects(conn, select, binds).await
}

/// Which vitals [`rows`] reads.
#[derive(Clone, Copy)]
pub enum By<'a> {
    /// A patient's `pid` and an encounter number, as written.
    Encounter(&'a str, &'a str),
    /// A vitals id, as written.
    Form(&'a str),
    /// The form with this uuid.
    Uuid(Uuid),
    /// The forms of the patient with this uuid.
    Patient(Uuid),
    /// Every form.
    All,
}

/// The measurements and their units, metric (when converted) and not; the
/// conversion of each: `w` pounds to kilograms, `l` inches to
/// centimetres, `t` Fahrenheit to Celsius.
const UNITS: [(&str, char, &str, &str); 16] = [
    ("weight", 'w', "kg", "lb"),
    ("height", 'l', "cm", "in"),
    ("head_circ", 'l', "cm", "in"),
    ("waist_circ", 'l', "cm", "in"),
    ("temperature", 't', "Cel", "degF"),
    ("pulse", '-', "/min", "/min"),
    ("respiration", '-', "/min", "/min"),
    ("BMI", '-', "kg/m2", "kg/m2"),
    ("bps", '-', "mm[Hg]", "mm[Hg]"),
    ("bpd", '-', "mm[Hg]", "mm[Hg]"),
    ("inhaled_oxygen_concentration", '-', "%", "%"),
    ("oxygen_saturation", '-', "%", "%"),
    ("oxygen_flow_rate", '-', "L/min", "L/min"),
    ("ped_weight_height", '-', "%", "%"),
    ("ped_bmi", '-', "%", "%"),
    ("ped_head_circ", '-', "%", "%"),
];

/// The detail columns, in the order a detail lists them (`id` last).
const DETAIL_COLUMNS: [&str; 9] = [
    "details_id",
    "interpretation_codes",
    "interpretation_title",
    "vitals_column",
    "interpretation_list_id",
    "interpretation_option_id",
    "reason_code",
    "reason_status",
    "reason_description",
];

/// PHP's `number_format($x, 6)`: six decimals, thousands separated by commas.
#[must_use]
pub fn number_format6(x: f64) -> String {
    let rounded = (x * 1e6).round() / 1e6;
    let text = format!("{:.6}", rounded.abs());
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, "000000"));
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    let sign = if rounded < 0.0 && text.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
        "-"
    } else {
        ""
    };
    format!("{sign}{grouped}.{fraction}")
}

/// A measurement in metric as `createResultRecordFromDatabaseResult`
/// converts it: null when it is zero (or not a number).
fn metric(value: &Value, kind: char) -> Value {
    let number = match value {
        Value::String(s) => s.trim().parse::<f64>().ok(),
        Value::Number(n) => n.as_f64(),
        _ => None,
    };
    match (kind, number) {
        (_, None | Some(0.0)) => Value::Null,
        ('w', Some(n)) => Value::String(number_format6(n * 0.453_592_37)),
        ('l', Some(n)) => Value::String(number_format6(n * 2.54)),
        ('t', Some(n)) => Value::String(number_format6((n - 32.0) * (5.0 / 9.0))),
        _ => value.clone(),
    }
}

/// The records of `rows`, one per form in first-seen order, each with its
/// units (converted to metric when `metric_units`) and its details by
/// column, the last of a column kept (`VitalsService::search`).
#[must_use]
pub fn records(rows: Vec<Map<String, Value>>, metric_units: bool) -> Vec<Map<String, Value>> {
    let mut out: Vec<Map<String, Value>> = Vec::new();
    for mut row in rows {
        let mut detail = Map::new();
        for column in DETAIL_COLUMNS {
            detail.insert(column.to_owned(), row.remove(column).unwrap_or(Value::Null));
        }
        let form_id = row.get("form_id").cloned().unwrap_or(Value::Null);
        let index = if let Some(index) = out.iter().position(|r| r.get("form_id") == Some(&form_id))
        {
            index
        } else {
            {
                for (name, kind, metric_unit, us_unit) in UNITS {
                    let value = row.get(name).cloned().unwrap_or(Value::Null);
                    let (value, unit) = if metric_units {
                        (metric(&value, kind), metric_unit)
                    } else {
                        (value, us_unit)
                    };
                    row.insert(name.to_owned(), value);
                    row.insert(format!("{name}_unit"), Value::String(unit.to_owned()));
                }
                out.push(row);
                out.len() - 1
            }
        };
        let Some(id) = detail.remove("details_id").filter(|v| !v.is_null()) else {
            continue;
        };
        detail.insert("id".to_owned(), id);
        let column = match detail.get("vitals_column") {
            Some(Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => String::new(),
        };
        let record = &mut out[index];
        let details = record
            .entry("details")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(map) = details {
            map.insert(column, Value::Object(detail));
        }
    }
    out
}

/// The `form_vitals` columns a save writes, in table order after `uuid`.
pub const SAVED: [&str; 24] = [
    "date",
    "pid",
    "user",
    "groupname",
    "activity",
    "bps",
    "bpd",
    "weight",
    "height",
    "temperature",
    "temp_method",
    "pulse",
    "respiration",
    "note",
    "bmi",
    "bmi_status",
    "waist_circ",
    "head_circ",
    "oxygen_saturation",
    "oxygen_flow_rate",
    "ped_weight_height",
    "ped_bmi",
    "ped_head_circ",
    "inhaled_oxygen_concentration",
];

/// The SQL expressions storing `$2`… as [`SAVED`]'s columns.
async fn saved_expressions(conn: &mut PgConnection) -> Result<Vec<String>, Error> {
    let mut out = Vec::new();
    for (index, column) in SAVED.iter().enumerate() {
        out.push(stored(conn, Table::FormVitals, column, index + 2).await?);
    }
    Ok(out)
}

/// The `forms` row `addForm` writes for new vitals.
pub struct VitalsForm {
    /// The encounter number.
    pub encounter: i64,
    /// The patient, when the path's `pid` is a number.
    pub pid: Option<i64>,
    /// The user's username.
    pub user: String,
    /// The user's group.
    pub group: String,
}

/// Insert vitals with `values` ([`SAVED`]'s, in order) and a new uuid,
/// their `uuid_registry` row, and their `Vitals` form; the vitals' and
/// the form's ids.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn insert(
    conn: &mut PgConnection,
    values: &[Option<String>; 24],
    form: &VitalsForm,
) -> Result<(i64, i64), Error> {
    let uuid = comb_uuid();
    let expressions = saved_expressions(conn).await?;
    let columns: Vec<String> = SAVED.iter().map(|c| format!("\"{c}\"")).collect();
    // Safe: the columns are constants; values are bound.
    let sql = format!(
        "INSERT INTO form_vitals (uuid, {}) VALUES ($1, {}) RETURNING id::bigint",
        columns.join(", "),
        expressions.join(", ")
    );
    let mut query = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql)).bind(uuid);
    for value in values {
        query = query.bind(value.clone());
    }
    let id = query.fetch_one(&mut *conn).await?;
    sqlx::query(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created) \
         VALUES ($1, 'form_vitals', 'id', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
    )
    .bind(uuid)
    .execute(&mut *conn)
    .await?;
    let fid: i64 = sqlx::query_scalar(
        "INSERT INTO forms (date, encounter, form_name, form_id, pid, \"user\", groupname, \
           authorized, formdir, therapy_group_id) \
         VALUES (LOCALTIMESTAMP(0), $1, 'Vitals', $2, $3, $4, $5, 1, 'vitals', NULL) \
         RETURNING id::bigint",
    )
    .bind(form.encounter)
    .bind(id)
    .bind(form.pid)
    .bind(form.user.clone())
    .bind(form.group.clone())
    .fetch_one(&mut *conn)
    .await?;
    Ok((id, fid))
}

/// Set `values` ([`SAVED`]'s, in order) on the vitals `id`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn update(
    conn: &mut PgConnection,
    id: i64,
    values: &[Option<String>; 24],
) -> Result<(), Error> {
    let expressions = saved_expressions(conn).await?;
    let sets: Vec<String> = SAVED
        .iter()
        .zip(&expressions)
        .map(|(c, e)| format!("\"{c}\" = {e}"))
        .collect();
    // Safe: the columns are constants; values are bound.
    let sql = format!("UPDATE form_vitals SET {} WHERE id = $1", sets.join(", "));
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(id);
    for value in values {
        query = query.bind(value.clone());
    }
    query.execute(&mut *conn).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{number_format6, records};
    use serde_json::{Value, json};

    #[test]
    fn numbers_are_formatted_as_php_formats_them() {
        assert_eq!(number_format6(68.264_13), "68.264130");
        assert_eq!(number_format6(1234.5), "1,234.500000");
        assert_eq!(number_format6(-0.000_000_1), "0.000000");
        assert_eq!(number_format6(-37.0), "-37.000000");
    }

    #[test]
    fn rows_become_records_with_units_and_details() {
        let row = |detail: Option<(i64, &str)>| {
            let mut m = json!({"form_id": 1, "weight": "150.000000", "temperature": "0.000000",
                "height": null, "details_id": null, "vitals_column": null});
            if let Some((id, column)) = detail {
                m["details_id"] = json!(id);
                m["vitals_column"] = json!(column);
            }
            let Value::Object(map) = m else {
                unreachable!()
            };
            map
        };
        let out = records(vec![row(Some((1, "bps"))), row(Some((2, "bps")))], false);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["weight_unit"], json!("lb"));
        assert_eq!(out[0]["details"]["bps"]["id"], json!(2));
        let metric = records(vec![row(None)], true);
        assert_eq!(metric[0]["weight"], json!("68.038856"));
        assert_eq!(metric[0]["temperature"], Value::Null);
        assert_eq!(metric[0]["temperature_unit"], json!("Cel"));
        assert!(metric[0].get("details").is_none());
    }
}
