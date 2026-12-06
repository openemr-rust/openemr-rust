//! Idle timeout as OpenEMR's `SessionTracker` keeps it (AC4.64): a row per
//! signed-in session, its `last_updated` moved on by each request.
//!
//! Times are whole seconds, truncated as MySQL's `NOW()` gives them: a
//! `timestamptz(0)` column would otherwise round `now()` up, into the
//! future of the next request.

use sqlx::PgConnection;
use sqlx::types::Uuid;

use crate::Error;
use crate::password::comb_uuid;

/// Start tracking a session that has just signed in
/// (`setupSessionDatabaseTracker`), clearing rows idle for over 7 days.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn start(conn: &mut PgConnection) -> Result<Uuid, Error> {
    let uuid = comb_uuid();
    sqlx::query!("DELETE FROM session_tracker WHERE last_updated < now() - interval '7 days'")
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "INSERT INTO session_tracker (uuid, created, last_updated)
         VALUES ($1, date_trunc('second', now()), date_trunc('second', now()))",
        uuid
    )
    .execute(&mut *conn)
    .await?;
    Ok(uuid)
}

/// Whether the session has been idle longer than `timeout` seconds
/// (`isSessionExpired`): also when it has no row, or a row from the
/// future. When not, and `touch`, its idle time starts again
/// (`updateSessionExpiration`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn expired(
    conn: &mut PgConnection,
    uuid: Option<Uuid>,
    timeout: i64,
    touch: bool,
) -> Result<bool, Error> {
    let Some(uuid) = uuid else {
        return Ok(true);
    };
    let idle = sqlx::query_scalar!(
        r#"SELECT EXTRACT(EPOCH FROM date_trunc('second', now()) - date_trunc('second', last_updated))::int8 AS idle
           FROM session_tracker WHERE uuid = $1"#,
        uuid
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten();
    let Some(idle) = idle else {
        return Ok(true);
    };
    if idle < 0 || idle > timeout {
        return Ok(true);
    }
    if touch {
        sqlx::query!(
            "UPDATE session_tracker SET last_updated = date_trunc('second', now()) WHERE uuid = $1",
            uuid
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(false)
}
