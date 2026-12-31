//! Locations as OpenEMR's `LocationService` reads them: homes of patients and
//! users, and facilities, each by the uuid `uuid_mapping` gives it.

use serde_json::{Map, Value};
use sqlx::{AssertSqlSafe, Connection as _, PgConnection};
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

/// What a location is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// A patient's home.
    PatientHome,
    /// A facility.
    Facility,
    /// A user's home.
    UserHome,
}

/// The kinds, in the order they are listed.
pub const PLACES: [Place; 3] = [Place::PatientHome, Place::Facility, Place::UserHome];

impl Place {
    const fn table(self) -> &'static str {
        match self {
            Self::PatientHome => "patient_data",
            Self::Facility => "facility",
            Self::UserHome => "users",
        }
    }

    const fn columns(self) -> &'static str {
        match self {
            Self::PatientHome => {
                "t.uuid::text AS owner, \
                 t.street, t.city, t.state, t.postal_code, t.country_code AS country, \
                 t.phone_cell AS phone, t.email, \
                 to_char(t.date, 'YYYY-MM-DD HH24:MI:SS') AS last_updated"
            }
            Self::Facility => {
                "t.name, t.facility_npi AS npi, t.pos_code::text AS pos, t.street, t.city, \
                 t.state, t.postal_code, t.country_code AS country, t.phone, t.fax, \
                 t.website AS url, t.email, \
                 to_char(t.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS last_updated"
            }
            Self::UserHome => {
                "t.street, t.city, t.state, t.zip AS postal_code, t.country_code AS country, \
                 t.phone, t.fax, t.url, t.email, \
                 to_char(t.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS last_updated"
            }
        }
    }
}

/// Give every patient, facility and user with a uuid, and no location uuid,
/// one (`UuidMapping::createMissingResourceUuids`).
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn map_all(conn: &mut PgConnection) -> Result<(), Error> {
    let mut tx = conn.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('Location uuids'))")
        .execute(&mut *tx)
        .await?;
    for place in PLACES {
        let table = place.table();
        // Safe: `table` is a constant.
        sqlx::query(AssertSqlSafe(format!(
            "WITH made AS (INSERT INTO uuid_mapping (uuid, resource, \"table\", target_uuid, created) \
               SELECT gen_random_uuid(), 'Location', '{table}', t.uuid, CURRENT_TIMESTAMP(0) \
                 FROM {table} t WHERE t.uuid IS NOT NULL AND NOT EXISTS ( \
                   SELECT 1 FROM uuid_mapping m \
                    WHERE m.target_uuid = t.uuid AND m.resource COLLATE openemr_ci = 'Location') \
               RETURNING uuid) \
             INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, \
               document_drive, mapped, created) \
             SELECT uuid, '{table}', 'uuid', '', '', 0, 1, CURRENT_TIMESTAMP(0) FROM made"
        )))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The locations of the kind `place` whose uuid is in every set of `ids`; of
/// patients' homes, only those of `patient` when given.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    place: Place,
    ids: &[Vec<Uuid>],
    patient: Option<Uuid>,
) -> Result<Vec<Map<String, Value>>, Error> {
    let key = match place {
        Place::PatientHome => "t.pid",
        Place::Facility | Place::UserHome => "t.id",
    };
    let mut binds = Vec::new();
    let mut query = format!(
        "SELECT m.uuid::text AS uuid, {} FROM {} t \
           JOIN uuid_mapping m ON m.target_uuid = t.uuid \
             AND m.resource COLLATE openemr_ci = 'Location' \
          WHERE TRUE",
        place.columns(),
        place.table()
    );
    for set in ids {
        within(&mut query, &mut binds, &["m.uuid"], set);
    }
    if place == Place::PatientHome
        && let Some(patient) = patient
    {
        within(&mut query, &mut binds, &["t.uuid"], &[patient]);
    }
    query.push_str(" ORDER BY ");
    query.push_str(key);
    objects(conn, query, binds).await
}
