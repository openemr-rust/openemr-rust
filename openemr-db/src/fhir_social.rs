//! Occupations and sexual orientation, as OpenEMR's employer and patient
//! observation services read them
//! (`src/Services/FHIR/Observation/FhirObservationEmployerService.php`,
//! `FhirObservationPatientService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

const OCCUPATIONS: &str = "SELECT x.uuid::text AS uuid, p.uuid::text AS puuid, \
    x.occupation AS value, o.codes AS value_codes, o.title AS value_title, \
    x.industry, i.codes AS industry_codes, i.title AS industry_title, \
    to_char(coalesce(x.start_date, x.date), 'YYYY-MM-DD HH24:MI:SS') AS date, \
    to_char(x.end_date, 'YYYY-MM-DD HH24:MI:SS') AS date_end, \
    to_char(x.date, 'YYYY-MM-DD HH24:MI:SS') AS last_update, a.uuid::text AS user_uuid \
  FROM employer_data x \
  JOIN patient_data p ON p.pid = x.pid \
  LEFT JOIN list_options o ON o.list_id = 'OccupationODH' AND o.option_id = x.occupation \
  LEFT JOIN list_options i ON i.list_id = 'IndustryODH' AND i.option_id = x.industry \
  LEFT JOIN users a ON a.id = x.created_by \
  WHERE x.uuid IS NOT NULL AND (coalesce(x.occupation, '') <> '' OR coalesce(x.industry, '') <> '')";

const ORIENTATIONS: &str = "SELECT p.uuid::text AS uuid, p.uuid::text AS puuid, \
    p.sexual_orientation AS value, o.codes AS value_codes, o.title AS value_title, \
    to_char(p.date, 'YYYY-MM-DD HH24:MI:SS') AS date, \
    to_char(p.date, 'YYYY-MM-DD HH24:MI:SS') AS last_update, a.uuid::text AS user_uuid \
  FROM patient_data p \
  LEFT JOIN list_options o ON o.list_id = 'sexual_orientation' \
    AND o.option_id = p.sexual_orientation \
  LEFT JOIN users a ON a.id = p.providerid \
  WHERE p.uuid IS NOT NULL AND coalesce(p.sexual_orientation, '') <> ''";

/// The occupations of the patients in every set of `patients`, by row.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn occupations(
    conn: &mut PgConnection,
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = OCCUPATIONS.to_owned();
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY x.id");
    objects(conn, query, binds).await
}

/// The recorded sexual orientations of the patients in every set of
/// `patients`, by patient number; each `uuid` is the patient's.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn orientations(
    conn: &mut PgConnection,
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = ORIENTATIONS.to_owned();
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY p.pid");
    objects(conn, query, binds).await
}
