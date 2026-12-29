//! Registered OAuth 2 clients in `oauth_clients` (`AC4.89`, `AC4.90`),
//! as OpenEMR's `ClientRepository::insertNewClient` writes them, with their
//! decision support source attributes (`AC4.179`).

use sqlx::{Connection as _, PgConnection};

use crate::Error;

/// A client to store; every value as OpenEMR stores it.
#[derive(Debug, Clone, Default)]
pub struct NewClient {
    /// `client_id`.
    pub client_id: String,
    /// `client_role`: `user` or `patient`.
    pub client_role: String,
    /// `client_name` (`NOT NULL`: a registration without one fails).
    pub client_name: Option<String>,
    /// `client_secret`, already encrypted for the database; `None` for a
    /// public client.
    pub client_secret: Option<String>,
    /// `registration_token`.
    pub registration_token: String,
    /// `registration_uri_path`.
    pub registration_uri_path: String,
    /// `contacts`, `|`-joined.
    pub contacts: Option<String>,
    /// `redirect_uri`, `|`-joined.
    pub redirect_uri: Option<String>,
    /// `grant_types`, `|`-joined.
    pub grant_types: String,
    /// `scope`.
    pub scope: String,
    /// `site_id`.
    pub site_id: String,
    /// `logout_redirect_uris`, `|`-joined.
    pub logout_redirect_uris: Option<String>,
    /// `jwks_uri`.
    pub jwks_uri: Option<String>,
    /// `jwks`, JSON text.
    pub jwks: Option<String>,
    /// `initiate_login_uri`.
    pub initiate_login_uri: Option<String>,
    /// `policy_uri`.
    pub policy_uri: Option<String>,
    /// `tos_uri`.
    pub tos_uri: Option<String>,
    /// `is_enabled` (`AC4.89`).
    pub enabled: bool,
    /// `dsi_type`: 0 none, 1 evidence, 2 predictive.
    pub dsi_type: i16,
}

/// Whether a new client waits for an administrator (`AC4.89`,
/// `ScopeRepository::hasScopesThatRequireManualApproval`).
#[must_use]
pub fn needs_approval(confidential: bool, scopes: &[&str], manual_approval: &str) -> bool {
    if !confidential && scopes.contains(&"launch") {
        return true;
    }
    if manual_approval == "1" {
        return true;
    }
    confidential
        && scopes.iter().any(|s| {
            openemr_core::scope::Scope::parse(s)
                .is_ok_and(|p| p.context() == "user" || p.context() == "system")
        })
}

/// Store `client` (`insertNewClient`), dated now.
///
/// # Errors
///
/// [`Error::Sqlx`] when the insert fails, for example without a name.
pub async fn insert(conn: &mut PgConnection, client: &NewClient) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO oauth_clients (client_id, client_role, client_name, client_secret, \
         registration_token, registration_uri_path, register_date, revoke_date, contacts, \
         redirect_uri, grant_types, scope, user_id, site_id, is_confidential, \
         logout_redirect_uris, jwks_uri, jwks, initiate_login_uri, endorsements, policy_uri, \
         tos_uri, is_enabled, skip_ehr_launch_authorization_flow, dsi_type) \
         VALUES ($1, $2, $3, $4, $5, $6, LOCALTIMESTAMP(0), NULL, $7, $8, $9, $10, NULL, $11, \
         $12, $13, $14, $15, $16, NULL, $17, $18, $19, 0, $20)",
    )
    .bind(&client.client_id)
    .bind(&client.client_role)
    .bind(&client.client_name)
    .bind(&client.client_secret)
    .bind(&client.registration_token)
    .bind(&client.registration_uri_path)
    .bind(&client.contacts)
    .bind(&client.redirect_uri)
    .bind(&client.grant_types)
    .bind(&client.scope)
    .bind(&client.site_id)
    .bind(i16::from(client.client_secret.is_some()))
    .bind(&client.logout_redirect_uris)
    .bind(&client.jwks_uri)
    .bind(&client.jwks)
    .bind(&client.initiate_login_uri)
    .bind(&client.policy_uri)
    .bind(&client.tos_uri)
    .bind(i16::from(client.enabled))
    .bind(client.dsi_type)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The `list_options` list of a decision support type's attributes.
#[must_use]
pub fn dsi_list(dsi_type: i16) -> Option<&'static str> {
    match dsi_type {
        1 => Some("dsi_evidence_source_attributes"),
        2 => Some("dsi_predictive_source_attributes"),
        _ => None,
    }
}

/// A new client's decision support source attributes
/// (`createDecisionSupportInterventionServiceForType`): a row for every
/// option of its type's list, with the value sent for that option (by
/// `name`), or empty. Values for other names are ignored.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn insert_dsi_attributes(
    conn: &mut PgConnection,
    client_id: &str,
    dsi_type: i16,
    sent: &[(String, String)],
) -> Result<(), Error> {
    let Some(list) = dsi_list(dsi_type) else {
        return Ok(());
    };
    let options: Vec<String> = sqlx::query_scalar(
        "SELECT option_id FROM list_options WHERE list_id COLLATE openemr_ci = $1 ORDER BY seq",
    )
    .bind(list)
    .fetch_all(&mut *conn)
    .await?;
    for option in options {
        let value = sent
            .iter()
            .rev()
            .find(|(name, _)| *name == option)
            .map_or("", |(_, value)| value.as_str());
        sqlx::query(
            "INSERT INTO dsi_source_attributes (client_id, list_id, option_id, source_value, \
             created_by, last_updated_by) VALUES ($1, $2, $3, $4, NULL, NULL)",
        )
        .bind(client_id)
        .bind(list)
        .bind(&option)
        .bind(value)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// A client as reading its registration needs it (`AC4.175`–`AC4.179`).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Registered {
    /// `client_id`.
    pub client_id: String,
    /// `client_role`.
    pub client_role: Option<String>,
    /// `client_name`.
    pub client_name: String,
    /// `client_secret`, as stored.
    pub client_secret: Option<String>,
    /// `registration_token`.
    pub registration_token: Option<String>,
    /// `contacts`.
    pub contacts: Option<String>,
    /// `redirect_uri`.
    pub redirect_uri: Option<String>,
    /// `is_enabled`.
    pub is_enabled: i16,
    /// `dsi_type`.
    pub dsi_type: i16,
}

/// The client whose `registration_uri_path` is `path`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn by_registration_path(
    conn: &mut PgConnection,
    path: &str,
) -> Result<Option<Registered>, Error> {
    Ok(sqlx::query_as::<_, Registered>(
        "SELECT client_id, client_role, client_name, client_secret, registration_token, \
         contacts, redirect_uri, is_enabled, dsi_type FROM oauth_clients \
         WHERE registration_uri_path = $1 LIMIT 1",
    )
    .bind(path)
    .fetch_optional(&mut *conn)
    .await?)
}

/// Replace the registration token, only where it is still `old`; whether
/// it was (`AC4.178`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the update fails.
pub async fn rotate_registration_token(
    conn: &mut PgConnection,
    client_id: &str,
    old: &str,
    new: &str,
) -> Result<bool, Error> {
    let done = sqlx::query(
        "UPDATE oauth_clients SET registration_token = $1 \
         WHERE client_id = $2 AND registration_token = $3",
    )
    .bind(new)
    .bind(client_id)
    .bind(old)
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// A client's decision support source attributes, `(option_id, value)` in
/// the list's `seq` order, a missing value empty (`AC4.179`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn dsi_attributes(
    conn: &mut PgConnection,
    client_id: &str,
    dsi_type: i16,
) -> Result<Vec<(String, String)>, Error> {
    let Some(list) = dsi_list(dsi_type) else {
        return Ok(Vec::new());
    };
    Ok(sqlx::query_as::<_, (String, String)>(
        "SELECT lo.option_id, COALESCE(dsi.source_value, '') FROM list_options lo \
         LEFT JOIN dsi_source_attributes dsi ON lo.list_id COLLATE openemr_ci = dsi.list_id \
         AND dsi.option_id COLLATE openemr_ci = lo.option_id AND dsi.client_id = $1 \
         WHERE lo.list_id COLLATE openemr_ci = $2 ORDER BY lo.seq",
    )
    .bind(client_id)
    .bind(list)
    .fetch_all(&mut *conn)
    .await?)
}

/// A client as the authorization request needs it (`AC4.95`).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Authorizing {
    /// `client_id`.
    pub client_id: String,
    /// `client_role`.
    pub client_role: Option<String>,
    /// `client_name`.
    pub client_name: String,
    /// `redirect_uri`, `|`-joined.
    pub redirect_uri: Option<String>,
    /// `grant_types`, `|`-joined.
    pub grant_types: Option<String>,
    /// `is_confidential`.
    pub is_confidential: i16,
    /// `is_enabled`.
    pub is_enabled: i16,
    /// `client_secret`, encrypted (`AC4.56`).
    pub client_secret: Option<String>,
    /// `jwks_uri`.
    pub jwks_uri: Option<String>,
    /// `jwks`, JSON text.
    pub jwks: Option<String>,
}

/// The client `client_id`, if registered.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn authorizing(
    conn: &mut PgConnection,
    client_id: &str,
) -> Result<Option<Authorizing>, Error> {
    Ok(sqlx::query_as::<_, Authorizing>(
        "SELECT client_id, client_role, client_name, redirect_uri, grant_types, is_confidential, is_enabled, \
         client_secret, jwks_uri, jwks FROM oauth_clients WHERE client_id = $1",
    )
    .bind(client_id)
    .fetch_optional(&mut *conn)
    .await?)
}

/// A client's registered scopes and whether it is enabled.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn scope_and_enabled(
    conn: &mut PgConnection,
    client_id: &str,
) -> Result<Option<(String, bool)>, Error> {
    let row: Option<(Option<String>, i16)> =
        sqlx::query_as("SELECT scope, is_enabled FROM oauth_clients WHERE client_id = $1")
            .bind(client_id)
            .fetch_optional(&mut *conn)
            .await?;
    Ok(row.map(|(scope, enabled)| (scope.unwrap_or_default(), enabled == 1)))
}

/// A trusted user (`TrustedUserService::saveTrustedUser`): the row for the
/// client and user is replaced, else one is added; dated now.
#[derive(Debug, Clone)]
pub struct TrustedUser<'a> {
    /// `client_id`.
    pub client_id: &'a str,
    /// `user_id`: the user's UUID as text.
    pub user_id: &'a str,
    /// `scope`.
    pub scope: &'a str,
    /// `persist_login`.
    pub persist_login: bool,
    /// `code`: none for the client credentials grant.
    pub code: Option<&'a str>,
    /// `session_cache`.
    pub session_cache: &'a str,
    /// `grant_type`.
    pub grant_type: &'a str,
}

/// Save `trusted`; its row id. A user has one row for a client: two saved at
/// once take turns, and the second changes the first's row.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn save_trusted_user(
    conn: &mut PgConnection,
    trusted: &TrustedUser<'_>,
) -> Result<i64, Error> {
    let mut tx = conn.begin().await?;
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended('oauth_trusted_user' || chr(10) || $1 || chr(10) || $2, 0))",
    )
    .bind(trusted.client_id)
    .bind(trusted.user_id)
    .execute(&mut *tx)
    .await?;
    let existing: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM oauth_trusted_user WHERE client_id = $1 AND user_id = $2 ORDER BY id LIMIT 1",
    )
    .bind(trusted.client_id)
    .bind(trusted.user_id)
    .fetch_optional(&mut *tx)
    .await?;
    let query = match existing {
        Some(_) => sqlx::query_scalar(
            "UPDATE oauth_trusted_user SET user_id = $1, client_id = $2, scope = $3, persist_login = $4, \
             time = CURRENT_TIMESTAMP(0), code = $5, session_cache = $6, grant_type = $7 WHERE id = $8 RETURNING id",
        ),
        None => sqlx::query_scalar(
            "INSERT INTO oauth_trusted_user (user_id, client_id, scope, persist_login, time, code, session_cache, grant_type) \
             VALUES ($1, $2, $3, $4, CURRENT_TIMESTAMP(0), $5, $6, $7) RETURNING id",
        ),
    };
    let query = query
        .bind(trusted.user_id)
        .bind(trusted.client_id)
        .bind(trusted.scope)
        .bind(i16::from(trusted.persist_login))
        .bind(trusted.code)
        .bind(trusted.session_cache)
        .bind(trusted.grant_type);
    let query = match existing {
        Some(id) => query.bind(id),
        None => query,
    };
    let id = query.fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_follows_openemr() {
        assert!(needs_approval(false, &["openid", "launch"], "0"));
        assert!(!needs_approval(
            false,
            &["openid", "patient/Patient.rs"],
            "0"
        ));
        assert!(needs_approval(false, &["openid"], "1"));
        assert!(needs_approval(true, &["user/Patient.rs"], "0"));
        assert!(needs_approval(true, &["system/Patient.rs"], "0"));
        assert!(!needs_approval(
            true,
            &["launch", "patient/Patient.rs", "offline_access"],
            "0"
        ));
    }
}
