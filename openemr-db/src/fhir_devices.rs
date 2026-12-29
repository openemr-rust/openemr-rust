//! Devices as OpenEMR's `DeviceService::search` reads them
//! (`src/Services/DeviceService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

const SELECT: &str = "SELECT l.uuid::text AS uuid, p.uuid::text AS puuid, l.title, l.diagnosis, \
    l.udi, l.udi_data, l.verification, \
    CASE WHEN l.activity = 0 OR l.enddate <= LOCALTIMESTAMP THEN 'yes' END AS gone, \
    to_char(l.modifydate, 'YYYY-MM-DD HH24:MI:SS') AS last_update \
  FROM lists l JOIN patient_data p ON p.pid = l.pid \
  WHERE l.type COLLATE openemr_ci = 'medical_device'";

/// The devices whose uuid is in every set of `ids` and whose patient is in
/// every set of `patients`, by `lists` id.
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
        within(&mut query, &mut binds, &["l.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY l.id");
    objects(conn, query, binds).await
}
