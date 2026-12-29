//! Occupations, sexual orientation and pregnancy, as OpenEMR's employer,
//! patient and screening history observation services read them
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
  LEFT JOIN list_options o ON o.list_id COLLATE openemr_ci = 'OccupationODH' \
    AND o.option_id COLLATE openemr_ci = x.occupation \
  LEFT JOIN list_options i ON i.list_id COLLATE openemr_ci = 'IndustryODH' \
    AND i.option_id COLLATE openemr_ci = x.industry \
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

/// The occupations in every set of `ids` of the patients in every set of
/// `patients`, by row.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn occupations(
    conn: &mut PgConnection,
    ids: &[Vec<Uuid>],
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = OCCUPATIONS.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["x.uuid"], set);
    }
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

const PREGNANCIES: &str = "SELECT x.uuid::text AS uuid, p.uuid::text AS puuid, \
    e.uuid::text AS euuid, e.sensitivity, x.pregnancy_status, s.codes AS status_codes, \
    s.title AS status_title, x.pregnancy_intent, i.codes AS intent_codes, i.title AS intent_title, \
    to_char(x.created_at, 'YYYY-MM-DD HH24:MI:SS') AS date, \
    to_char(x.updated_at, 'YYYY-MM-DD HH24:MI:SS') AS last_update, a.uuid::text AS user_uuid \
  FROM form_history_sdoh x \
  JOIN patient_data p ON p.pid = x.pid \
  LEFT JOIN form_encounter e ON e.encounter = x.encounter AND e.pid = x.pid \
  LEFT JOIN list_options s ON s.list_id COLLATE openemr_ci = 'pregnancy_status' \
    AND s.option_id COLLATE openemr_ci = x.pregnancy_status \
  LEFT JOIN list_options i ON i.list_id COLLATE openemr_ci = 'pregnancy_intent' \
    AND i.option_id COLLATE openemr_ci = x.pregnancy_intent \
  LEFT JOIN users a ON a.id = x.updated_by \
  WHERE x.uuid IS NOT NULL \
    AND (coalesce(x.pregnancy_status, '') <> '' OR coalesce(x.pregnancy_intent, '') <> '')";

/// The screening histories that say anything of pregnancy, in every set of
/// `histories` and of the patients in every set of `patients`, by row.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn pregnancies(
    conn: &mut PgConnection,
    histories: &[Vec<Uuid>],
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = PREGNANCIES.to_owned();
    for set in histories {
        within(&mut query, &mut binds, &["x.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY x.id");
    objects(conn, query, binds).await
}
