//! Laboratory results as OpenEMR's `ProcedureService::search` reads them for
//! FHIR (`src/Services/ProcedureService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

const SELECT: &str = "SELECT r.uuid::text AS uuid, p.uuid::text AS puuid, r.result_code, \
    r.result_text, r.units, r.result, r.\"range\", r.abnormal, a.title AS abnormal_title, \
    a.codes AS abnormal_codes, r.result_status, r.comments, \
    to_char(rp.date_report, 'YYYY-MM-DD HH24:MI:SS') AS report_date, \
    e.uuid::text AS euuid, e.sensitivity, \
    CASE WHEN u.npi <> '' THEN u.uuid::text END AS provider_uuid, \
    (SELECT s.uuid::text FROM procedure_specimen s \
      WHERE s.procedure_order_id = o.procedure_order_id \
        AND s.procedure_order_seq = c.procedure_order_seq AND coalesce(s.deleted, 0) = 0 \
      ORDER BY s.procedure_specimen_id LIMIT 1) AS specimen_uuid \
  FROM procedure_order o \
  JOIN procedure_order_code c ON c.procedure_order_id = o.procedure_order_id \
  JOIN procedure_report rp ON rp.procedure_order_id = o.procedure_order_id \
    AND rp.procedure_order_seq = c.procedure_order_seq \
  JOIN procedure_result r ON r.procedure_report_id = rp.procedure_report_id \
  JOIN patient_data p ON p.pid = o.patient_id \
  LEFT JOIN list_options a ON a.list_id COLLATE openemr_ci = 'proc_res_abnormal' \
    AND a.option_id = r.abnormal COLLATE openemr_ci \
  LEFT JOIN form_encounter e ON e.encounter = o.encounter_id AND e.pid = o.patient_id \
  LEFT JOIN users u ON u.id = o.provider_id \
  WHERE o.activity = 1 AND coalesce(r.result, '') NOT IN ('DNR', 'TNP')";

/// The results whose uuid is in every set of `ids` and whose patient is in
/// every set of `patients`, by order and result.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    ids: &[Vec<Uuid>],
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = SELECT.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["r.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY o.procedure_order_id, r.procedure_result_id");
    objects(conn, query, binds).await
}
