//! Questionnaire responses, as OpenEMR's `QuestionnaireResponseService::search`
//! reads them (`src/Services/QuestionnaireResponseService.php`). The visit is
//! the response's own, else the one its assessment form is filed under, and in
//! either case the patient's.

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

const RESPONSES: &str = "SELECT q.uuid::text AS uuid, q.version::text AS version, q.status, \
    q.questionnaire_id, q.questionnaire_name, r.uuid::text AS quuid, p.uuid::text AS puuid, \
    e.uuid::text AS euuid, e.sensitivity, q.creator_user_id::text AS creator, \
    CASE WHEN coalesce(u.npi, '') <> '' AND coalesce(u.username, '') <> '' \
      THEN u.uuid::text END AS creator_uuid, \
    to_char(q.create_time, 'YYYY-MM-DD HH24:MI:SS') AS create_time, \
    to_char(coalesce(q.last_updated, q.create_time), 'YYYY-MM-DD HH24:MI:SS') AS last_update, \
    q.questionnaire_response \
  FROM questionnaire_response q \
  LEFT JOIN questionnaire_repository r ON r.id = q.questionnaire_foreign_id \
  LEFT JOIN patient_data p ON p.pid = q.patient_id \
  LEFT JOIN users u ON u.id = q.creator_user_id \
  LEFT JOIN LATERAL (SELECT x.uuid, x.sensitivity FROM form_encounter x \
    WHERE x.pid = q.patient_id AND x.encounter = coalesce(q.encounter, \
      (SELECT f.encounter FROM form_questionnaire_assessments a \
         JOIN forms f ON f.form_id = a.id AND f.pid = a.pid AND f.deleted = 0 \
          AND f.formdir COLLATE openemr_ci = 'questionnaire_assessments' \
        WHERE a.response_id COLLATE openemr_ci = q.response_id AND a.pid = q.patient_id \
        ORDER BY f.id LIMIT 1)) \
    LIMIT 1) e ON TRUE \
  WHERE q.uuid IS NOT NULL";

/// What to find: every set is one that a response must meet.
#[derive(Debug, Default)]
pub struct Search {
    /// The response's uuid.
    pub ids: Vec<Vec<Uuid>>,
    /// The patient's uuid.
    pub patients: Vec<Vec<Uuid>>,
    /// The questionnaire's uuid.
    pub questionnaires: Vec<Vec<Uuid>>,
}

/// The responses `search` finds, the newest first.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    search: &Search,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = RESPONSES.to_owned();
    for set in &search.ids {
        within(&mut query, &mut binds, &["q.uuid"], set);
    }
    for set in &search.patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    for set in &search.questionnaires {
        within(&mut query, &mut binds, &["r.uuid"], set);
    }
    query.push_str(" ORDER BY q.create_time DESC, q.id DESC");
    objects(conn, query, binds).await
}
