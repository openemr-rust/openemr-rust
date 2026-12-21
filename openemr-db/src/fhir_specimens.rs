//! Specimens as OpenEMR's `FhirSpecimenService` reads them
//! (`src/Services/FHIR/FhirSpecimenService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

const SELECT: &str = "SELECT s.uuid::text AS uuid, p.uuid::text AS puuid, s.specimen_identifier, \
    s.accession_identifier, s.specimen_type_code, s.specimen_type, s.collection_method_code, \
    s.collection_method, s.specimen_location_code, s.specimen_location, \
    to_char(s.collected_date, 'YYYY-MM-DD HH24:MI:SS') AS collected, \
    to_char(s.collection_date_low, 'YYYY-MM-DD HH24:MI:SS') AS collected_from, \
    to_char(s.collection_date_high, 'YYYY-MM-DD HH24:MI:SS') AS collected_to, \
    s.volume_value::float8 AS volume, s.volume_unit, s.condition_code, s.specimen_condition, \
    to_char(s.updated_at, 'YYYY-MM-DD HH24:MI:SS') AS updated_at, \
    s.comments, to_char(coalesce(s.updated_at, s.created_at), 'YYYY-MM-DD HH24:MI:SS') AS last_update \
  FROM procedure_specimen s \
  JOIN procedure_order o ON o.procedure_order_id = s.procedure_order_id \
  JOIN patient_data p ON p.pid = o.patient_id \
  WHERE o.activity = 1 AND coalesce(s.deleted, 0) = 0 AND s.uuid IS NOT NULL";

/// The specimens whose uuid is in every set of `ids` and whose patient is in
/// every set of `patients`, the latest collected first.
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
        within(&mut query, &mut binds, &["s.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY s.collected_date DESC NULLS LAST, s.procedure_specimen_id DESC");
    objects(conn, query, binds).await
}
