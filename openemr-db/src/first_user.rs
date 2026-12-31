//! Creating the first user as OpenEMR's installer does (AC4.12):
//! `Installer::add_initial_user`, then the user's ARO and its membership of
//! `admin` from `install_gacl`, skipped by the ACL migration (`AC4.10`).

use openemr_auth::{Algorithm, Policy, hash};
use sqlx::PgConnection;

/// Who the first user is: the installer's `iuser`, `iuserpass`,
/// `iufname`, `iuname`, and `igroup`.
#[derive(Clone, PartialEq, Eq)]
pub struct FirstUser<'a> {
    /// `iuser`.
    pub username: &'a str,
    /// `iuserpass`.
    pub password: &'a str,
    /// `iufname`.
    pub first_name: &'a str,
    /// `iuname`, also the ARO's name.
    pub last_name: &'a str,
    /// `igroup`, the user's `groups` row.
    pub group: &'a str,
    /// `i2fasecret` with `i2faenable` set: a base32 TOTP secret to
    /// register for the user (`AC4.70`), or `None`.
    pub totp_secret: Option<&'a str>,
}

impl std::fmt::Debug for FirstUser<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FirstUser")
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .field("first_name", &self.first_name)
            .field("last_name", &self.last_name)
            .field("group", &self.group)
            .field("totp_secret", &self.totp_secret.map(|_| "<redacted>"))
            .finish()
    }
}

/// Why the first user was not made.
#[derive(Debug, thiserror::Error)]
pub enum FirstUserError {
    /// An input the installer refuses, with its message.
    #[error("{0}")]
    Invalid(String),
    /// There is a user already: this is not a new installation.
    #[error("there is already a user; the first user is made only on a new installation")]
    AlreadyInstalled,
    /// The `admin` ACL group is missing: the ACL migration has not run.
    #[error("the admin ACL group is missing; run the migrations first")]
    NoAdminGroup,
    /// The password could not be hashed.
    #[error("OpenEMR Error : OpenEMR is not working because unable to create a hash.")]
    Hash,
    /// The TOTP secret could not be encrypted: no randomness.
    #[error("ERROR. Unable to add initial user's 2FA credentials")]
    Totp,
    /// The database failed.
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
}

/// The installer's checks (`iuser_is_valid` and the others), with its
/// messages. As there, only a space after the first character makes a
/// username invalid (`strpos` returning 0 reads as false).
///
/// # Errors
///
/// [`FirstUserError::Invalid`].
pub fn validate(user: &FirstUser<'_>) -> Result<(), FirstUserError> {
    let invalid = |message: String| Err(FirstUserError::Invalid(message));
    if user.username.find(' ').is_some_and(|at| at > 0) {
        return invalid(format!("Initial user is invalid: '{}'", user.username));
    }
    if user.last_name.is_empty() {
        return invalid(format!(
            "Initial user last name is invalid: '{}'",
            user.last_name
        ));
    }
    if user.group.is_empty() {
        return invalid(format!("Initial group is invalid: '{}'", user.group));
    }
    if user.password.is_empty() {
        return invalid("The password for the user is invalid: ''".to_owned());
    }
    Ok(())
}

/// Make the first user in `conn`, which should be a transaction: the
/// `groups` row (id 1), the `users` row (id 1, as the installer fills
/// it), `users_secure` (id 1) with the password hashed as
/// `password_hash(PASSWORD_DEFAULT)` (bcrypt, cost 12 on PHP 8.4 onward), the ARO from
/// `gacl_aro_seq` (phpGACL's `GenID`, starting at 10), and its membership
/// of `admin`; with a TOTP secret, its registration (`AC4.70`); then the
/// service users (`AC4.192`). Answers the first user's ARO id.
///
/// # Errors
///
/// [`FirstUserError`].
pub async fn create(conn: &mut PgConnection, user: &FirstUser<'_>) -> Result<i32, FirstUserError> {
    validate(user)?;
    let existing: i64 = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM users"#)
        .fetch_one(&mut *conn)
        .await?;
    if existing > 0 {
        return Err(FirstUserError::AlreadyInstalled);
    }
    let admin = sqlx::query_scalar!("SELECT id FROM gacl_aro_groups WHERE value = 'admin'")
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(FirstUserError::NoAdminGroup)?;
    let policy = Policy {
        algorithm: Algorithm::Bcrypt,
        // PHP 8.4 onward: PASSWORD_DEFAULT is bcrypt at cost 12, so the
        // installer's hash needs no rehash at the first sign-in (AC4.23).
        bcrypt_cost: None,
        argon2_memory: None,
        argon2_time: None,
        argon2_threads: None,
        sha512_rounds: 100_000,
    };
    let hashed = hash(&policy, user.password).map_err(|_| FirstUserError::Hash)?;
    sqlx::query!(
        r#"INSERT INTO groups (id, name, "user") VALUES (1, $1, $2)"#,
        user.group,
        user.username
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO users (id, username, password, authorized, lname, fname, facility_id, calendar, cal_ui)
         VALUES (1, $1, 'NoLongerUsed', 1, $2, $3, 3, 1, 3)",
        user.username,
        user.last_name,
        user.first_name
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO users_secure (id, username, password, last_update_password)
         VALUES (1, $1, $2, LOCALTIMESTAMP(0))",
        user.username,
        hashed
    )
    .execute(&mut *conn)
    .await?;
    // The ids are given, so the sequences do not know of them.
    sqlx::query(
        "SELECT setval(pg_get_serial_sequence('groups', 'id'), 1), \
                setval(pg_get_serial_sequence('users', 'id'), 1)",
    )
    .execute(&mut *conn)
    .await?;
    if let Some(secret) = user.totp_secret.filter(|s| !s.is_empty()) {
        // The installer encrypts it under the password hash, not the site's
        // keys; the first TOTP check moves it (AC4.69, AC4.70).
        let var1 = openemr_auth::password_crypto::encrypt(secret.as_bytes(), &hashed)
            .map_err(|_| FirstUserError::Totp)?;
        sqlx::query!(
            "INSERT INTO login_mfa_registrations (user_id, name, method, var1, var2)
             VALUES (1, 'App Based 2FA', 'TOTP', $1, '')",
            var1
        )
        .execute(&mut *conn)
        .await?;
    }
    let aro = next_aro_id(conn).await?;
    sqlx::query!(
        "INSERT INTO gacl_aro (id, section_value, value, order_value, name, hidden)
         VALUES ($1, 'users', $2, 10, $3, 0)",
        aro,
        user.username,
        user.last_name
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES ($1, $2)",
        admin,
        aro
    )
    .execute(&mut *conn)
    .await?;
    service_users(conn, admin).await?;
    Ok(aro)
}

/// The installer's service users (`sql/official_additional_users.sql`,
/// `AC4.192`): none can sign in, and `oe-system`, whom a backend service's
/// token acts as (`AC4.130`), is a member of `admin`.
async fn service_users(conn: &mut PgConnection, admin: i32) -> Result<(), FirstUserError> {
    sqlx::query!(
        "INSERT INTO users (username, password, lname, authorized, active) VALUES
           ('phimail-service', 'NoLogin', 'phiMail Gateway', 0, 0),
           ('portal-user', 'NoLogin', 'Patient Portal User', 0, 0),
           ('oe-system', 'NoLogin', 'System Operation User', 0, 0)"
    )
    .execute(&mut *conn)
    .await?;
    let aro = next_aro_id(conn).await?;
    sqlx::query!(
        "INSERT INTO gacl_aro (id, section_value, value, order_value, name, hidden)
         VALUES ($1, 'users', 'oe-system', 10, 'System Operation User', 0)",
        aro
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES ($1, $2)",
        admin,
        aro
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// `ADOdb`'s `GenID('gacl_aro_seq', 10)`: the stored id plus one, or 10 when
/// the table is empty.
async fn next_aro_id(conn: &mut PgConnection) -> Result<i32, FirstUserError> {
    let next = sqlx::query_scalar!("UPDATE gacl_aro_seq SET id = id + 1 RETURNING id")
        .fetch_optional(&mut *conn)
        .await?;
    if let Some(next) = next {
        return Ok(next);
    }
    sqlx::query!("INSERT INTO gacl_aro_seq (id) VALUES (10)")
        .execute(&mut *conn)
        .await?;
    Ok(10)
}
