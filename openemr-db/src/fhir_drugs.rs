//! The drug list as FHIR medications, from the tables OpenEMR's
//! `DrugService::search` reads (`src/Services/DrugService.php`). Nothing is
//! taken from any patient's prescription.

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

/// A drug, with its lot when it has exactly one in stock.
const DRUGS: &str = "SELECT d.uuid::text AS uuid, d.name, d.drug_code, o.title AS form, \
    CASE WHEN d.active = 1 THEN '1' END AS active, \
    to_char(d.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS last_update, \
    i.lot_number, to_char(i.expiration, 'YYYY-MM-DD') AS expiration \
  FROM drugs d \
  LEFT JOIN list_options o ON o.list_id COLLATE openemr_ci = 'drug_form' \
    AND o.option_id = d.form COLLATE openemr_ci \
  LEFT JOIN LATERAL (SELECT min(lot_number) AS lot_number, min(expiration) AS expiration \
    FROM drug_inventory v WHERE v.drug_id = d.drug_id AND v.destroy_date IS NULL \
    HAVING count(*) = 1) i ON TRUE \
  WHERE d.uuid IS NOT NULL";

/// The drugs whose uuid is in every set of `ids`, by drug number.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    ids: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = DRUGS.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["d.uuid"], set);
    }
    query.push_str(" ORDER BY d.drug_id");
    objects(conn, query, binds).await
}
