//! A user changing their own password (`AC4.51`–`AC4.53`), as
//! `AuthUtils::updatePassword` does it for `$activeUser == $targetUser`.

use std::time::{SystemTime, UNIX_EPOCH};

use openemr_auth::rules::{Rejection, check_form, reused};
use openemr_auth::{hash, verify};
use sqlx::PgConnection;

use crate::Error;
use crate::audit::new_event;
use crate::login::{Client, Settings};

struct PasswordRow {
    id: i64,
    password: Option<String>,
    password_history1: Option<String>,
    password_history2: Option<String>,
    password_history3: Option<String>,
    password_history4: Option<String>,
    uuid: Option<sqlx::types::Uuid>,
}

/// Why a change was refused, with OpenEMR's message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// No current password given.
    Empty,
    /// No stored password.
    NotFound,
    /// The current password is wrong.
    Incorrect,
    /// The new password breaks a rule.
    Rule(Rejection),
}

impl Refusal {
    /// The message OpenEMR shows.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Refusal::Empty => "Password update error! Empty username or password.",
            Refusal::NotFound => "Password update error!",
            Refusal::Incorrect => "Incorrect password!",
            Refusal::Rule(rejection) => rejection.message(),
        }
    }
}

/// A timestamp-first COMB uuid, as OpenEMR's `UuidRegistry` makes: the
/// first 48 bits are microseconds since 1970, the rest a random version 4
/// uuid's.
#[must_use]
pub fn comb_uuid() -> sqlx::types::Uuid {
    let mut bytes = *sqlx::types::Uuid::new_v4().as_bytes();
    let micros = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_micros());
    let stamp = u64::try_from(micros).unwrap_or(u64::MAX).to_be_bytes();
    bytes[..6].copy_from_slice(&stamp[2..]);
    sqlx::types::Uuid::from_bytes(bytes)
}

/// Change `username`'s own password (`AC4.51`–`AC4.53`), logging the
/// outcome. Run it in a transaction and commit it either way: it holds the
/// audit row (`AU5.4`), and on success the change and the token
/// revocation stand or fall together.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn change_own(
    conn: &mut PgConnection,
    username: &str,
    group: &str,
    current: &str,
    new: &str,
    client: &Client,
    settings: &Settings,
) -> Result<Result<(), Refusal>, Error> {
    let ip = client.display();
    let fail_head = format!("Password change Failure for self: {ip}");
    if username.is_empty() || current.is_empty() || current == "0" {
        let comment = format!("Password change Failure: {ip} empty username or password");
        new_event(conn, "password", username, group, false, &comment).await?;
        return Ok(Err(Refusal::Empty));
    }
    let row = sqlx::query_as!(
        PasswordRow,
        r#"SELECT s.id, s.password, s.password_history1, s.password_history2,
                  s.password_history3, s.password_history4, u.uuid
           FROM users_secure s JOIN users u ON u.id = s.id
           WHERE s.username = $1 ORDER BY s.id LIMIT 1"#,
        username
    )
    .fetch_optional(&mut *conn)
    .await?;
    let outcome = judge(row.as_ref(), current, new, settings)
        .map_err(|(refusal, text)| (refusal, format!("{fail_head} {text}")));
    if let Err((refusal, comment)) = outcome {
        new_event(conn, "password-change", username, group, false, &comment).await?;
        return Ok(Err(refusal));
    }
    let Some(row) = row else {
        return Ok(Err(Refusal::NotFound));
    };
    let new_hash =
        hash(&settings.policy, new).map_err(|_| Error::Transport("cannot hash a password"))?;
    let keep_history = settings.rules.history != 0;
    sqlx::query!(
        r#"UPDATE users_secure SET last_update_password = LOCALTIMESTAMP(0), login_fail_counter = 0,
             last_login_fail = NULL, auto_block_emailed = 0, password = $2,
             password_history1 = CASE WHEN $3 THEN password ELSE password_history1 END,
             password_history2 = CASE WHEN $3 THEN password_history1 ELSE password_history2 END,
             password_history3 = CASE WHEN $3 THEN password_history2 ELSE password_history3 END,
             password_history4 = CASE WHEN $3 THEN password_history3 ELSE password_history4 END
           WHERE id = $1"#,
        row.id,
        new_hash,
        keep_history
    )
    .execute(&mut *conn)
    .await?;
    let uuid = match row.uuid {
        Some(uuid) => uuid,
        None => backfill_uuid(conn, row.id).await?,
    };
    // Tokens name the user by uuid text (AC4.52).
    let user_id = uuid.to_string();
    // A code not yet redeemed would still give tokens (AC4.190).
    sqlx::query("UPDATE oauth_trusted_user SET code = NULL WHERE user_id = $1")
        .bind(&user_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "UPDATE api_refresh_token SET revoked = 1 WHERE user_id = $1 AND revoked = 0",
        user_id
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE api_token SET revoked = 1 WHERE user_id = $1 AND revoked = 0",
        user_id
    )
    .execute(&mut *conn)
    .await?;
    let comment = format!("Password change Success for self: {ip}");
    new_event(conn, "password-change", username, group, true, &comment).await?;
    Ok(Ok(()))
}

/// The checks of `updatePassword` in order, with the log text of the first
/// that fails.
fn judge(
    row: Option<&PasswordRow>,
    current: &str,
    new: &str,
    settings: &Settings,
) -> Result<(), (Refusal, &'static str)> {
    let stored = row
        .and_then(|r| r.password.as_deref())
        .filter(|p| !p.is_empty())
        .ok_or((Refusal::NotFound, "Current user password not found"))?;
    if !verify(current, stored) {
        return Err((Refusal::Incorrect, "Incorrect password"));
    }
    check_form(&settings.rules, new)
        .map_err(|rejection| (Refusal::Rule(rejection), rejection.log_text()))?;
    let remembered = row.map_or([None; 4], |r| {
        [
            r.password_history1.as_deref(),
            r.password_history2.as_deref(),
            r.password_history3.as_deref(),
            r.password_history4.as_deref(),
        ]
    });
    if reused(&settings.rules, new, stored, remembered) {
        return Err((
            Refusal::Rule(Rejection::Reused),
            Rejection::Reused.log_text(),
        ));
    }
    Ok(())
}

/// The user's UUID, made and registered when missing
/// (`AuthorizationController::getUserUuid`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn user_uuid(conn: &mut PgConnection, id: i64) -> Result<sqlx::types::Uuid, Error> {
    let found: Option<Option<sqlx::types::Uuid>> =
        sqlx::query_scalar("SELECT uuid FROM users WHERE id = $1")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
    match found.flatten() {
        Some(uuid) => Ok(uuid),
        None => backfill_uuid(conn, id).await,
    }
}

/// `UuidRegistry::createMissingUuidForRow('users', 'id', id)`.
async fn backfill_uuid(conn: &mut PgConnection, id: i64) -> Result<sqlx::types::Uuid, Error> {
    let uuid = comb_uuid();
    sqlx::query!(
        "UPDATE users SET uuid = $2 WHERE id = $1 AND uuid IS NULL",
        id,
        uuid
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, created) VALUES ($1, 'users', 'id', CURRENT_TIMESTAMP(0))",
        uuid
    )
    .execute(&mut *conn)
    .await?;
    Ok(uuid)
}

/// Whether to warn that the password has expired and is in its grace time
/// (`AC4.53`), as `main_screen.php` decides: expiry on, not LDAP, and
/// today on or after the change date plus `password_expiration_days`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn expiry_warning(
    conn: &mut PgConnection,
    username: &str,
    settings: &Settings,
) -> Result<bool, Error> {
    let ldap = settings.ldap_enabled && !settings.ldap_exclusions.iter().any(|ex| ex == username);
    if settings.expiration_days <= 0 || ldap {
        return Ok(false);
    }
    let days = sqlx::query_scalar!(
        "SELECT (CURRENT_DATE - last_update_password::date) FROM users_secure WHERE username = $1 ORDER BY id LIMIT 1",
        username
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten();
    // OpenEMR treats a missing change date as today.
    Ok(i64::from(days.unwrap_or(0)) >= settings.expiration_days)
}
