//! Observation form entries as OpenEMR's `ObservationService::search` reads
//! them (`src/Services/ObservationService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::{Bind, objects};

/// An entry that is active and whose form has not been deleted.
macro_rules! current {
    ($row:literal) => {
        concat!(
            $row,
            ".activity = 1 AND NOT (EXISTS (SELECT 1 FROM forms g WHERE g.formdir COLLATE openemr_ci = 'observation' \
               AND g.form_id = ",
            $row,
            ".form_id AND g.pid = ",
            $row,
            ".pid AND g.deleted = 1) \
             AND NOT EXISTS (SELECT 1 FROM forms g WHERE g.formdir COLLATE openemr_ci = 'observation' \
               AND g.form_id = ",
            $row,
            ".form_id AND g.pid = ",
            $row,
            ".pid AND g.deleted = 0))"
        )
    };
}

const ENTRIES: &str = concat!(
    "SELECT o.id::text AS id, o.uuid::text AS uuid, p.uuid::text AS puuid, e.uuid::text AS euuid, \
       e.sensitivity, o.code, o.description, o.ob_value, o.ob_unit, o.ob_value_code_description, \
       o.ob_status, o.ob_type, t.title AS type_title, o.category, y.title AS category_title, \
       to_char(o.date, 'YYYY-MM-DD HH24:MI:SS') AS date, \
       to_char(o.date_end, 'YYYY-MM-DD HH24:MI:SS') AS date_end, \
       a.uuid::text AS user_uuid, \
       CASE WHEN a.uuid IS NULL AND coalesce(o.\"user\", '') = '' \
         AND o.questionnaire_item_link_id IS NOT NULL THEN '1' END AS by_patient, \
       h.uuid::text AS parent_uuid, r.uuid::text AS response_uuid \
     FROM form_observation o \
     JOIN patient_data p ON p.pid = o.pid \
     LEFT JOIN form_encounter e ON e.encounter::text = o.encounter AND e.pid = o.pid \
     LEFT JOIN list_options t ON t.list_id COLLATE openemr_ci = 'Observation_Types' \
       AND t.option_id COLLATE openemr_ci = o.ob_type \
     LEFT JOIN list_options y ON y.list_id COLLATE openemr_ci = 'Observation_Types' \
       AND y.option_id COLLATE openemr_ci = o.category \
     LEFT JOIN LATERAL (SELECT uuid FROM users WHERE users.username COLLATE openemr_ci = o.\"user\" \
       AND users.username <> '' ORDER BY id LIMIT 1) a ON TRUE \
     LEFT JOIN form_observation h ON h.id = o.parent_observation_id AND h.pid = o.pid AND ",
    current!("h"),
    " LEFT JOIN questionnaire_response r ON r.id = o.questionnaire_response_id \
     WHERE o.uuid IS NOT NULL AND coalesce(o.code, '') <> '' AND ",
    current!("o")
);

const PARTS: &str = concat!(
    "SELECT o.uuid::text AS uuid FROM form_observation o \
     JOIN form_observation h ON h.id = o.parent_observation_id AND h.pid = o.pid \
     WHERE h.id::text = $1 AND o.uuid IS NOT NULL AND coalesce(o.code, '') <> '' AND ",
    current!("o"),
    " ORDER BY o.id"
);

/// The entries whose uuid is in every set of `ids` and whose patient is in
/// every set of `patients`, the latest first.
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
    let mut query = ENTRIES.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["o.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY o.date DESC NULLS LAST, o.parent_observation_id NULLS FIRST, o.id");
    objects(conn, query, binds).await
}

/// The uuids of the entries that are parts of the one numbered `entry`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn parts(conn: &mut PgConnection, entry: &str) -> Result<Vec<Map<String, Value>>, Error> {
    let of = vec![Bind::Text(entry.to_owned())];
    objects(conn, PARTS.to_owned(), of).await
}
