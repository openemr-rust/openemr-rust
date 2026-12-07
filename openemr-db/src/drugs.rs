//! Drugs as OpenEMR's `DrugService::search` reads them
//! (`src/Services/DrugService.php`, `AP6.79`, `AP6.80`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::records::{Bind, objects};

const SELECT: &str = "SELECT d.drug_id, d.uuid::text AS uuid, d.name, d.ndc_number, d.form, \
       d.size, d.unit, d.route, d.related_code, d.active, d.drug_code, \
       CASE WHEN p.rxnorm_drugcode <> '' THEN p.rxnorm_drugcode \
            ELSE coalesce(d.drug_code, '') END AS rxnorm_drugcode, \
       i.manufacturer, i.lot_number, to_char(i.expiration, 'YYYY-MM-DD') AS expiration, \
       to_char(d.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS drug_last_updated, \
       to_char(d.date_created, 'YYYY-MM-DD HH24:MI:SS') AS drug_date_created \
     FROM drugs d \
     LEFT JOIN drug_inventory i ON d.drug_id = i.drug_id \
     LEFT JOIN prescriptions p ON p.drug_id = d.drug_id";

/// Every drug's rows, or those of the drug with `uuid`, one per inventory
/// lot and prescription.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn rows(
    conn: &mut PgConnection,
    uuid: Option<Uuid>,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut query = SELECT.to_owned();
    let mut binds = Vec::new();
    if let Some(uuid) = uuid {
        query.push_str(" WHERE d.uuid = $1");
        binds.push(Bind::Uuid(uuid));
    }
    query.push_str(" ORDER BY d.drug_id, i.inventory_id, p.id");
    objects(conn, query, binds).await
}
