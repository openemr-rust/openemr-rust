//! Dispensed medications, from the sales OpenEMR's `DrugSalesService::search`
//! reads (`src/Services/DrugSalesService.php`). A visit or prescription is
//! joined only when it is the same patient's.

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

const SALES: &str = "SELECT s.uuid::text AS uuid, p.uuid::text AS puuid, e.uuid::text AS euuid, \
    r.uuid::text AS ruuid, u.uuid::text AS uuuid, d.name, d.drug_code, d.ndc_number, \
    f.title AS form, s.quantity::text AS quantity, s.notes, t.option_id AS supply_code, \
    t.title AS supply_title, to_char(s.sale_date, 'YYYY-MM-DD') AS sale_date, \
    to_char(coalesce(s.bill_date, s.sale_date), 'YYYY-MM-DD HH24:MI:SS') AS last_update, \
    r.dosage::text AS dosage, r.drug_dosage_instructions::text AS drug_dosage_instructions, \
    r.size::text AS prescription_drug_size, rl.title AS route_title, rl.codes AS route_codes, \
    ul.title AS unit_title, il.title AS interval_title, il.codes AS interval_codes, \
    il.notes AS interval_notes \
  FROM drug_sales s \
  JOIN patient_data p ON p.pid = s.pid \
  LEFT JOIN drugs d ON d.drug_id = s.drug_id \
  LEFT JOIN list_options f ON f.list_id COLLATE openemr_ci = 'drug_form' \
    AND f.option_id = d.form COLLATE openemr_ci \
  LEFT JOIN list_options t ON t.list_id COLLATE openemr_ci = 'act_pharmacy_supply_type' \
    AND t.option_id = s.pharmacy_supply_type COLLATE openemr_ci \
  LEFT JOIN form_encounter e ON e.encounter = s.encounter AND e.pid = s.pid \
  LEFT JOIN prescriptions r ON r.id = s.prescription_id AND r.patient_id = s.pid \
  LEFT JOIN users u ON u.username = s.\"user\" COLLATE openemr_ci \
    AND u.npi IS NOT NULL AND u.npi <> '' \
  LEFT JOIN list_options rl ON rl.list_id COLLATE openemr_ci = 'drug_route' \
    AND rl.option_id = r.route::text COLLATE openemr_ci \
  LEFT JOIN list_options ul ON ul.list_id COLLATE openemr_ci = 'drug_units' \
    AND ul.option_id = r.unit::text COLLATE openemr_ci \
  LEFT JOIN list_options il ON il.list_id COLLATE openemr_ci = 'drug_interval' \
    AND il.option_id = r.\"interval\"::text COLLATE openemr_ci \
  WHERE s.trans_type = 1";

/// The sales whose uuid is in every set of `ids` and whose patient is in every
/// set of `patients`, newest first.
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
    let mut query = SALES.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["s.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY s.sale_date DESC, s.sale_id DESC");
    objects(conn, query, binds).await
}
