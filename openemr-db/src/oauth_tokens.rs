//! The token endpoint's tables: codes redeemed
//! (`oauth_auth_code_revocations`), access tokens (`api_token`), refresh
//! tokens (`api_refresh_token`), and the user claims of an ID token.

use sqlx::types::Uuid;
use sqlx::{Connection as _, PgConnection};

use crate::Error;

/// What the trusted-user record of a code (its SHA-256, hex) holds
/// (`session_cache`), when there is one (`AC4.120`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn trusted_by_code(
    conn: &mut PgConnection,
    digest: &str,
) -> Result<Option<String>, Error> {
    let row: Option<Option<String>> = sqlx::query_scalar(
        "SELECT session_cache FROM oauth_trusted_user \
         WHERE code = $1 AND grant_type = 'authorization_code' ORDER BY id DESC LIMIT 1",
    )
    .bind(digest)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.flatten())
}

/// Record the code `digest` as redeemed; false when it already was
/// (`AuthCodeRepository::isAuthCodeRevoked`, `AC4.121`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn redeem_code(
    conn: &mut PgConnection,
    digest: &str,
    client_id: &str,
) -> Result<bool, Error> {
    let done = sqlx::query(
        "INSERT INTO oauth_auth_code_revocations (code_id, client_id) VALUES ($1, $2) ON CONFLICT (code_id) DO NOTHING",
    )
    .bind(digest)
    .bind(client_id)
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Forget redemptions older than an hour, long after their codes expired
/// (`AuthCodeRepository::revokeAuthCode`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn forget_old_redemptions(conn: &mut PgConnection) -> Result<(), Error> {
    sqlx::query("DELETE FROM oauth_auth_code_revocations WHERE revoked_at < LOCALTIMESTAMP(0) - INTERVAL '1 hour'")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// An access token's record (`AC4.131`).
#[derive(Debug, Clone)]
pub struct NewAccessToken<'a> {
    /// The user's UUID.
    pub user_id: &'a str,
    /// The token's id (`jti`).
    pub token_id: &'a str,
    /// Seconds from now until it expires.
    pub lifetime: i64,
    /// The client.
    pub client_id: &'a str,
    /// The granted scopes, a JSON array.
    pub scope: &'a str,
    /// The launch context, JSON.
    pub context: &'a str,
}

/// Store an access token; false when its id is taken.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn insert_access_token(
    conn: &mut PgConnection,
    token: &NewAccessToken<'_>,
) -> Result<bool, Error> {
    let done = sqlx::query(
        "INSERT INTO api_token (user_id, token, expiry, client_id, scope, context) \
         VALUES ($1, $2, LOCALTIMESTAMP(0) + make_interval(secs => $3::bigint), $4, $5, $6) ON CONFLICT (token) DO NOTHING",
    )
    .bind(token.user_id)
    .bind(token.token_id)
    .bind(token.lifetime)
    .bind(token.client_id)
    .bind(token.scope)
    .bind(token.context)
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Store a refresh token by its digest, valid three months (`AC4.77`,
/// `AC4.128`); false when the digest is taken.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn insert_refresh_token(
    conn: &mut PgConnection,
    user_id: &str,
    digest: &str,
    client_id: &str,
) -> Result<bool, Error> {
    let done = sqlx::query(
        "INSERT INTO api_refresh_token (user_id, token, expiry, client_id) \
         VALUES ($1, $2, LOCALTIMESTAMP(0) + INTERVAL '3 months', $3) ON CONFLICT (token) DO NOTHING",
    )
    .bind(user_id)
    .bind(digest)
    .bind(client_id)
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// A staff user's account as the ID token's claims read it
/// (`UuidUserAccount::getUserAccount`).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserAccount {
    /// `username`.
    pub username: Option<String>,
    /// `lname`.
    pub lastname: Option<String>,
    /// `fname`.
    pub firstname: Option<String>,
    /// `mname`.
    pub middlename: Option<String>,
    /// `phone`.
    pub phone: Option<String>,
    /// `email`.
    pub email: Option<String>,
    /// `street`.
    pub street: Option<String>,
    /// `city`.
    pub city: Option<String>,
    /// `state`.
    pub state: Option<String>,
    /// `zip`.
    pub zip: Option<String>,
    /// `fname` and `lname`, or none when either is missing (MySQL's
    /// `CONCAT`).
    pub fullname: Option<String>,
    /// Whether the user is a practitioner: has an NPI.
    pub practitioner: bool,
}

/// The staff account whose UUID is `uuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn user_account(
    conn: &mut PgConnection,
    uuid: Uuid,
) -> Result<Option<UserAccount>, Error> {
    Ok(sqlx::query_as::<_, UserAccount>(
        "SELECT username, lname AS lastname, fname AS firstname, mname AS middlename, phone, email, \
         street, city, state, zip, fname || ' ' || lname AS fullname, \
         COALESCE(npi, '') <> '' AS practitioner FROM users WHERE uuid = $1",
    )
    .bind(uuid)
    .fetch_optional(&mut *conn)
    .await?)
}

/// Record `jti` as used by `client_id` (`AC4.118`); false when it was
/// already. Two requests with the same one take turns, so only one is first.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn use_jti(
    conn: &mut PgConnection,
    jti: &str,
    client_id: &str,
    exp: i64,
) -> Result<bool, Error> {
    let mut tx = conn.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1 || chr(10) || $2, 0))")
        .bind(client_id)
        .bind(jti)
        .execute(&mut *tx)
        .await?;
    let used = jti_used(&mut tx, client_id, jti).await?;
    if !used {
        record_jti(&mut tx, jti, client_id, exp).await?;
    }
    tx.commit().await?;
    Ok(!used)
}

/// Whether `client_id` has used the assertion id `jti` before, in an
/// assertion that could still be accepted: one is for a minute past its
/// `exp` (`AC4.117`, `AC4.118`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn jti_used(conn: &mut PgConnection, client_id: &str, jti: &str) -> Result<bool, Error> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM jwt_grant_history WHERE client_id = $1 AND jti = $2 AND jti_exp > CURRENT_TIMESTAMP - interval '61 seconds')",
    )
    .bind(client_id)
    .bind(jti)
    .fetch_one(&mut *conn)
    .await?)
}

/// Record an accepted assertion's `jti` with its `exp` (seconds since the
/// epoch) (`AC4.118`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn record_jti(
    conn: &mut PgConnection,
    jti: &str,
    client_id: &str,
    exp: i64,
) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO jwt_grant_history (jti, client_id, jti_exp, creation_date) \
         VALUES ($1, $2, to_timestamp($3::bigint), LOCALTIMESTAMP(0))",
    )
    .bind(jti)
    .bind(client_id)
    .bind(exp)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A refresh token's record, found by its digest (`AC4.127`).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RefreshToken {
    /// The user's UUID.
    pub user_id: Option<String>,
    /// The client.
    pub client_id: Option<String>,
    /// Whether its expiry has passed.
    pub expired: bool,
    /// Whether it was revoked.
    pub revoked: bool,
    /// Its expiry, seconds since the epoch.
    pub exp: Option<i64>,
}

/// The refresh token stored as `digest`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn refresh_token(
    conn: &mut PgConnection,
    digest: &str,
) -> Result<Option<RefreshToken>, Error> {
    Ok(sqlx::query_as::<_, RefreshToken>(
        "SELECT user_id, client_id, COALESCE(expiry < LOCALTIMESTAMP(0), true) AS expired, revoked = 1 AS revoked, \
         extract(epoch FROM expiry)::int8 AS exp \
         FROM api_refresh_token WHERE token = $1",
    )
    .bind(digest)
    .fetch_optional(&mut *conn)
    .await?)
}

/// An access token's record, found by its id (`AccessTokenRepository::getTokenByToken`).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AccessToken {
    /// The user's UUID.
    pub user_id: Option<String>,
    /// The client.
    pub client_id: Option<String>,
    /// The granted scopes, a JSON array.
    pub scope: Option<String>,
    /// The launch context, JSON.
    pub context: Option<String>,
    /// Whether it was revoked.
    pub revoked: bool,
}

/// The access token whose id is `token_id`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn access_token(
    conn: &mut PgConnection,
    token_id: &str,
) -> Result<Option<AccessToken>, Error> {
    Ok(sqlx::query_as::<_, AccessToken>(
        "SELECT user_id, client_id, scope, context, COALESCE(revoked = 1, false) AS revoked FROM api_token WHERE token = $1",
    )
    .bind(token_id)
    .fetch_optional(&mut *conn)
    .await?)
}

/// Revoke the access token whose id is `token_id` (`AC4.128`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn revoke_access_token(conn: &mut PgConnection, token_id: &str) -> Result<(), Error> {
    sqlx::query("UPDATE api_token SET revoked = 1 WHERE token = $1")
        .bind(token_id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Revoke the refresh token stored as `digest`; false when it already was,
/// so that of two uses at once only one goes on (`AC4.128`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn revoke_refresh_token(conn: &mut PgConnection, digest: &str) -> Result<bool, Error> {
    let done =
        sqlx::query("UPDATE api_refresh_token SET revoked = 1 WHERE token = $1 AND revoked = 0")
            .bind(digest)
            .execute(&mut *conn)
            .await?;
    Ok(done.rows_affected() == 1)
}

/// The id of OpenEMR's system user (`oe-system`), the user of a client
/// credentials token (`AC4.130`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn system_user(conn: &mut PgConnection) -> Result<Option<i64>, Error> {
    Ok(
        sqlx::query_scalar("SELECT id FROM users WHERE username = 'oe-system' ORDER BY id LIMIT 1")
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// Whether a trusted-user record exists for `client_id` and the user
/// `user_id` (`TrustedUserService::getTrustedUser`, `AC4.139`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn trusted(
    conn: &mut PgConnection,
    client_id: &str,
    user_id: &str,
) -> Result<bool, Error> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM oauth_trusted_user WHERE client_id = $1 AND user_id = $2)",
    )
    .bind(client_id)
    .bind(user_id)
    .fetch_one(&mut *conn)
    .await?)
}

/// The trusted-user record of `client_id` and `user_id`: its id and
/// `session_cache` (`AC4.144`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn trusted_record(
    conn: &mut PgConnection,
    client_id: &str,
    user_id: &str,
) -> Result<Option<(i64, Option<String>)>, Error> {
    Ok(sqlx::query_as(
        "SELECT id::int8, session_cache FROM oauth_trusted_user WHERE client_id = $1 AND user_id = $2 ORDER BY id LIMIT 1",
    )
    .bind(client_id)
    .bind(user_id)
    .fetch_optional(&mut *conn)
    .await?)
}

/// Delete a trusted-user record, which makes the client's tokens for that
/// user inactive (`AC4.144`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn forget_trusted(conn: &mut PgConnection, id: i64) -> Result<(), Error> {
    sqlx::query("DELETE FROM oauth_trusted_user WHERE id = $1")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// A client's registered logout URIs, `|`-joined (`AC4.145`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn logout_uris(
    conn: &mut PgConnection,
    client_id: &str,
) -> Result<Option<String>, Error> {
    let found: Option<Option<String>> =
        sqlx::query_scalar("SELECT logout_redirect_uris FROM oauth_clients WHERE client_id = $1")
            .bind(client_id)
            .fetch_optional(&mut *conn)
            .await?;
    Ok(found.flatten())
}
