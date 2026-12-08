//! What FHIR's vital sign observations need beyond the vitals themselves:
//! the uuid of each observation (`UuidMapping`) and the encounter's
//! sensitivity.

use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

use crate::Error;
use crate::password::comb_uuid;

const PATH: &str = "category=vital-signs&code=";

/// The uuid of each of the observations `codes` of the vitals `form`, in
/// that order, made where there is none.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn observation_ids(
    conn: &mut PgConnection,
    form: Uuid,
    codes: &[&str],
) -> Result<Vec<Uuid>, Error> {
    let mut tx = conn.begin().await?;
    // One maker at a time for a form, so no observation gets two uuids.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
        .bind(form.to_string())
        .execute(&mut *tx)
        .await?;
    let found: Vec<(String, Uuid)> = sqlx::query_as(
        "SELECT resource_path, uuid FROM uuid_mapping \
          WHERE target_uuid = $1 AND resource = 'Observation' AND resource_path IS NOT NULL \
          ORDER BY id",
    )
    .bind(form)
    .fetch_all(&mut *tx)
    .await?;
    let mut out = Vec::new();
    for code in codes {
        let path = format!("{PATH}{code}");
        if let Some((_, uuid)) = found.iter().find(|(p, _)| *p == path) {
            out.push(*uuid);
            continue;
        }
        let uuid = comb_uuid();
        sqlx::query(
            "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created) \
             VALUES ($1, 'form_vitals', 'uuid', '', '', 0, 1, CURRENT_TIMESTAMP(0))",
        )
        .bind(uuid)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO uuid_mapping (uuid, resource, resource_path, \"table\", target_uuid, created) \
             VALUES ($1, 'Observation', $2, 'form_vitals', $3, CURRENT_TIMESTAMP(0))",
        )
        .bind(uuid)
        .bind(path)
        .bind(form)
        .execute(&mut *tx)
        .await?;
        out.push(uuid);
    }
    tx.commit().await?;
    Ok(out)
}

/// The vitals form and the code of the observation `uuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn observation(
    conn: &mut PgConnection,
    uuid: Uuid,
) -> Result<Option<(Uuid, String)>, Error> {
    let found: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT target_uuid, resource_path FROM uuid_mapping \
          WHERE uuid = $1 AND resource = 'Observation' AND \"table\" = 'form_vitals' \
            AND resource_path IS NOT NULL LIMIT 1",
    )
    .bind(uuid)
    .fetch_optional(conn)
    .await?;
    Ok(found.and_then(|(form, path)| Some((form, path.strip_prefix(PATH)?.to_owned()))))
}

/// The sensitivity of the encounter `uuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn sensitivity(conn: &mut PgConnection, uuid: Uuid) -> Result<Option<String>, Error> {
    Ok(sqlx::query_scalar::<_, Option<String>>(
        "SELECT sensitivity FROM form_encounter WHERE uuid = $1 LIMIT 1",
    )
    .bind(uuid)
    .fetch_optional(conn)
    .await?
    .flatten())
}
