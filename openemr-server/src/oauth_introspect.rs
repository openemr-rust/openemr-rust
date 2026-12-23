//! Token introspection (`AC4.136`–`AC4.141`, RFC 7662), from OpenEMR's
//! `TokenIntrospectionRestController`.

use axa::AppContext;
use axa::error::Result;
use axum::body::Bytes;
use axum::extract::{Extension, Path, State};
use axum::http::header;
use axum::response::{IntoResponse as _, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use openemr_db::oauth_clients;
use openemr_db::oauth_keys::OauthKeys;
use openemr_db::oauth_tokens;
use openemr_db::site_keys::SiteKeys;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::assertion;
use crate::authorize::Params;
use crate::client_keys::{self, Fetched};
use crate::oauth::{Keys, Settings, served};
use crate::oauth_consent::{code_digest, unix_now};
use crate::oauth_token::{Failure, JWT_BEARER, by_assertion, by_secret, fhir_user};

/// Context members that never override the token's own (`AC4.139`).
const OWN: [&str; 8] = [
    "active",
    "status",
    "scope",
    "exp",
    "sub",
    "jti",
    "aud",
    "client_id",
];

/// The answer: 200 JSON, never cached (`AC4.136`).
fn answer(body: &Value) -> Response {
    (
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
            (header::PRAGMA, "no-cache"),
        ],
        body.to_string(),
    )
        .into_response()
}

fn inactive() -> Response {
    answer(&json!({"active": false}))
}

/// `POST introspect` (`AC4.136`): every failure is `{"active":false}`,
/// its cause logged without the token (`AC4.137`).
///
/// # Errors
///
/// A database failure before the site's settings are read.
pub async fn introspect(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    keys: Option<Extension<Keys>>,
    body: Bytes,
) -> Result<Response> {
    let settings = match served(&ctx, &site).await? {
        Ok(settings) => settings,
        Err(refused) => return Ok(refused),
    };
    let params = Params::new(form_urlencoded::parse(&body).into_owned());
    let Some(Extension(keys)) = keys else {
        return Ok(inactive());
    };
    let outcome: std::result::Result<Option<Value>, Failure> = async {
        let signing = keys.get(&ctx).await.map_err(|e| e.to_string())?;
        let token_url = format!("{}/token", settings.base());
        let fetched = client_keys::needed(&ctx.db, &params, &token_url).await?;
        let mut conn = ctx.db.acquire().await?;
        examined(
            &mut conn,
            &signing,
            keys.site(),
            &settings,
            &params,
            fetched.as_ref(),
        )
        .await
    }
    .await;
    Ok(match outcome {
        Ok(Some(body)) => answer(&body),
        Ok(None) => inactive(),
        Err(error) => {
            tracing::error!(%error, "token introspection failed");
            inactive()
        }
    })
}

/// The caller, authenticated as at the token endpoint (`AC4.137`).
async fn caller(
    conn: &mut PgConnection,
    site: &SiteKeys,
    settings: &Settings,
    params: &Params,
    fetched: Option<&Fetched>,
) -> std::result::Result<std::result::Result<String, &'static str>, Failure> {
    let sent_id = params.get("client_id").filter(|c| !c.is_empty());
    let jwt = params.get("client_assertion").filter(|a| !a.is_empty());
    let jwt_type = params
        .get("client_assertion_type")
        .filter(|t| !t.is_empty());
    if let (Some(jwt), Some(jwt_type)) = (jwt, jwt_type) {
        if jwt_type != JWT_BEARER {
            return Ok(Err("Client assertion must be a JWT"));
        }
        let Some(parsed) = assertion::parse(jwt) else {
            return Ok(Err("Client assertion could not be parsed"));
        };
        let Some(id) = parsed.subject() else {
            return Ok(Err("Client assertion names no client"));
        };
        if sent_id.is_some_and(|sent| sent != id) {
            return Ok(Err("Client ID mismatch"));
        }
        let Some(client) = oauth_clients::authorizing(conn, id).await? else {
            return Ok(Err("Not a registered client"));
        };
        let token_url = format!("{}/token", settings.base());
        if by_assertion(conn, &client, &parsed, &token_url, fetched)
            .await?
            .is_err()
        {
            return Ok(Err("Client failed security"));
        }
        return Ok(Ok(client.client_id));
    }
    let Some(id) = sent_id else {
        return Ok(Err("Not a registered client"));
    };
    let Some(client) = oauth_clients::authorizing(conn, id).await? else {
        return Ok(Err("Not a registered client"));
    };
    let secret = params.get("client_secret").filter(|s| !s.is_empty());
    if secret.is_none() && client.is_confidential == 1 {
        return Ok(Err("Invalid client app type"));
    }
    if client.is_enabled != 1 {
        return Ok(Err("Client failed security"));
    }
    if client
        .client_secret
        .as_deref()
        .is_some_and(|s| !s.is_empty())
        && by_secret(conn, site, &client, secret.map(str::to_owned))
            .await?
            .is_err()
    {
        return Ok(Err("Client failed security"));
    }
    Ok(Ok(client.client_id))
}

/// The answer for an authenticated caller, or none when inactive.
async fn examined(
    conn: &mut PgConnection,
    keys: &OauthKeys,
    site: &SiteKeys,
    settings: &Settings,
    params: &Params,
    fetched: Option<&Fetched>,
) -> std::result::Result<Option<Value>, Failure> {
    let Some(token) = params.get("token").filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    let client_id = match caller(conn, site, settings, params, fetched).await? {
        Ok(id) => id,
        Err(reason) => {
            tracing::info!(reason, "token introspection refused the caller");
            return Ok(None);
        }
    };
    let hint = match params.get("token_type_hint").filter(|h| !h.is_empty()) {
        None if token.split('.').count() == 3 => "access_token",
        None => "refresh_token",
        Some(hint @ ("access_token" | "refresh_token")) => hint,
        Some(_) => return Ok(None),
    };
    if hint == "access_token" {
        access(conn, keys, settings, token, &client_id).await
    } else {
        refresh(conn, token, &client_id).await
    }
}

/// The claims of an access token this server signed, unexpired.
#[must_use]
pub fn verified(keys: &OauthKeys, token: &str, now: u64) -> Option<Map<String, Value>> {
    let mut parts = token.split('.');
    let (Some(header), Some(payload), Some(signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let header: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(header).ok()?).ok()?;
    if header["alg"] != "RS256" {
        return None;
    }
    let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
    if !keys.verifier.verify_rs256(
        format!("{}.{payload}", token.split('.').next()?).as_bytes(),
        &signature,
    ) {
        return None;
    }
    let Value::Object(claims) =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?
    else {
        return None;
    };
    claims["exp"].as_u64().filter(|exp| *exp > now)?;
    Some(claims)
}

/// An access token (`AC4.139`).
async fn access(
    conn: &mut PgConnection,
    keys: &OauthKeys,
    settings: &Settings,
    token: &str,
    client_id: &str,
) -> std::result::Result<Option<Value>, Failure> {
    let Some(claims) = verified(keys, token, unix_now()) else {
        return Ok(None);
    };
    let text = |key: &str| {
        claims
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let (sub, jti) = (text("sub"), text("jti"));
    let audience = match claims.get("aud") {
        Some(Value::Array(list)) => list
            .first()
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        _ => text("aud"),
    };
    if audience != client_id || !oauth_tokens::trusted(conn, client_id, &sub).await? {
        return Ok(None);
    }
    let Some(stored) = oauth_tokens::access_token(conn, &jti)
        .await?
        .filter(|t| !t.revoked)
    else {
        return Ok(None);
    };
    let scopes: Vec<&str> = claims
        .get("scopes")
        .and_then(Value::as_array)
        .map_or_default(|list| list.iter().filter_map(Value::as_str).collect());
    let mut body = Map::new();
    if let Some(Value::Object(context)) = stored
        .context
        .as_deref()
        .and_then(|c| serde_json::from_str(c).ok())
    {
        for (key, value) in context {
            if !OWN.contains(&key.as_str()) {
                body.insert(key, value);
            }
        }
    }
    if let Some(user) = stored.user_id.as_deref().filter(|u| !u.is_empty()) {
        body.insert(
            "fhirUser".into(),
            Value::String(fhir_user(conn, settings, user).await?.1),
        );
    }
    body.insert("active".into(), Value::Bool(true));
    body.insert("status".into(), Value::String("active".into()));
    body.insert("scope".into(), Value::String(scopes.join(" ")));
    body.insert(
        "exp".into(),
        claims.get("exp").cloned().unwrap_or(Value::Null),
    );
    body.insert("sub".into(), Value::String(sub));
    body.insert("jti".into(), Value::String(jti));
    body.insert("aud".into(), Value::String(audience));
    body.insert(
        "iss".into(),
        claims.get("iss").cloned().unwrap_or(Value::Null),
    );
    body.insert("client_id".into(), Value::String(client_id.to_owned()));
    Ok(Some(Value::Object(body)))
}

/// A refresh token (`AC4.140`): its scopes are its access token's.
async fn refresh(
    conn: &mut PgConnection,
    token: &str,
    client_id: &str,
) -> std::result::Result<Option<Value>, Failure> {
    let Some(stored) = oauth_tokens::refresh_token(conn, &code_digest(token)).await? else {
        return Ok(None);
    };
    let user = stored.user_id.unwrap_or_default();
    if stored.expired
        || stored.revoked
        || stored.client_id.as_deref() != Some(client_id)
        || !oauth_tokens::trusted(conn, client_id, &user).await?
    {
        return Ok(None);
    }
    let jti = token.rsplit_once('.').map_or_default(|(_, jti)| jti);
    let scopes: Vec<String> = oauth_tokens::access_token(conn, jti)
        .await?
        .and_then(|a| a.scope)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    Ok(Some(json!({
        "active": true,
        "status": "active",
        "scope": scopes.join(" "),
        "exp": stored.exp,
        "sub": user,
        "client_id": client_id,
    })))
}
