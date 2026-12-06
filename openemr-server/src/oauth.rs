//! The OAuth 2 and OpenID Connect server under `/oauth2/` (`AC4.74`
//! onward), as it is implemented: discovery so far.

use axa::AppContext;
use axa::error::{Error, Result};
use axa::routes::Routes;
use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::response::{IntoResponse as _, Response};
use axum::routing::get;
use openemr_core::oauth::server_scopes;
use openemr_db::login::{global, php_bool, php_int};
use openemr_db::oauth_keys::{OauthKeys, ensure};
use openemr_db::site_keys::SiteKeys;
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::sync::Arc;
use tokio::sync::OnceCell;

/// The only site served until multi-site is specified (`AC4.181`).
pub const SITE: &str = "default";

/// The claims OpenEMR's `ClaimRepository` supports (`AC4.79`).
pub const SUPPORTED_CLAIMS: [&str; 17] = [
    "profile",
    "email",
    "email_verified",
    "phone",
    "phone_verified",
    "family_name",
    "given_name",
    "fhirUser",
    "locale",
    "api:oemr",
    "api:fhir",
    "api:port",
    "aud",
    "iat",
    "iss",
    "exp",
    "sub",
];

/// The OAuth 2 routes.
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/oauth2")
        .add("/{site}/.well-known/openid-configuration", get(discovery))
        .add("/{site}/jwk", get(jwk))
}

/// The server's keys, made or loaded on first use, as OpenEMR's
/// `OAuth2KeyConfig` does on each request (`AC4.148`).
#[derive(Debug, Clone)]
pub struct Keys {
    site: SiteKeys,
    loaded: Arc<OnceCell<Arc<OauthKeys>>>,
}

impl Keys {
    /// The keys of `site`, not yet loaded.
    #[must_use]
    pub fn new(site: SiteKeys) -> Self {
        Self {
            site,
            loaded: Arc::new(OnceCell::new()),
        }
    }

    /// The keys, made when missing. A failure is audited and tried again on
    /// the next request.
    ///
    /// # Errors
    ///
    /// When a key cannot be made or read, or the database fails.
    pub async fn get(&self, ctx: &AppContext) -> Result<Arc<OauthKeys>> {
        self.loaded
            .get_or_try_init(|| async {
                let mut conn = ctx.db.acquire().await?;
                let keys = ensure(&mut conn, &self.site).await.map_err(Error::wrap)?;
                Ok::<_, Error>(Arc::new(keys))
            })
            .await
            .cloned()
    }
}

/// The globals the server reads, with OpenEMR's defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// `site_addr_oath`, the site address (`AC4.181`).
    pub site_address: String,
    /// Any of `rest_api`, `rest_fhir_api`, `rest_portal_api` on (`AC4.75`).
    pub apis_on: bool,
    /// `oauth_password_grant` above 0 (`AC4.76`).
    pub password_grant: bool,
    /// `rest_system_scopes_api` exactly `1` (`AC4.182`).
    pub system_scopes: bool,
}

impl Settings {
    /// Read from the `globals` table.
    ///
    /// # Errors
    ///
    /// When a query fails.
    pub async fn read(conn: &mut PgConnection) -> std::result::Result<Self, openemr_db::Error> {
        let mut apis_on = false;
        for name in ["rest_api", "rest_fhir_api", "rest_portal_api"] {
            apis_on |= php_bool(&global(conn, name, "0").await?);
        }
        Ok(Self {
            site_address: global(conn, "site_addr_oath", "").await?,
            apis_on,
            password_grant: php_int(&global(conn, "oauth_password_grant", "0").await?) > 0,
            system_scopes: global(conn, "rest_system_scopes_api", "0").await? == "1",
        })
    }

    /// The server's base URL, `<site address>/oauth2/<site>` (`AC4.181`).
    #[must_use]
    pub fn base(&self) -> String {
        format!("{}/oauth2/{SITE}", self.site_address)
    }
}

/// The discovery document (`AC4.79`, `AC4.80`).
#[must_use]
pub fn discovery_document(settings: &Settings) -> Value {
    let base = settings.base();
    let mut grants = vec!["authorization_code"];
    if settings.password_grant {
        grants.push("password");
    }
    grants.extend(["refresh_token", "client_credentials"]);
    json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/authorize"),
        "token_endpoint": format!("{base}/token"),
        "jwks_uri": format!("{base}/jwk"),
        "registration_endpoint": format!("{base}/registration"),
        "end_session_endpoint": format!("{base}/logout"),
        "introspection_endpoint": format!("{base}/introspect"),
        "scopes_supported": server_scopes(settings.system_scopes),
        "response_types_supported": ["code"],
        "code_challenge_methods_supported": ["S256"],
        "grant_types_supported": grants,
        "response_modes_supported": ["query", "fragment", "form_post"],
        "subject_types_supported": ["public"],
        "claims_supported": SUPPORTED_CLAIMS,
        "require_request_uri_registration": false,
        "id_token_signing_alg_values_supported": ["RS256"],
        "token_endpoint_auth_methods_supported": ["client_secret_post"],
        "token_endpoint_auth_signing_alg_values_supported": ["RS256", "RS384"],
        "claims_locales_supported": ["en-US"],
        "ui_locales_supported": ["en-US"],
    })
}

/// Read the settings, or the 404 every `/oauth2/` path answers for an
/// unknown site (`AC4.181`) or with the APIs off (`AC4.75`).
async fn served(ctx: &AppContext, site: &str) -> Result<std::result::Result<Settings, Response>> {
    if site != SITE {
        return Ok(Err(Error::NotFound.into_response()));
    }
    let mut conn = ctx.db.acquire().await?;
    let settings = Settings::read(&mut conn).await.map_err(Error::wrap)?;
    if !settings.apis_on {
        return Ok(Err(Error::NotFound.into_response()));
    }
    Ok(Ok(settings))
}

/// `GET jwk` (`AC4.149`).
async fn jwk(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    keys: Option<Extension<Keys>>,
) -> Result<Response> {
    if let Err(refused) = served(&ctx, &site).await? {
        return Ok(refused);
    }
    let Some(Extension(keys)) = keys else {
        return Err(Error::InternalServerError);
    };
    let loaded = keys.get(&ctx).await?;
    Ok(Json(json!({ "keys": [loaded.verifier.jwk()] })).into_response())
}

/// `GET .well-known/openid-configuration` (`AC4.79`).
async fn discovery(State(ctx): State<AppContext>, Path(site): Path<String>) -> Result<Response> {
    Ok(match served(&ctx, &site).await? {
        Ok(settings) => Json(discovery_document(&settings)).into_response(),
        Err(refused) => refused,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(password_grant: bool, system_scopes: bool) -> Settings {
        Settings {
            site_address: "https://emr.example".to_owned(),
            apis_on: true,
            password_grant,
            system_scopes,
        }
    }

    #[test]
    fn endpoints_are_under_the_base() {
        let doc = discovery_document(&settings(false, false));
        assert_eq!(doc["issuer"], "https://emr.example/oauth2/default");
        assert_eq!(
            doc["token_endpoint"],
            "https://emr.example/oauth2/default/token"
        );
        assert_eq!(doc["jwks_uri"], "https://emr.example/oauth2/default/jwk");
        assert!(doc.get("userinfo_endpoint").is_none(), "AC4.80");
        assert_eq!(doc["require_request_uri_registration"], false);
        assert_eq!(doc["code_challenge_methods_supported"], json!(["S256"]));
    }

    #[test]
    fn password_appears_only_while_allowed() {
        let off = discovery_document(&settings(false, false));
        assert_eq!(
            off["grant_types_supported"],
            json!(["authorization_code", "refresh_token", "client_credentials"])
        );
        let on = discovery_document(&settings(true, false));
        assert_eq!(
            on["grant_types_supported"],
            json!([
                "authorization_code",
                "password",
                "refresh_token",
                "client_credentials"
            ])
        );
    }

    #[test]
    fn system_scopes_follow_the_setting() {
        let has = |doc: &Value| {
            doc["scopes_supported"]
                .as_array()
                .expect("scopes")
                .iter()
                .any(|s| s == "system/*.$export")
        };
        assert!(!has(&discovery_document(&settings(false, false))));
        assert!(has(&discovery_document(&settings(false, true))));
    }
}
