//! The latest social history of each patient, as OpenEMR's
//! `SocialHistoryService::search` reads it for FHIR.

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

const SELECT: &str = "SELECT h.uuid::text AS uuid, p.uuid::text AS puuid, h.tobacco, \
    to_char(h.date, 'YYYY-MM-DD HH24:MI:SS') AS \"date\", u.uuid::text AS user_uuid, \
    s.title AS smoking_title, s.codes AS smoking_codes \
  FROM history_data h \
  JOIN (SELECT max(id) AS id FROM history_data GROUP BY pid) latest ON latest.id = h.id \
  JOIN patient_data p ON p.pid = h.pid \
  LEFT JOIN users u ON u.id = h.created_by \
  LEFT JOIN list_options s ON s.list_id COLLATE openemr_ci = 'smoking_status' \
    AND s.option_id = split_part(h.tobacco, '|', 4) COLLATE openemr_ci \
  WHERE h.uuid IS NOT NULL AND coalesce(h.tobacco, '') <> ''";

/// The latest histories recording tobacco, of every patient in every set of
/// `patients`, or the entry `only` when that is one of them.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn tobacco(
    conn: &mut PgConnection,
    only: Option<Uuid>,
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = SELECT.to_owned();
    if let Some(uuid) = only {
        within(&mut query, &mut binds, &["h.uuid"], &[uuid]);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY h.id");
    objects(conn, query, binds).await
}
