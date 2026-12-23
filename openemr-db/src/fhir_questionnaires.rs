//! The questionnaire repository, as OpenEMR's `QuestionnaireService` reads it
//! (`src/Services/QuestionnaireService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

const SELECT: &str = "SELECT q.uuid::text AS uuid, q.version::text AS version, q.name, q.status, \
    q.source_url, q.code, q.questionnaire, \
    to_char(q.modified_date, 'YYYY-MM-DD HH24:MI:SS') AS last_update \
  FROM questionnaire_repository q WHERE q.uuid IS NOT NULL";

/// The questionnaires whose uuid is in every set of `ids`, by id.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    ids: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = SELECT.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["q.uuid"], set);
    }
    query.push_str(" ORDER BY q.id");
    objects(conn, query, binds).await
}
