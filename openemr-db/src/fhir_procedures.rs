//! Procedures as OpenEMR reads them for FHIR: procedure orders
//! (`ProcedureService::search`) and surgeries (`SurgeryService::search`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

const ORDERS: &str = "SELECT o.uuid::text AS uuid, p.uuid::text AS puuid, c.procedure_code, \
    c.procedure_name, t.standard_code, o.order_diagnosis, e.uuid::text AS euuid, e.sensitivity, \
    CASE WHEN u.npi <> '' THEN u.uuid::text END AS provider_uuid, \
    to_char(o.date_ordered, 'YYYY-MM-DD HH24:MI:SS') AS date_ordered, \
    to_char(rp.date_report, 'YYYY-MM-DD HH24:MI:SS') AS report_date, rp.report_notes, \
    rp.procedure_report_id::text AS report_id, \
    (SELECT '1' FROM procedure_result r WHERE r.procedure_report_id = rp.procedure_report_id \
      AND r.result_status <> 'final' LIMIT 1) AS unfinished \
  FROM procedure_order o \
  JOIN procedure_order_code c ON c.procedure_order_id = o.procedure_order_id \
    AND c.procedure_order_title <> 'laboratory_test' \
  LEFT JOIN procedure_report rp ON rp.procedure_order_id = o.procedure_order_id \
    AND rp.procedure_order_seq = c.procedure_order_seq \
  LEFT JOIN LATERAL (SELECT standard_code FROM procedure_type y \
    WHERE y.procedure_code COLLATE openemr_ci = c.procedure_code ORDER BY y.procedure_type_id LIMIT 1) t ON TRUE \
  LEFT JOIN patient_data p ON p.pid = o.patient_id \
  LEFT JOIN form_encounter e ON e.encounter = o.encounter_id AND e.pid = o.patient_id \
  LEFT JOIN users u ON u.id = o.provider_id \
  WHERE o.activity = 1 AND o.uuid IS NOT NULL";

const SURGERIES: &str = "SELECT l.uuid::text AS uuid, p.uuid::text AS puuid, l.title, \
    l.diagnosis, l.comments, e.uuid::text AS euuid, e.sensitivity, \
    to_char(l.begdate, 'YYYY-MM-DD HH24:MI:SS') AS begdate, \
    CASE WHEN l.begdate < CURRENT_DATE THEN '1' END AS began_before_today, \
    to_char(l.enddate, 'YYYY-MM-DD HH24:MI:SS') AS enddate, \
    to_char(l.modifydate, 'YYYY-MM-DD HH24:MI:SS') AS date_modified, \
    CASE WHEN u.npi <> '' THEN u.uuid::text END AS recorder_uuid \
  FROM lists l \
  JOIN patient_data p ON p.pid = l.pid \
  LEFT JOIN LATERAL (SELECT f.uuid, f.sensitivity FROM issue_encounter i \
    JOIN form_encounter f ON f.encounter = i.encounter AND f.pid = i.pid \
    WHERE i.list_id = l.id AND i.pid = l.pid ORDER BY i.id LIMIT 1) e ON TRUE \
  LEFT JOIN users u ON u.username = l.\"user\" COLLATE openemr_ci AND u.username <> '' \
  WHERE l.type COLLATE openemr_ci = 'surgery' AND l.uuid IS NOT NULL";

/// The procedure orders whose uuid is in every set of `ids` and patient in
/// every set of `patients`, one each, with the last report of the order.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn orders(
    conn: &mut PgConnection,
    ids: &[Vec<Uuid>],
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = ORDERS.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["o.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY o.procedure_order_id, c.procedure_order_seq, rp.procedure_report_id");
    let rows = objects(conn, query, binds).await?;
    let mut out: Vec<Map<String, Value>> = Vec::new();
    for row in rows {
        match out.last_mut() {
            // The order keeps its first code and takes each later report.
            Some(last) if last.get("uuid") == row.get("uuid") => {
                if row.get("report_id").is_some_and(|r| !r.is_null()) {
                    // One unfinished report leaves the order so.
                    if row.get("unfinished").is_some_and(|u| !u.is_null()) {
                        let unfinished = row["unfinished"].clone();
                        last.insert("unfinished".to_owned(), unfinished);
                    }
                    for key in ["report_id", "report_date", "report_notes"] {
                        let value = row.get(key).cloned().unwrap_or(Value::Null);
                        last.insert(key.to_owned(), value);
                    }
                }
            }
            _ => out.push(row),
        }
    }
    Ok(out)
}

/// The surgeries whose uuid is in every set of `ids` and patient in every set
/// of `patients`, by `lists` id.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn surgeries(
    conn: &mut PgConnection,
    ids: &[Vec<Uuid>],
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = SURGERIES.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["l.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY l.id");
    objects(conn, query, binds).await
}
