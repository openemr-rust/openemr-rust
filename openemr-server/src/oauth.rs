//! The OAuth 2 and OpenID Connect server under `/oauth2/` (`AC4.74`
//! onward), as it is implemented: discovery so far.

use axa::AppContext;
use axa::error::{Error, Result};
use axa::routes::Routes;
use axa_web_session::{Session, SessionPgPool};
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Extension, Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use axum::routing::{any, get, post};
use openemr_core::oauth::server_scopes;
use openemr_core::scope::Groups;
use openemr_db::oauth_clients::{self, NewClient, needs_approval};

use crate::authorize::{self as checks, Held, Params, Refused};
use crate::registration;
use openemr_db::login::{global, php_bool, php_int};
use openemr_db::oauth_keys::{OauthKeys, ensure};
use openemr_db::site_keys::SiteKeys;
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::sync::Arc;
use tokio::sync::OnceCell;

/// The only site served until multi-site is specified (`AC4.181`).
pub const SITE: &str = "default";

/// The claims OpenEMR's `ClaimRepository` supports (`AC4.79`), without the
/// two that are never sent (`AC4.135`).
pub const SUPPORTED_CLAIMS: [&str; 15] = [
    "profile",
    "email",
    "phone",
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
        .add("/{site}/registration", post(registration))
        .add("/{site}/client/{path}", any(client))
        .add("/{site}/authorize", get(authorize).post(authorize))
        .add(
            "/{site}/provider/login",
            get(crate::oauth_login::form).post(crate::oauth_login::form),
        )
        .add("/{site}/login/state", get(crate::oauth_login::state))
        .add(
            "/{site}/login",
            get(crate::oauth_login::form).post(crate::oauth_login::submit),
        )
        .add(
            "/{site}/scope-authorize-confirm",
            get(crate::oauth_consent::page),
        )
        .add("/{site}/consent/state", get(crate::oauth_consent::state))
        .add("/{site}/device/code", post(crate::oauth_consent::submit))
        .add(
            "/{site}/token",
            post(crate::oauth_token::token).options(crate::oauth_token::options),
        )
        .add(
            "/{site}/introspect",
            post(crate::oauth_introspect::introspect),
        )
        .add("/{site}/logout", get(crate::oauth_logout::logout))
        .add(
            "/{site}/smart/smart-style",
            get(crate::smart_style::smart_style),
        )
        .add(
            "/{site}/smart/patient-select",
            get(crate::oauth_patient::select),
        )
        .add(
            "/{site}/smart/patient-select/state",
            get(crate::oauth_patient::state),
        )
        .add(
            "/{site}/smart/patient-select-confirm",
            post(crate::oauth_patient::confirm),
        )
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

    /// The site's keys.
    #[must_use]
    pub fn site(&self) -> &SiteKeys {
        &self.site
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
        "response_modes_supported": ["query"],
        "subject_types_supported": ["public"],
        "claims_supported": SUPPORTED_CLAIMS,
        "require_request_uri_registration": false,
        "id_token_signing_alg_values_supported": ["RS256"],
        "token_endpoint_auth_methods_supported":
            ["client_secret_basic", "client_secret_post", "private_key_jwt"],
        "token_endpoint_auth_signing_alg_values_supported": ["RS256", "RS384"],
        "claims_locales_supported": ["en-US"],
        "ui_locales_supported": ["en-US"],
    })
}

/// Read the settings, or the 404 every `/oauth2/` path answers for an
/// unknown site (`AC4.181`) or with the APIs off (`AC4.75`).
pub(crate) async fn served(
    ctx: &AppContext,
    site: &str,
) -> Result<std::result::Result<Settings, Response>> {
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

/// An RFC 6749 error object (`AC4.180`).
#[must_use]
pub fn oauth_error(status: StatusCode, code: &str, message: &str, hint: Option<&str>) -> Response {
    let mut body = json!({ "error": code, "error_description": message });
    if let Some(hint) = hint {
        body["hint"] = json!(hint);
    }
    body["message"] = json!(message);
    (status, Json(body)).into_response()
}

/// league's `serverError`.
fn server_error(hint: &str) -> Response {
    oauth_error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "server_error",
        &format!(
            "The authorization server encountered an unexpected condition which prevented it from fulfilling the request: {hint}"
        ),
        None,
    )
}

/// Why the `jwks_uri` in `body`, if any, may not be fetched: the address
/// checks, then its host's addresses (`SsrfSafeUrlValidator`, `AC4.85`).
async fn jwks_uri_reason(body: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let uri = value.get("jwks_uri")?.as_str()?;
    jwks_uri_addresses(uri).await.err()
}

/// The addresses a `jwks_uri` may be fetched from, or why it may not be
/// (`SsrfSafeUrlValidator::validateAndPin`, `AC4.84`, `AC4.117`).
///
/// # Errors
///
/// The reason it is refused.
pub(crate) async fn jwks_uri_addresses(
    uri: &str,
) -> std::result::Result<Vec<std::net::IpAddr>, String> {
    let host = registration::jwks_uri_host(uri).map_err(str::to_owned)?;
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return Ok(vec![ip]);
    }
    let addresses: Vec<std::net::IpAddr> = match tokio::net::lookup_host((host.as_str(), 443)).await
    {
        Ok(found) => found.map(|a| a.ip()).collect(),
        Err(_) => Vec::new(),
    };
    if addresses.is_empty() {
        return Err("url host does not resolve to any address".to_owned());
    }
    if addresses
        .iter()
        .any(|ip| registration::unsafe_address(*ip).is_some())
    {
        return Err("url host resolves to a non-public address".to_owned());
    }
    Ok(addresses)
}

/// `POST registration` (`AC4.81`–`AC4.91`).
async fn registration(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    keys: Option<Extension<Keys>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response> {
    let settings = match served(&ctx, &site).await? {
        Ok(settings) => settings,
        Err(refused) => return Ok(refused),
    };
    let Some(Extension(keys)) = keys else {
        return Err(Error::InternalServerError);
    };
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok());
    let uri_reason = jwks_uri_reason(&body).await;
    let known = Groups::new(
        server_scopes(settings.system_scopes)
            .iter()
            .map(String::as_str),
    );
    let checked = registration::check(content_type, &body, &known, &|_| uri_reason.clone());
    let reg = match checked {
        Ok(reg) => reg,
        Err(refusal) => {
            if refusal.message == "jwks_uri is not an acceptable URL"
                && let Some(reason) = &uri_reason
            {
                let mut conn = ctx.db.acquire().await?;
                openemr_db::audit::new_event(
                    &mut conn,
                    "oauth-jwks-uri-rejected",
                    "",
                    "",
                    false,
                    &format!("jwks_uri rejected at client registration: {reason}"),
                )
                .await
                .map_err(Error::wrap)?;
            }
            return Ok(oauth_error(
                StatusCode::BAD_REQUEST,
                refusal.code,
                &refusal.message,
                refusal.hint.as_deref(),
            ));
        }
    };
    match store(&ctx, keys.site(), &settings, &reg).await {
        Ok(answer) => Ok((
            StatusCode::CREATED,
            [
                (header::CACHE_CONTROL, "no-store"),
                (header::PRAGMA, "no-cache"),
            ],
            Json(answer),
        )
            .into_response()),
        Err(error) => {
            tracing::error!(%error, "client registration failed");
            Ok(server_error("Try again. Unable to create account"))
        }
    }
}

/// Generate the client's values, store it in one transaction, and build
/// the answer (`AC4.89`–`AC4.91`).
async fn store(
    ctx: &AppContext,
    site: &SiteKeys,
    settings: &Settings,
    reg: &registration::Registration,
) -> std::result::Result<Value, Box<dyn std::error::Error + Send + Sync>> {
    use openemr_auth::oauth_keys::random_token;
    let client_id = random_token(32)?;
    let registration_token = random_token(32)?;
    let path = random_token(16)?;
    let secret = if reg.confidential {
        Some(random_token(64)?)
    } else {
        None
    };
    let dsi_name = reg.text("dsi_type").unwrap_or_else(|| "none".to_owned());
    let dsi_type: i16 = match dsi_name.as_str() {
        "evidence" => 1,
        "predictive" => 2,
        _ => 0,
    };
    site.make_missing(&ctx.db).await?;
    let mut tx = ctx.db.begin().await?;
    let setting = global(&mut tx, "database_encryption", "1").await?;
    let encrypt = !(setting.is_empty() || setting == "0");
    let stored_secret = match &secret {
        Some(secret) => Some(site.encrypt_for_database(&mut tx, secret, encrypt).await?),
        None => None,
    };
    let manual = global(&mut tx, "oauth_app_manual_approval", "0").await?;
    let scopes: Vec<&str> = reg.scope.split(' ').collect();
    let client = NewClient {
        client_id: client_id.clone(),
        client_role: if reg.confidential { "user" } else { "patient" }.to_owned(),
        client_name: reg.text("client_name"),
        client_secret: stored_secret,
        registration_token: registration_token.clone(),
        registration_uri_path: path.clone(),
        contacts: reg.text("contacts"),
        redirect_uri: reg.text("redirect_uris"),
        grant_types: reg.grant_types.join("|"),
        scope: reg.scope.clone(),
        site_id: SITE.to_owned(),
        logout_redirect_uris: reg.text("post_logout_redirect_uris"),
        jwks_uri: reg.text("jwks_uri"),
        jwks: reg.text("jwks"),
        initiate_login_uri: reg.text("initiate_login_uri"),
        policy_uri: reg.text("policy_uri"),
        tos_uri: reg.text("tos_uri"),
        enabled: !needs_approval(reg.confidential, &scopes, &manual),
        dsi_type,
    };
    oauth_clients::insert(&mut tx, &client).await?;
    let sent: Vec<(String, String)> = reg
        .metadata
        .get("dsi_source_attributes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|a| {
            let text = |v: Option<&Value>| match v {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Number(n)) => n.to_string(),
                Some(Value::Bool(true)) => "1".to_owned(),
                _ => String::new(),
            };
            (text(a.get("name")), text(a.get("value")))
        })
        .collect();
    oauth_clients::insert_dsi_attributes(&mut tx, &client_id, dsi_type, &sent).await?;
    tx.commit().await?;

    Ok(answer(
        settings,
        reg,
        &Issued {
            client_id,
            secret,
            registration_token,
            path,
            role: client.client_role,
            dsi_name,
        },
    ))
}

/// What a registration generated.
struct Issued {
    client_id: String,
    secret: Option<String>,
    registration_token: String,
    path: String,
    role: String,
    dsi_name: String,
}

/// The registration's answer (`AC4.91`).
fn answer(settings: &Settings, reg: &registration::Registration, issued: &Issued) -> Value {
    let Issued {
        client_id,
        secret,
        registration_token,
        path,
        role,
        dsi_name,
    } = issued;
    let issued_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut answer = serde_json::Map::new();
    answer.insert("client_id".into(), json!(client_id));
    answer.insert(
        "client_secret".into(),
        json!(secret.clone().unwrap_or_default()),
    );
    answer.insert(
        "registration_access_token".into(),
        json!(registration_token),
    );
    answer.insert(
        "registration_client_uri".into(),
        json!(format!("{}/client/{path}", settings.base())),
    );
    answer.insert("client_id_issued_at".into(), json!(issued_at));
    answer.insert("client_secret_expires_at".into(), json!(0));
    answer.insert("client_role".into(), json!(role));
    for (key, value) in &reg.metadata {
        let shown = if registration::LIST_KEYS.contains(&key.as_str()) {
            json!(
                value
                    .as_str()
                    .unwrap_or_default()
                    .split('|')
                    .collect::<Vec<_>>()
            )
        } else if key == "jwks" {
            serde_json::from_str(value.as_str().unwrap_or("null")).unwrap_or(Value::Null)
        } else if key == "require_auth_time" {
            json!(value.as_i64() == Some(1))
        } else {
            value.clone()
        };
        answer.insert(key.clone(), shown);
    }
    answer.insert("grant_types".into(), json!(reg.grant_types));
    answer.insert("dsi_type".into(), json!(dsi_name));
    Value::Object(answer)
}

/// Equal, in time that depends only on the lengths (`hash_equals`).
pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The token `Authorization: Bearer <token>` carries.
fn bearer(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.trim().split_once(char::is_whitespace)?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then(|| token.to_owned())
}

/// The name of a decision support type (`DSI_TYPES`).
fn dsi_name(dsi_type: i16) -> &'static str {
    match dsi_type {
        1 => "evidence",
        2 => "predictive",
        _ => "none",
    }
}

fn forbidden(message: &str) -> Response {
    oauth_error(StatusCode::FORBIDDEN, "invalid_request", message, None)
}

/// The 405 every method but `GET` gets (`AC4.175`).
fn get_only() -> Response {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [
            (header::ALLOW, "GET"),
            (header::CACHE_CONTROL, "no-store"),
            (header::PRAGMA, "no-cache"),
        ],
        Json(json!({
            "error": "invalid_request",
            "error_description": "Only GET is supported on the client configuration endpoint",
        })),
    )
        .into_response()
}

/// The registration access token: a form field `access_token`, else
/// `Authorization: Bearer` (`AC4.176`).
fn presented_token(headers: &HeaderMap, body: &[u8]) -> Option<String> {
    let is_form = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("application/x-www-form-urlencoded"));
    let form_token = is_form
        .then(|| {
            openemr_core::scope::parse_str(&String::from_utf8_lossy(body))
                .remove("access_token")
                .and_then(|v| match v {
                    openemr_core::scope::ConstraintValue::One(s) if !s.is_empty() && s != "0" => {
                        Some(s)
                    }
                    _ => None,
                })
        })
        .flatten();
    form_token.or_else(|| bearer(headers))
}

/// `client/<path>`: reading a registration (`AC4.175`–`AC4.179`).
async fn client(
    State(ctx): State<AppContext>,
    Path((site, path)): Path<(String, String)>,
    keys: Option<Extension<Keys>>,
    method: axum::http::Method,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response> {
    let settings = match served(&ctx, &site).await? {
        Ok(settings) => settings,
        Err(refused) => return Ok(refused),
    };
    if method != axum::http::Method::GET {
        return Ok(get_only());
    }
    let Some(Extension(keys)) = keys else {
        return Err(Error::InternalServerError);
    };
    let Some(token) = presented_token(&headers, &body) else {
        return Ok(forbidden("No Access Code"));
    };
    let mut conn = ctx.db.acquire().await?;
    let Some(row) = oauth_clients::by_registration_path(&mut conn, &path)
        .await
        .map_err(Error::wrap)?
    else {
        return Ok(forbidden("Invalid client"));
    };
    let Some(stored) = row
        .registration_token
        .clone()
        .filter(|stored| constant_time_eq(stored.as_bytes(), token.as_bytes()))
    else {
        return Ok(forbidden("Invalid registration token"));
    };
    if row.is_enabled != 1 {
        return Ok(forbidden("Invalid client"));
    }
    let secret = match &row.client_secret {
        None => String::new(),
        Some(value) => match keys.site().decrypt_from_database(&mut conn, value).await {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(_) => {
                return Ok(oauth_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "server_error",
                    "Client secret decryption failed",
                    None,
                ));
            }
        },
    };
    let split = |value: &Option<String>| -> Vec<String> {
        match value.as_deref() {
            None | Some("") => Vec::new(),
            Some(text) => text.split('|').map(str::to_owned).collect(),
        }
    };
    let new_token = openemr_auth::oauth_keys::random_token(32).map_err(Error::wrap)?;
    let mut answer = json!({
        "client_id": row.client_id,
        "client_secret": secret,
        "contacts": split(&row.contacts),
        "application_type": row.client_role,
        "client_name": row.client_name,
        "redirect_uris": split(&row.redirect_uri),
        "registration_access_token": new_token,
        "registration_client_uri": format!("{}/client/{path}", settings.base()),
        "dsi_type": dsi_name(row.dsi_type),
    });
    if row.dsi_type != 0 {
        let attributes = oauth_clients::dsi_attributes(&mut conn, &row.client_id, row.dsi_type)
            .await
            .map_err(Error::wrap)?;
        answer["dsi_source_attributes"] = attributes
            .into_iter()
            .map(|(name, value)| json!({ "name": name, "value": value }))
            .collect();
    }
    let rotated =
        oauth_clients::rotate_registration_token(&mut conn, &row.client_id, &stored, &new_token)
            .await
            .map_err(Error::wrap)?;
    if !rotated {
        return Ok(forbidden("Invalid registration token"));
    }
    Ok((
        StatusCode::OK,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::PRAGMA, "no-cache"),
        ],
        Json(answer),
    )
        .into_response())
}

/// The session key of the authorization request being answered (`AC4.98`).
pub const HELD_KEY: &str = "openemr.oauth2_request";

/// Whether `launch` is a launch token this server issued (`AC4.94`,
/// `SMARTLaunchToken::deserialize`): base64 of a value encrypted with the
/// site's drive keys, holding a JSON object. Only its length and SHA-256
/// would be logged, never the token.
async fn launch_issued_here(ctx: &AppContext, site: &SiteKeys, launch: &str) -> bool {
    let Ok(mut conn) = ctx.db.acquire().await else {
        return false;
    };
    decrypt_launch(&mut conn, site, launch)
        .await
        .and_then(|json| serde_json::from_slice::<Value>(&json).ok())
        .is_some_and(|v| v.is_object())
}

/// A launch token decrypted: base64 of a standard `CryptoGen` value
/// (`AC4.168`); none when it does not decode or authenticate.
pub(crate) async fn decrypt_launch(
    conn: &mut sqlx::PgConnection,
    site: &SiteKeys,
    launch: &str,
) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(launch.trim())
        .ok()?;
    let text = String::from_utf8(bytes).ok()?;
    openemr_auth::cryptogen::version_of(&text).ok()?;
    site.decrypt_from_database(conn, &text).await.ok()
}

/// A refusal of the authorization request (`AC4.99`, `AC4.180`).
pub(crate) fn refused(refusal: &Refused, params: &Params, headers: &HeaderMap) -> Response {
    if let Some(location) = refusal.location(params.get("state")) {
        return (StatusCode::FOUND, [(header::LOCATION, location)]).into_response();
    }
    let body: serde_json::Map<String, Value> = refusal
        .members()
        .into_iter()
        .map(|(k, v)| (k.to_owned(), Value::String(v)))
        .collect();
    let status = StatusCode::from_u16(refusal.status).unwrap_or(StatusCode::BAD_REQUEST);
    let mut response = (status, Json(Value::Object(body))).into_response();
    if refusal.code == "invalid_client"
        && let Some(sent) = headers.get(header::AUTHORIZATION)
    {
        let scheme = if sent.as_bytes().starts_with(b"Bearer") {
            "Bearer"
        } else {
            "Basic"
        };
        if let Ok(value) = format!("{scheme} realm=\"OAuth\"").parse() {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, value);
        }
    }
    response
}

/// `authorize` (`AC4.92`–`AC4.99`): check the request, hold it in the
/// session, and send the user to sign in.
#[allow(
    clippy::too_many_arguments,
    reason = "an axum handler takes one argument per extractor"
)]
async fn authorize(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    keys: Option<Extension<Keys>>,
    session: Session<SessionPgPool>,
    method: axum::http::Method,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response> {
    let settings = match served(&ctx, &site).await? {
        Ok(settings) => settings,
        Err(refused) => return Ok(refused),
    };
    let Some(Extension(keys)) = keys else {
        return Err(Error::InternalServerError);
    };
    let mut pairs: Vec<(String, String)> =
        form_urlencoded::parse(query.unwrap_or_default().as_bytes())
            .into_owned()
            .collect();
    let is_form = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("application/x-www-form-urlencoded"));
    if method == axum::http::Method::POST && is_form {
        pairs.extend(form_urlencoded::parse(&body).into_owned());
    }
    let params = Params::new(pairs);
    // A new request keeps nothing of the one before: not its user, nor a
    // sign-in waiting for its second factor (`AC4.187`).
    if session.get::<Value>(HELD_KEY).is_some() {
        session.remove(HELD_KEY);
    }
    crate::oauth_login::forget(&session);
    let address = &settings.site_address;
    let audiences = [
        format!("{address}/apis/{SITE}/fhir"),
        format!("{address}/apis/{SITE}/api"),
        format!("{address}/apis/{SITE}/portal"),
    ];
    let launch_ok = match params.get("launch") {
        Some(launch) if !checks::php_empty(Some(launch)) => {
            launch_issued_here(&ctx, keys.site(), launch).await
        }
        _ => false,
    };
    let client_id = match checks::before_client(&params, &audiences, &|_| launch_ok) {
        Ok(id) => id.to_owned(),
        Err(refusal) => return Ok(refused(&refusal, &params, &headers)),
    };
    let mut conn = ctx.db.acquire().await?;
    let row = oauth_clients::authorizing(&mut conn, &client_id)
        .await
        .map_err(Error::wrap)?;
    let split = |v: Option<String>| -> Vec<String> {
        v.filter(|s| !s.is_empty())
            .map_or_else(Vec::new, |s| s.split('|').map(str::to_owned).collect())
    };
    let client = row.map(|r| checks::Client {
        id: r.client_id,
        role: r.client_role.unwrap_or_default(),
        name: r.client_name,
        redirect_uris: split(r.redirect_uri),
        confidential: r.is_confidential == 1,
        enabled: r.is_enabled == 1,
        grant_types: split(r.grant_types),
    });
    let known = Groups::new(
        server_scopes(settings.system_scopes)
            .iter()
            .map(String::as_str),
    );
    let held: Held = match checks::with_client(&params, client.as_ref(), &known) {
        Ok(held) => held,
        Err(refusal) => return Ok(refused(&refusal, &params, &headers)),
    };
    // Kept for a visitor not yet signed in, through login and consent.
    session.set_store(true);
    session.set(HELD_KEY, held);
    if session
        .get::<String>(crate::oauth_patient::PATIENT_KEY)
        .is_some()
    {
        session.remove(crate::oauth_patient::PATIENT_KEY);
    }
    Ok((
        StatusCode::TEMPORARY_REDIRECT,
        [(header::LOCATION, format!("/oauth2/{SITE}/provider/login"))],
    )
        .into_response())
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

    /// `AC4.79`, `AC4.80`: member by member, OpenEMR's recorded document but
    /// for what is listed here.
    #[test]
    fn discovery_is_openemrs_but_for_what_differs() {
        let recorded: Value =
            serde_json::from_str(include_str!("../tests/golden/oauth/discovery.json"))
                .expect("json");
        let theirs = recorded["body"].as_object().expect("a document");
        let base = theirs["issuer"].as_str().expect("issuer");
        let ours = discovery_document(&Settings {
            site_address: base.trim_end_matches("/oauth2/default").to_owned(),
            apis_on: true,
            password_grant: true,
            system_scopes: false,
        });
        let ours = ours.as_object().expect("a document");
        let mut differ: Vec<&str> = theirs
            .keys()
            .chain(ours.keys())
            .filter(|name| theirs.get(*name) != ours.get(*name))
            .map(String::as_str)
            .collect();
        differ.sort_unstable();
        differ.dedup();
        assert_eq!(
            differ,
            [
                "claims_supported",
                "code_challenge_methods_supported",
                "grant_types_supported",
                "require_request_uri_registration",
                "response_modes_supported",
                "response_types_supported",
                "scopes_supported",
                "token_endpoint_auth_methods_supported",
                "userinfo_endpoint",
            ]
        );
        assert_eq!(ours["response_modes_supported"], json!(["query"]));
        assert_eq!(ours["response_types_supported"], json!(["code"]));
        assert_eq!(
            ours["token_endpoint_auth_methods_supported"],
            json!([
                "client_secret_basic",
                "client_secret_post",
                "private_key_jwt"
            ])
        );
        let list = |document: &serde_json::Map<String, Value>, name: &str| -> Vec<String> {
            serde_json::from_value(document[name].clone()).expect("a list")
        };
        let mut claims = list(theirs, "claims_supported");
        claims.retain(|c| c != "email_verified" && c != "phone_verified");
        assert_eq!(list(ours, "claims_supported"), claims, "AC4.135");
        let known = list(theirs, "scopes_supported");
        let added: Vec<String> = list(ours, "scopes_supported")
            .into_iter()
            .filter(|scope| !known.contains(scope))
            .collect();
        assert_eq!(added, ["user/insurance.$reopen-charges"], "AC4.157");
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
