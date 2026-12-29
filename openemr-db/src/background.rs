//! The `background_services` table (`AP6.119`–`AP6.122`), as OpenEMR's
//! `BackgroundServiceRegistry` and `BackgroundServiceRunner` use it.

use sqlx::PgConnection;

/// A service as a request names it.
#[derive(Debug, Clone)]
pub struct Service {
    /// Its name.
    pub name: String,
    /// Its title.
    pub title: String,
    /// Whether it is turned on.
    pub active: bool,
    /// Whether its lease is live.
    pub running: bool,
    /// Minutes between runs; 0 runs only when forced.
    pub execute_interval: i32,
    /// When it is next due, `YYYY-MM-DD HH:MM:SS`.
    pub next_run: String,
    /// The PHP function that does its work.
    pub function: String,
}

/// Why a lease was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Another lease is live.
    AlreadyRunning,
    /// `next_run` is still ahead.
    NotDue,
}

/// The minutes a run's lease lasts (`AP6.121`).
#[must_use]
pub fn lease_minutes(execute_interval: i32) -> i32 {
    execute_interval.saturating_mul(2).clamp(60, 1440)
}

/// Every service by `sort_order`, then name; or only the one `name` names.
///
/// # Errors
///
/// [`crate::Error`] when the database fails.
pub async fn services(
    conn: &mut PgConnection,
    name: Option<&str>,
) -> Result<Vec<Service>, crate::Error> {
    let found = sqlx::query_as!(
        Service,
        r#"SELECT name, title, active <> 0 AS "active!",
                  COALESCE(lock_expires_at > LOCALTIMESTAMP, false) AS "running!",
                  execute_interval,
                  to_char(next_run, 'YYYY-MM-DD HH24:MI:SS') AS "next_run!", function
           FROM background_services
           WHERE $1::text IS NULL OR name COLLATE openemr_ci = $1
           ORDER BY sort_order, name COLLATE openemr_ci, name COLLATE "C""#,
        name
    )
    .fetch_all(conn)
    .await?;
    Ok(found)
}

/// Take the lease of `service` and set when it is next due (`AP6.121`).
///
/// # Errors
///
/// [`crate::Error`] when the database fails.
pub async fn acquire(
    conn: &mut PgConnection,
    service: &Service,
    force: bool,
) -> Result<Result<(), Refused>, crate::Error> {
    let taken = sqlx::query!(
        "UPDATE background_services
         SET running = 1,
             lock_expires_at = LOCALTIMESTAMP + make_interval(mins => $2),
             next_run = CURRENT_TIMESTAMP + make_interval(mins => $3)
         WHERE name COLLATE openemr_ci = $1
           AND (lock_expires_at IS NULL OR lock_expires_at < LOCALTIMESTAMP)
           AND ($4 OR CURRENT_TIMESTAMP > next_run)",
        service.name,
        lease_minutes(service.execute_interval),
        service.execute_interval,
        force
    )
    .execute(&mut *conn)
    .await?;
    if taken.rows_affected() > 0 {
        return Ok(Ok(()));
    }
    let live = sqlx::query_scalar!(
        r#"SELECT 1 AS "live!" FROM background_services
           WHERE name COLLATE openemr_ci = $1 AND lock_expires_at > LOCALTIMESTAMP"#,
        service.name
    )
    .fetch_optional(conn)
    .await?;
    Ok(Err(if live.is_some() || force {
        Refused::AlreadyRunning
    } else {
        Refused::NotDue
    }))
}

/// End the lease of the service `name`.
///
/// # Errors
///
/// [`crate::Error`] when the database fails.
pub async fn release(conn: &mut PgConnection, name: &str) -> Result<(), crate::Error> {
    sqlx::query!(
        "UPDATE background_services SET running = 0, lock_expires_at = NULL WHERE name COLLATE openemr_ci = $1",
        name
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Take, until `conn`'s transaction ends, the one lock a run of every due
/// service holds (`AP6.122`); false when another holds it.
///
/// # Errors
///
/// [`crate::Error`] when the database fails.
pub async fn lock_all(conn: &mut PgConnection) -> Result<bool, crate::Error> {
    let got = sqlx::query_scalar!(
        r#"SELECT pg_try_advisory_xact_lock(hashtext('openemr.bg_orchestrator')) AS "got!""#
    )
    .fetch_one(conn)
    .await?;
    Ok(got)
}

#[cfg(test)]
mod tests {
    use super::lease_minutes;

    #[test]
    fn a_lease_is_twice_the_interval_within_an_hour_and_a_day() {
        assert_eq!(lease_minutes(0), 60);
        assert_eq!(lease_minutes(5), 60);
        assert_eq!(lease_minutes(240), 480);
        assert_eq!(lease_minutes(i32::MAX), 1440);
    }
}
