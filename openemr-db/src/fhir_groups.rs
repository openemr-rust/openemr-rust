//! Each practitioner's patients as a group, as OpenEMR's
//! `GroupService::searchPatientProviderGroups` reads them
//! (`src/Services/GroupService.php`): a group's uuid is the one `uuid_mapping`
//! gives a user, and its members are the patients naming them as provider.

use serde_json::{Map, Value};
use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

/// One row a member, and one without a patient for a group with none.
const MEMBERS: &str = "SELECT m.uuid::text AS uuid, \
    concat_ws(' ', nullif(u.fname, ''), nullif(u.mname, ''), nullif(u.lname, '')) AS provider, \
    p.uuid::text AS puuid, \
    to_char(p.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS patient_last_updated, \
    to_char(greatest(m.created, max(p.last_updated) OVER (PARTITION BY m.uuid)), \
      'YYYY-MM-DD HH24:MI:SS') AS last_update \
  FROM uuid_mapping m \
  JOIN users u ON u.uuid = m.target_uuid \
  LEFT JOIN patient_data p ON p.providerid = u.id \
  WHERE m.resource COLLATE openemr_ci = 'Group' AND coalesce(u.npi, '') <> ''";

/// Give every user a group uuid who has none.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn map_all(conn: &mut PgConnection) -> Result<(), Error> {
    let mut tx = conn.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('Group uuids'))")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "WITH made AS (INSERT INTO uuid_mapping (uuid, resource, \"table\", target_uuid, created) \
           SELECT gen_random_uuid(), 'Group', 'users', t.uuid, CURRENT_TIMESTAMP(0) \
             FROM users t WHERE t.uuid IS NOT NULL AND NOT EXISTS ( \
               SELECT 1 FROM uuid_mapping m \
                WHERE m.target_uuid = t.uuid AND m.resource COLLATE openemr_ci = 'Group') \
           RETURNING uuid) \
         INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, \
           document_drive, mapped, created) \
         SELECT uuid, 'users', 'uuid', '', '', 0, 1, CURRENT_TIMESTAMP(0) FROM made",
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// The rows of the groups whose uuid is in every set of `ids` and that hold a
/// patient of every set of `patients`, by user and patient.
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
    let mut query = MEMBERS.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["m.uuid"], set);
    }
    for set in patients {
        query.push_str(" AND EXISTS (SELECT 1 FROM patient_data q WHERE q.providerid = u.id");
        within(&mut query, &mut binds, &["q.uuid"], set);
        query.push(')');
    }
    query.push_str(" ORDER BY u.id, p.pid");
    objects(conn, query, binds).await
}
