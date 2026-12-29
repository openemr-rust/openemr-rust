//! Allergies as OpenEMR's `AllergyIntoleranceService::search` reads them
//! (`src/Services/AllergyIntoleranceService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

const SELECT: &str = "SELECT l.uuid::text AS uuid, p.uuid::text AS puuid, l.title, l.diagnosis, \
    l.severity_al, l.outcome::text AS outcome, l.verification, v.title AS verification_title, \
    l.reaction, r.title AS reaction_title, r.codes AS reaction_codes, \
    to_char(l.enddate, 'YYYY-MM-DD HH24:MI:SS') AS enddate, \
    to_char(l.modifydate, 'YYYY-MM-DD HH24:MI:SS') AS last_update, \
    CASE WHEN u.npi <> '' THEN u.uuid::text END AS recorder_uuid \
  FROM lists l \
  JOIN patient_data p ON p.pid = l.pid \
  LEFT JOIN list_options r ON r.list_id COLLATE openemr_ci = 'reaction' \
    AND r.option_id = l.reaction COLLATE openemr_ci \
  LEFT JOIN list_options v ON v.list_id COLLATE openemr_ci = 'allergyintolerance-verification' \
    AND v.option_id = l.verification COLLATE openemr_ci \
  LEFT JOIN users u ON u.username = l.\"user\" COLLATE openemr_ci AND u.username <> '' \
  WHERE l.type = 'allergy'";

/// The allergies whose uuid is in every set of `ids` and whose patient is in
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
    query.push_str(" ORDER BY l.id, u.id");
    let mut rows = objects(conn, query, binds).await?;
    // Users who share a username would repeat the row; OpenEMR keeps one.
    rows.dedup_by(|later, first| later.get("uuid") == first.get("uuid"));
    Ok(rows)
}
