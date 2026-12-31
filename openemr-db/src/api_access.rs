//! What the standard API's bearer check reads (`spec/api`, `AP6.14`–`AP6.23`).

use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;

/// A registered client as the bearer check needs it (`AP6.14`, `AP6.15`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BearerClient {
    /// `is_enabled` is `1`.
    pub enabled: bool,
    /// `address_book_uuid`: the address book entry it acts for, whose Tasks
    /// and referrals are all it may have.
    pub address_book: Option<Uuid>,
}

/// The client `client_id`, if registered.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn client(
    conn: &mut PgConnection,
    client_id: &str,
) -> Result<Option<BearerClient>, Error> {
    let row: Option<(i16, Option<Uuid>)> = sqlx::query_as(
        "SELECT is_enabled, address_book_uuid FROM oauth_clients WHERE client_id = $1",
    )
    .bind(client_id)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.map(|(enabled, address_book)| BearerClient {
        enabled: enabled == 1,
        address_book,
    }))
}

/// Whether the access token `token_id` was revoked
/// (`AccessTokenRepository::isAccessTokenRevokedInDatabase`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn revoked(conn: &mut PgConnection, token_id: &str) -> Result<bool, Error> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM api_token WHERE token = $1 AND revoked = 1)",
    )
    .bind(token_id)
    .fetch_one(&mut *conn)
    .await?)
}

/// Whether the token row for `token_id`, `client_id` and `user_id` has
/// expired: `None` when there is no row, or its expiry is null (`AP6.17`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn expired(
    conn: &mut PgConnection,
    token_id: &str,
    client_id: &str,
    user_id: &str,
) -> Result<Option<bool>, Error> {
    let row: Option<(Option<bool>,)> = sqlx::query_as(
        "SELECT expiry <= LOCALTIMESTAMP(0) FROM api_token WHERE token = $1 AND client_id = $2 AND user_id = $3 LIMIT 1",
    )
    .bind(token_id)
    .bind(client_id)
    .bind(user_id)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.and_then(|(expired,)| expired))
}

/// The launch context stored with the token `token_id`, JSON.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn token_context(
    conn: &mut PgConnection,
    token_id: &str,
) -> Result<Option<String>, Error> {
    let context: Option<Option<String>> =
        sqlx::query_scalar("SELECT context FROM api_token WHERE token = $1 LIMIT 1")
            .bind(token_id)
            .fetch_optional(conn)
            .await?;
    Ok(context.flatten())
}

/// Whether `uuid` is a patient with a `pid` above 0.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn is_patient(conn: &mut PgConnection, uuid: Uuid) -> Result<bool, Error> {
    let found: Option<i32> =
        sqlx::query_scalar("SELECT 1 FROM patient_data WHERE uuid = $1 AND pid > 0 LIMIT 1")
            .bind(uuid)
            .fetch_optional(conn)
            .await?;
    Ok(found.is_some())
}

/// The account a token's user names (`UuidUserAccount`, `AP6.18`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Account {
    /// A staff user: role `users`, or `system` for `oe-system`.
    Staff {
        /// `users.id`.
        id: i64,
        /// `users.username`.
        username: String,
        /// `active` is `1`.
        active: bool,
    },
    /// A patient: role `patient`.
    Patient {
        /// `patient_data.pid`.
        pid: i64,
    },
}

impl Account {
    /// The role: `users`, `system`, or `patient`.
    #[must_use]
    pub fn role(&self) -> &'static str {
        match self {
            Self::Staff { username, .. } if username == "oe-system" => "system",
            Self::Staff { .. } => "users",
            Self::Patient { .. } => "patient",
        }
    }
}

/// The staff user, else the patient, whose UUID is `uuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn account(conn: &mut PgConnection, uuid: Uuid) -> Result<Option<Account>, Error> {
    let staff: Option<(i64, Option<String>, Option<i16>)> = sqlx::query_as(
        "SELECT id::int8, username, active FROM users WHERE uuid = $1 ORDER BY id LIMIT 1",
    )
    .bind(uuid)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some((id, username, active)) = staff.filter(|(id, ..)| *id != 0) {
        return Ok(Some(Account::Staff {
            id,
            username: username.unwrap_or_default(),
            active: active == Some(1),
        }));
    }
    let patient: Option<(Option<i64>,)> =
        sqlx::query_as("SELECT pid FROM patient_data WHERE uuid = $1 ORDER BY id LIMIT 1")
            .bind(uuid)
            .fetch_optional(&mut *conn)
            .await?;
    Ok(patient
        .and_then(|(pid,)| pid)
        .filter(|pid| *pid != 0)
        .map(|pid| Account::Patient { pid }))
}

/// A staff user by username, for a signed-in session (`AP6.124`): `users.id`,
/// `users.uuid`, and whether `active` is `1`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn staff_by_name(
    conn: &mut PgConnection,
    username: &str,
) -> Result<Option<(i64, Option<Uuid>, bool)>, Error> {
    let row: Option<(i64, Option<Uuid>, Option<i16>)> = sqlx::query_as(
        "SELECT id::int8, uuid, active FROM users WHERE username = $1 ORDER BY id LIMIT 1",
    )
    .bind(username)
    .fetch_optional(conn)
    .await?;
    Ok(row
        .filter(|(id, ..)| *id != 0)
        .map(|(id, uuid, active)| (id, uuid, active == Some(1))))
}

/// The name of `username`'s group: a `groups` row whose `user` is exactly
/// it, with a name (`UserService::getAuthGroupForUser`, `AP6.20`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn group(conn: &mut PgConnection, username: &str) -> Result<Option<String>, Error> {
    let name: Option<Option<String>> =
        sqlx::query_scalar("SELECT name FROM groups WHERE \"user\" = $1 ORDER BY id LIMIT 1")
            .bind(username)
            .fetch_optional(&mut *conn)
            .await?;
    Ok(name
        .flatten()
        .filter(|name| !name.is_empty() && name != "0"))
}

/// The `version` row (`AP6.22`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
pub struct Version {
    /// `v_major`.
    pub v_major: i32,
    /// `v_minor`.
    pub v_minor: i32,
    /// `v_patch`.
    pub v_patch: i32,
    /// `v_realpatch`.
    pub v_realpatch: i32,
    /// `v_tag`.
    pub v_tag: String,
    /// `v_database`.
    pub v_database: i32,
    /// `v_acl`.
    pub v_acl: i32,
}

/// The `version` row, if there is one.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn version(conn: &mut PgConnection) -> Result<Option<Version>, Error> {
    Ok(sqlx::query_as::<_, Version>(
        "SELECT v_major, v_minor, v_patch, v_realpatch, v_tag, v_database, v_acl FROM version LIMIT 1",
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// The product registration status (`AP6.23`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn registration_status(conn: &mut PgConnection) -> Result<&'static str, Error> {
    let row: Option<(Option<String>, Option<i16>)> =
        sqlx::query_as("SELECT email, opt_out FROM product_registration ORDER BY id LIMIT 1")
            .fetch_optional(&mut *conn)
            .await?;
    Ok(match row {
        None | Some((_, None)) => "UNREGISTERED",
        Some((Some(email), _)) if !email.is_empty() && email != "0" => "REGISTERED",
        Some((_, Some(1))) => "OPT_OUT",
        Some(_) => "UNKNOWN",
    })
}
