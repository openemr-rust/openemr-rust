//! Appointments as OpenEMR's `AppointmentService::search` reads them for FHIR
//! (`src/Services/AppointmentService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

/// A calendar entry of a patient. The comment is not read: OpenEMR's search
/// does not read it either.
const APPOINTMENTS: &str = "SELECT x.uuid::text AS uuid, p.uuid::text AS puuid, \
    x.pc_apptstatus AS status, c.pc_constant_id AS category, c.pc_catname AS category_name, \
    to_char(x.pc_eventdate, 'YYYY-MM-DD') AS day, \
    to_char(x.pc_starttime, 'HH24:MI:SS') AS starts, to_char(x.pc_endtime, 'HH24:MI:SS') AS ends, \
    to_char(x.pc_time, 'YYYY-MM-DD HH24:MI:SS') AS last_update, \
    u.uuid::text AS provider_uuid, CASE WHEN u.npi <> '' THEN '1' END AS has_npi, \
    m.uuid::text AS location_uuid \
  FROM openemr_postcalendar_events x \
  JOIN patient_data p ON p.pid = CASE WHEN x.pc_pid ~ '^[0-9]{1,18}$' THEN x.pc_pid::bigint END \
  LEFT JOIN openemr_postcalendar_categories c ON c.pc_catid = x.pc_catid \
  LEFT JOIN users u ON u.id::text = x.pc_aid \
  LEFT JOIN facility f ON f.id = x.pc_facility \
  LEFT JOIN uuid_mapping m ON m.target_uuid = f.uuid \
    AND m.resource COLLATE openemr_ci = 'Location' \
  WHERE x.uuid IS NOT NULL";

/// The appointments whose uuid is in every set of `ids` and whose patient is in
/// every set of `patients`, by event number.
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
    let mut query = APPOINTMENTS.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["x.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY x.pc_eid, m.id");
    let mut rows = objects(conn, query, binds).await?;
    // A facility with two location mappings would repeat the entry.
    rows.dedup_by(|later, first| later.get("uuid") == first.get("uuid"));
    Ok(rows)
}
