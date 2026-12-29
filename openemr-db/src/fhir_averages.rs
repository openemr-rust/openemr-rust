//! The blood pressure readings that average blood pressures are made from.
//! OpenEMR stores the averages (`VitalsCalculatedService`); here they are made
//! when asked for (`fhir:FH7.155`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

/// A form's two pressures, both recorded, on a form that is not deleted.
const READINGS: &str = "SELECT v.uuid::text AS form_uuid, p.uuid::text AS puuid, \
    e.uuid::text AS euuid, e.sensitivity, trim(v.bps) AS systolic, trim(v.bpd) AS diastolic, \
    to_char(v.date, 'YYYY-MM-DD HH24:MI:SS') AS date, \
    CASE WHEN v.date > LOCALTIMESTAMP - interval '3 days' AND v.date <= LOCALTIMESTAMP \
      THEN '1' END AS recent \
  FROM form_vitals v \
  JOIN forms f ON f.form_id = v.id AND f.pid = v.pid \
    AND f.formdir COLLATE openemr_ci = 'vitals' AND f.deleted = 0 \
  JOIN patient_data p ON p.pid = f.pid \
  LEFT JOIN form_encounter e ON e.pid = f.pid AND e.encounter = f.encounter \
  WHERE v.uuid IS NOT NULL AND v.date IS NOT NULL \
    AND trim(v.bps) ~ '^[0-9]*[1-9][0-9]*([.][0-9]+)?$' \
    AND trim(v.bpd) ~ '^[0-9]*[1-9][0-9]*([.][0-9]+)?$'";

/// The readings of the patients in every set of `patients`, or of the one
/// encounter, each patient's together and the latest first.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn readings(
    conn: &mut PgConnection,
    patients: &[Vec<Uuid>],
    encounter: Option<Uuid>,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = READINGS.to_owned();
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    if let Some(encounter) = encounter {
        within(&mut query, &mut binds, &["e.uuid"], &[encounter]);
    }
    query.push_str(" ORDER BY p.pid, v.date DESC, v.id DESC");
    objects(conn, query, binds).await
}
