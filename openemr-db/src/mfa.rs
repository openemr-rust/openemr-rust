//! The TOTP second factor as `MfaUtils::checkTOTP` checks it (AC4.58,
//! AC4.59): each of the user's TOTP registrations in name order, the secret
//! decrypted with the site's keys, a code used at most once, and failure
//! counters of their own for the user and the address.

use openemr_auth::login::Limits;
use openemr_auth::totp::matched_step;
use openemr_auth::u2f::{self, Assertion};
use sqlx::PgConnection;

use crate::Error;
use crate::audit::new_event;
use crate::login::Client;
use crate::site_keys::{KeyError, SiteKeys};

/// OpenEMR's message for every refused code.
pub const INVALID_CODE: &str = "The MFA code you entered was not valid.";

/// Whether the user has a TOTP or U2F registration, so sign-in needs a
/// second factor (`MfaUtils::isMfaRequired`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn required(conn: &mut PgConnection, user_id: i64) -> Result<bool, Error> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM login_mfa_registrations WHERE user_id = $1 AND method IN ('TOTP', 'U2F')) AS "found!""#,
        user_id
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Check a TOTP code for user `user_id` at `unix_seconds`. `true` signs
/// the user in; on `false`, show [`INVALID_CODE`].
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails. A secret that cannot be
/// decrypted is not an error: that registration matches nothing, as in
/// OpenEMR.
pub async fn check_totp(
    conn: &mut PgConnection,
    keys: &SiteKeys,
    user_id: i64,
    given: &str,
    client: &Client,
    limits: &Limits,
    unix_seconds: u64,
) -> Result<bool, Error> {
    let username = sqlx::query_scalar!("SELECT username FROM users_secure WHERE id = $1", user_id)
        .fetch_optional(&mut *conn)
        .await?
        .flatten()
        .filter(|u| !u.is_empty());
    if blocked(conn, username.as_deref(), &client.remote_addr, limits).await? {
        return Ok(false);
    }
    let registrations = sqlx::query!(
        "SELECT name, var1 FROM login_mfa_registrations WHERE user_id = $1 AND method = 'TOTP' ORDER BY name",
        user_id
    )
    .fetch_all(&mut *conn)
    .await?;
    for registration in registrations
        .iter()
        .filter(|r| !r.name.is_empty() && !r.var1.is_empty())
    {
        let mut secret = match keys.decrypt_from_database(conn, &registration.var1).await {
            Ok(bytes) => String::from_utf8(bytes).unwrap_or_default(),
            Err(KeyError::Sqlx(error)) => return Err(error.into()),
            Err(_) => String::new(),
        };
        if secret.is_empty() || secret == "0" {
            secret =
                from_password(conn, keys, user_id, &registration.name, &registration.var1).await?;
        }
        if secret.is_empty() || secret == "0" {
            continue;
        }
        let step = matched_step(&secret, given, unix_seconds);
        if step == 0 {
            continue;
        }
        let step = i64::try_from(step).unwrap_or(i64::MAX);
        let used = sqlx::query!(
            "UPDATE login_mfa_registrations SET last_used_step = $1, last_challenge = LOCALTIMESTAMP(0)
             WHERE user_id = $2 AND method = 'TOTP' AND name = $3 AND (last_used_step IS NULL OR last_used_step < $1)",
            step,
            user_id,
            registration.name
        )
        .execute(&mut *conn)
        .await?;
        if used.rows_affected() != 1 {
            record_failure(conn, username.as_deref(), &client.remote_addr, limits).await?;
            return Ok(false);
        }
        return Ok(true);
    }
    record_failure(conn, username.as_deref(), &client.remote_addr, limits).await?;
    Ok(false)
}

/// The fallback of `checkTOTP` (`AC4.69`): a secret the site's keys cannot
/// read may be one OpenEMR's installer wrote under the user's password hash
/// (`PasswordBasedCrypto`, `AC4.68`). If the hash reads it, it is written
/// back as `encryptForDatabase` writes it, before the code is checked, and
/// returned; otherwise the secret is empty.
async fn from_password(
    conn: &mut PgConnection,
    keys: &SiteKeys,
    user_id: i64,
    name: &str,
    var1: &str,
) -> Result<String, Error> {
    let hash = sqlx::query_scalar!("SELECT password FROM users_secure WHERE id = $1", user_id)
        .fetch_optional(&mut *conn)
        .await?
        .flatten()
        .unwrap_or_default();
    if hash.is_empty() || hash == "0" {
        return Ok(String::new());
    }
    let secret = openemr_auth::password_crypto::decrypt(var1, &hash)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default();
    if secret.is_empty() || secret == "0" {
        return Ok(String::new());
    }
    let setting = crate::login::global(conn, "database_encryption", "1").await?;
    let encrypt = !(setting.is_empty() || setting == "0");
    let rewritten = match keys.encrypt_for_database(conn, &secret, encrypt).await {
        Ok(value) => value,
        Err(KeyError::Sqlx(error)) => return Err(error.into()),
        Err(_) => return Err(Error::Transport("the site keys cannot be read or made")),
    };
    sqlx::query!(
        "UPDATE login_mfa_registrations SET var1 = $1 WHERE user_id = $2 AND method = 'TOTP' AND name = $3",
        rewritten,
        user_id,
        name
    )
    .execute(&mut *conn)
    .await?;
    Ok(secret)
}

/// `AuthUtils::isMfaChallengeBlocked`: a counter at its limit blocks until
/// its window has passed since the last failure, when it is reset, but only
/// if no failure raced in meanwhile.
async fn blocked(
    conn: &mut PgConnection,
    username: Option<&str>,
    ip: &str,
    limits: &Limits,
) -> Result<bool, Error> {
    if let Some(username) = username.filter(|_| limits.user_max_failed > 0) {
        let row = sqlx::query!(
            r#"SELECT mfa_fail_counter, mfa_last_fail,
                      EXTRACT(EPOCH FROM LOCALTIMESTAMP(0) - mfa_last_fail)::int8 AS seconds
               FROM users_secure WHERE username = $1"#,
            username
        )
        .fetch_optional(&mut *conn)
        .await?;
        if let Some(row) = row {
            let counter = row.mfa_fail_counter.unwrap_or(0);
            if counter >= limits.user_max_failed {
                let window = limits.user_reset_seconds;
                if window <= 0 || row.seconds.unwrap_or(0) <= window {
                    return Ok(true);
                }
                let reset = sqlx::query!(
                    "UPDATE users_secure SET mfa_fail_counter = 0, mfa_last_fail = NULL
                     WHERE username = $1 AND mfa_fail_counter = $2 AND mfa_last_fail IS NOT DISTINCT FROM $3",
                    username,
                    counter,
                    row.mfa_last_fail
                )
                .execute(&mut *conn)
                .await?;
                if reset.rows_affected() != 1 {
                    return Ok(true);
                }
            }
        }
    }
    if limits.ip_max_failed > 0 && !ip.is_empty() {
        let row = sqlx::query!(
            r#"SELECT mfa_login_fail_counter, mfa_last_login_fail,
                      EXTRACT(EPOCH FROM LOCALTIMESTAMP(0) - mfa_last_login_fail)::int8 AS seconds
               FROM ip_tracking WHERE ip_string = $1"#,
            ip
        )
        .fetch_optional(&mut *conn)
        .await?;
        if let Some(row) = row {
            let counter = row.mfa_login_fail_counter.unwrap_or(0);
            if counter >= limits.ip_max_failed {
                let window = limits.ip_reset_seconds;
                if window <= 0 || row.seconds.unwrap_or(0) <= window {
                    return Ok(true);
                }
                let reset = sqlx::query!(
                    "UPDATE ip_tracking SET mfa_login_fail_counter = 0, mfa_last_login_fail = NULL
                     WHERE ip_string = $1 AND mfa_login_fail_counter = $2 AND mfa_last_login_fail IS NOT DISTINCT FROM $3",
                    ip,
                    counter,
                    row.mfa_last_login_fail
                )
                .execute(&mut *conn)
                .await?;
                if reset.rows_affected() != 1 {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// `AuthUtils::recordFailedMfaChallenge`: count the failure for the user
/// and the address, starting again at 1 when the window has passed.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn record_failure(
    conn: &mut PgConnection,
    username: Option<&str>,
    ip: &str,
    limits: &Limits,
) -> Result<(), Error> {
    if let Some(username) = username {
        sqlx::query!(
            "UPDATE users_secure SET
                 mfa_fail_counter = CASE WHEN $1::int8 > 0 AND EXTRACT(EPOCH FROM LOCALTIMESTAMP(0) - mfa_last_fail) > $1::int8
                                         THEN 1 ELSE mfa_fail_counter + 1 END,
                 mfa_last_fail = LOCALTIMESTAMP(0)
             WHERE username = $2",
            limits.user_reset_seconds,
            username
        )
        .execute(&mut *conn)
        .await?;
    }
    if !ip.is_empty() {
        sqlx::query!(
            "INSERT INTO ip_tracking (ip_string) VALUES ($1) ON CONFLICT (ip_string) DO NOTHING",
            ip
        )
        .execute(&mut *conn)
        .await?;
        sqlx::query!(
            "UPDATE ip_tracking SET
                 mfa_login_fail_counter = CASE WHEN $1::int8 > 0 AND EXTRACT(EPOCH FROM LOCALTIMESTAMP(0) - mfa_last_login_fail) > $1::int8
                                               THEN 1 ELSE mfa_login_fail_counter + 1 END,
                 mfa_last_login_fail = LOCALTIMESTAMP(0)
             WHERE ip_string = $2",
            limits.ip_reset_seconds,
            ip
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// The user's second-factor methods, `TOTP` and `U2F`, each once, in
/// that order.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn methods(conn: &mut PgConnection, user_id: i64) -> Result<Vec<String>, Error> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT method AS "method!" FROM login_mfa_registrations
           WHERE user_id = $1 AND method IN ('TOTP', 'U2F') ORDER BY 1"#,
        user_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A user's id and password hash, held while their second factor is asked
/// for (`PendingMfaLogin`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// `users_secure.id`.
    pub id: i64,
    /// `users_secure.password`.
    pub password: String,
}

/// The account of `username`, matched exactly.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn account(conn: &mut PgConnection, username: &str) -> Result<Option<Account>, Error> {
    let row = sqlx::query!(
        "SELECT id, password FROM users_secure WHERE username = $1",
        username
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.map(|r| Account {
        id: r.id,
        password: r.password.unwrap_or_default(),
    }))
}

/// `AuthUtils::authCheckSession` when a held sign-in completes: the user
/// is still active, under the same name in `users` and `users_secure`,
/// and the password hash has not changed meanwhile.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn still_valid(
    conn: &mut PgConnection,
    username: &str,
    held: &Account,
) -> Result<bool, Error> {
    let row = sqlx::query!(
        r#"SELECT u.username, s.password FROM users u JOIN users_secure s ON s.id = u.id
           WHERE u.id = $1 AND u.username = s.username AND u.active = 1"#,
        held.id
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.is_some_and(|r| {
        let stored = r.password.unwrap_or_default();
        !held.password.is_empty()
            && !stored.is_empty()
            && r.username.as_deref() == Some(username)
            && equal(held.password.as_bytes(), stored.as_bytes())
    }))
}

/// After an accepted code: `last_challenge_response` now, the user's MFA
/// counter cleared, and the address's too when
/// `clear_ip_counter_on_auth_success` is on (`resetMfaChallengeCounters`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn accepted(
    conn: &mut PgConnection,
    held: &Account,
    username: &str,
    client: &Client,
    limits: &Limits,
) -> Result<(), Error> {
    sqlx::query!(
        "UPDATE users_secure SET last_challenge_response = LOCALTIMESTAMP(0) WHERE id = $1",
        held.id
    )
    .execute(&mut *conn)
    .await?;
    reset_counters(conn, username, client, limits).await
}

/// `AuthUtils::resetMfaChallengeCounters`: the user's MFA failure counter
/// cleared, and the address's too when `clear_ip_counter_on_auth_success`
/// is on.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn reset_counters(
    conn: &mut PgConnection,
    username: &str,
    client: &Client,
    limits: &Limits,
) -> Result<(), Error> {
    if !username.is_empty() {
        sqlx::query!("UPDATE users_secure SET mfa_fail_counter = 0, mfa_last_fail = NULL WHERE username = $1", username)
            .execute(&mut *conn)
            .await?;
    }
    if !client.remote_addr.is_empty() && limits.clear_ip_on_success {
        sqlx::query!(
            "UPDATE ip_tracking SET mfa_login_fail_counter = 0, mfa_last_login_fail = NULL WHERE ip_string = $1",
            client.remote_addr
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// `EventAuditLogger::logAuthFailure(AuthEvent::mfa(), ...)`: event `mfa`,
/// `"failure: <ip_string>. <reason>"`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn log_failure(
    conn: &mut PgConnection,
    username: &str,
    group: &str,
    client: &Client,
    reason: &str,
) -> Result<(), Error> {
    let comments = format!("failure: {}. {reason}", client.display());
    new_event(conn, "mfa", username, group, false, &comments).await?;
    Ok(())
}

fn equal(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A registered second factor, as `mfa_registrations.php` lists it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Registration {
    /// `TOTP`, `U2F`, …
    pub method: String,
    /// The name the user knows it by.
    pub name: String,
}

/// The user's registrations, by method and name.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn registrations(
    conn: &mut PgConnection,
    user_id: i64,
) -> Result<Vec<Registration>, Error> {
    Ok(sqlx::query_as!(
        Registration,
        "SELECT method, name FROM login_mfa_registrations WHERE user_id = $1 ORDER BY method, name",
        user_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// OpenEMR's name for the one TOTP registration a user may have.
pub const TOTP_NAME: &str = "App Based 2FA";

/// Register `secret` as the user's TOTP (`mfa_totp.php` `reg3`), written
/// as `encryptForDatabase` writes it, with `step` already used, so the
/// code that confirmed it cannot sign in. `false` when the user already
/// has a TOTP registration.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails, [`Error::Transport`] when the
/// site keys cannot be had.
pub async fn register_totp(
    conn: &mut PgConnection,
    keys: &SiteKeys,
    user_id: i64,
    secret: &str,
    database_encryption: bool,
    step: i64,
) -> Result<bool, Error> {
    let existing = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM login_mfa_registrations WHERE user_id = $1 AND method = 'TOTP'"#,
        user_id
    )
    .fetch_one(&mut *conn)
    .await?;
    if existing > 0 {
        return Ok(false);
    }
    let var1 = match keys
        .encrypt_for_database(conn, secret, database_encryption)
        .await
    {
        Ok(value) => value,
        Err(KeyError::Sqlx(error)) => return Err(error.into()),
        Err(_) => return Err(Error::Transport("the site keys cannot be read or made")),
    };
    let added = sqlx::query!(
        "INSERT INTO login_mfa_registrations (user_id, method, name, var1, var2, last_used_step)
         VALUES ($1, 'TOTP', $2, $3, '', $4) ON CONFLICT (user_id, name) DO NOTHING",
        user_id,
        TOTP_NAME,
        var1,
        step
    )
    .execute(&mut *conn)
    .await?;
    Ok(added.rows_affected() == 1)
}

/// Delete one registration; `false` when there was none.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn delete(
    conn: &mut PgConnection,
    user_id: i64,
    method: &str,
    name: &str,
) -> Result<bool, Error> {
    let done = sqlx::query!(
        "DELETE FROM login_mfa_registrations WHERE user_id = $1 AND method = $2 AND name = $3",
        user_id,
        method,
        name
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// OpenEMR's message for a refused security key.
pub const U2F_ERROR: &str = "U2F Key Authentication error";

/// The key handles of the user's U2F registrations, in name order, for the
/// browser to ask for (`getU2fRequests`). Rows that do not parse are
/// left out.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn u2f_key_handles(conn: &mut PgConnection, user_id: i64) -> Result<Vec<String>, Error> {
    Ok(u2f_registrations(conn, user_id)
        .await?
        .into_iter()
        .map(|(_, registration)| registration.key_handle)
        .collect())
}

async fn u2f_registrations(
    conn: &mut PgConnection,
    user_id: i64,
) -> Result<Vec<(String, u2f::Registration)>, Error> {
    let rows = sqlx::query!(
        "SELECT name, var1 FROM login_mfa_registrations WHERE user_id = $1 AND method = 'U2F' ORDER BY name",
        user_id
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| Some((row.name, serde_json::from_str(&row.var1).ok()?)))
        .collect())
}

/// Check a security key's answer as `MfaUtils::checkU2F` does (AC4.67):
/// refused while the MFA counters block; the key handle must be one of the
/// user's; the signature, app id, challenge, user presence and counter
/// must hold. On success the registration's counter is stored, written as
/// PHP writes it. A refusal counts as a failed challenge. `Err` carries
/// the message to show.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
#[allow(
    clippy::too_many_arguments,
    reason = "each is one of the check's separate inputs, as OpenEMR's"
)]
pub async fn check_u2f(
    conn: &mut PgConnection,
    user_id: i64,
    app_id: &str,
    challenge: &[u8],
    assertion: &Assertion,
    client: &Client,
    limits: &Limits,
) -> Result<Result<(), String>, Error> {
    let username = sqlx::query_scalar!("SELECT username FROM users_secure WHERE id = $1", user_id)
        .fetch_optional(&mut *conn)
        .await?
        .flatten()
        .filter(|u| !u.is_empty());
    if blocked(conn, username.as_deref(), &client.remote_addr, limits).await? {
        return Ok(Err(U2F_ERROR.to_owned()));
    }
    let registrations = u2f_registrations(conn, user_id).await?;
    let found = registrations
        .iter()
        .find(|(_, r)| r.key_handle == assertion.key_handle);
    let outcome = match found {
        None => Err(format!("{U2F_ERROR}: No matching registration found")),
        Some((name, registration)) => match u2f::verify(registration, app_id, challenge, assertion)
        {
            Ok(updated) => {
                sqlx::query!(
                    "UPDATE login_mfa_registrations SET var1 = $1 WHERE user_id = $2 AND method = 'U2F' AND name = $3",
                    updated.to_php_json(),
                    user_id,
                    name
                )
                .execute(&mut *conn)
                .await?;
                Ok(())
            }
            Err(why) => Err(format!("{U2F_ERROR}: {why}")),
        },
    };
    if outcome.is_err() {
        record_failure(conn, username.as_deref(), &client.remote_addr, limits).await?;
    }
    Ok(outcome)
}
