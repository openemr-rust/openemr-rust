//! Laboratory reports as OpenEMR's `ProcedureService::search` reads them for
//! FHIR, one row for each result of a report, or one with none.

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

const SELECT: &str = "SELECT rp.uuid::text AS uuid, o.uuid::text AS order_uuid, \
    p.uuid::text AS puuid, e.uuid::text AS euuid, e.sensitivity, rp.report_status, \
    to_char(rp.date_report, 'YYYY-MM-DD HH24:MI:SS') AS report_date, \
    c.procedure_name, t.standard_code, lab.uuid::text AS lab_uuid, \
    CASE WHEN d.npi <> '' THEN d.uuid::text END AS director_uuid, \
    CASE WHEN u.npi <> '' THEN u.uuid::text END AS provider_uuid, \
    r.uuid::text AS result_uuid, r.result_text \
  FROM procedure_order o \
  JOIN procedure_order_code c ON c.procedure_order_id = o.procedure_order_id \
    AND c.procedure_order_title = 'laboratory_test' \
  JOIN procedure_report rp ON rp.procedure_order_id = o.procedure_order_id \
    AND rp.procedure_order_seq = c.procedure_order_seq \
  LEFT JOIN procedure_result r ON r.procedure_report_id = rp.procedure_report_id \
    AND coalesce(r.result, '') NOT IN ('DNR', 'TNP') \
  LEFT JOIN LATERAL (SELECT standard_code FROM procedure_type y \
    WHERE y.procedure_code = c.procedure_code ORDER BY y.procedure_type_id LIMIT 1) t ON TRUE \
  LEFT JOIN procedure_providers lab ON lab.ppid = o.lab_id \
  LEFT JOIN users d ON d.id = lab.lab_director \
  LEFT JOIN patient_data p ON p.pid = o.patient_id \
  LEFT JOIN form_encounter e ON e.encounter = o.encounter_id AND e.pid = o.patient_id \
  LEFT JOIN users u ON u.id = o.provider_id \
  WHERE o.activity = 1 AND rp.uuid IS NOT NULL";

/// The rows of the reports whose uuid is in every set of `ids` and patient in
/// every set of `patients`, a report's together.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn rows(
    conn: &mut PgConnection,
    ids: &[Vec<Uuid>],
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = SELECT.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["rp.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY o.procedure_order_id, rp.procedure_report_id, r.procedure_result_id");
    objects(conn, query, binds).await
}
