//! Insurance policies as OpenEMR's `InsuranceService::search` reads them for
//! FHIR (`src/Services/InsuranceService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

/// A policy of a patient with an insurer that exists; nothing of the
/// subscriber but their relationship.
const COVERAGES: &str = "SELECT d.uuid::text AS uuid, p.uuid::text AS puuid, \
    c.uuid::text AS insurer_uuid, c.cqm_sop::text AS source_of_payment, \
    c.ins_type_code::text AS insurer_type, d.provider, d.type, d.plan_name, d.policy_number, d.group_number, \
    d.policy_type, d.subscriber_relationship AS relationship, d.copay, \
    to_char(d.date, 'YYYY-MM-DD') AS starts, to_char(d.date_end, 'YYYY-MM-DD') AS ends, \
    CASE WHEN d.date > CURRENT_DATE THEN '1' END AS not_begun, \
    CASE WHEN d.date_end < CURRENT_DATE THEN '1' END AS ended \
  FROM insurance_data d \
  JOIN patient_data p ON p.pid = d.pid \
  JOIN insurance_companies c ON c.id::text = d.provider \
  WHERE d.uuid IS NOT NULL AND c.uuid IS NOT NULL";

/// OpenEMR's order: by patient and rank, those still open first.
const ORDER: &str = " ORDER BY p.pid, \
    CASE d.type WHEN 'primary' THEN 1 WHEN 'secondary' THEN 2 WHEN 'tertiary' THEN 3 ELSE 0 END, \
    (d.date_end IS NULL OR d.date_end > CURRENT_DATE) DESC, \
    (d.date_end IS NOT NULL AND d.date_end > CURRENT_DATE) DESC, \
    d.date DESC NULLS LAST, d.date_end DESC NULLS LAST, d.policy_number ASC NULLS FIRST, d.id";

/// The policies whose uuid is in every set of `ids` and whose patient is in
/// every set of `patients`.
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
    let mut query = COVERAGES.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["d.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(ORDER);
    objects(conn, query, binds).await
}
