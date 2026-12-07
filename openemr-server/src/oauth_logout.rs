//! Logout (`AC4.142`–`AC4.145`, OpenID Connect RP-Initiated Logout),
//! from `AuthorizationController::userSessionLogout`.

use axa::AppContext;
use axa::error::{Error, Result};
use axa_web_session::{Session, SessionPgPool};
use axum::extract::{Extension, Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use openemr_db::oauth_keys::OauthKeys;
use openemr_db::oauth_tokens;
use openemr_db::translation::xl;
use serde_json::{Map, Value};

use crate::auth::session_language;
use crate::authorize::{Params, Refused, form_encode};
use crate::oauth::{HELD_KEY, Keys, refused, served};
use crate::oauth_login::BOUND_KEY;

/// Why an ID token hint is refused (`AC4.143`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintError {
    /// Not a JWT.
    Unparsed,
    /// Not signed by this server's key, or not issued by `<base>`.
    Unverified,
}

/// The claims of an ID token hint: a JWT signed RS256 with the server's
/// key, issued by `issuer`; its expiry is not checked (`AC4.143`).
///
/// # Errors
///
/// The [`HintError`].
pub fn hint_claims(
    keys: &OauthKeys,
    token: &str,
    issuer: &str,
) -> std::result::Result<Map<String, Value>, HintError> {
    let parts: Vec<&str> = token.split('.').collect();
    let [header, payload, signature] = parts[..] else {
        return Err(HintError::Unparsed);
    };
    let decode = |part: &str| -> Option<Value> {
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).ok()?).ok()
    };
    let (Some(Value::Object(header)), Some(Value::Object(claims)), Ok(signature)) = (
        decode(header),
        decode(payload),
        URL_SAFE_NO_PAD.decode(signature),
    ) else {
        return Err(HintError::Unparsed);
    };
    let signed = header.get("alg").and_then(Value::as_str) == Some("RS256")
        && keys
            .verifier
            .verify_rs256(format!("{}.{}", parts[0], parts[1]).as_bytes(), &signature);
    if !signed || claims.get("iss").and_then(Value::as_str) != Some(issuer) {
        return Err(HintError::Unverified);
    }
    Ok(claims)
}

/// Where to go after logout: `uri` when it is exactly one of
/// `registered` (`|`-joined), with `state` appended when sent.
#[must_use]
pub fn logout_location(registered: &str, uri: &str, state: &str) -> Option<String> {
    if uri.is_empty() || !registered.split('|').any(|r| r == uri) {
        return None;
    }
    if state.is_empty() {
        return Some(uri.to_owned());
    }
    let separator = if uri.contains('?') { '&' } else { '?' };
    Some(format!(
        "{uri}{separator}state={}",
        form_encode(state).replace('+', "%20")
    ))
}

/// Text with HTML's five special characters escaped, as OpenEMR sends it.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#039;"),
            c => out.push(c),
        }
    }
    out
}

/// The redirect to `location`, else `text` translated (`AC4.145`).
async fn farewell(
    conn: &mut sqlx::PgConnection,
    lang: i32,
    location: Option<String>,
    status: StatusCode,
    text: &str,
) -> Result<Response> {
    if let Some(location) = location {
        return Ok((
            StatusCode::TEMPORARY_REDIRECT,
            [(header::LOCATION, location)],
        )
            .into_response());
    }
    let text = escape(&xl(conn, lang, text).await.map_err(Error::wrap)?);
    Ok((
        status,
        [(header::CONTENT_TYPE, "text/plain; charset=UTF-8")],
        text,
    )
        .into_response())
}

/// `GET logout` (`AC4.142`–`AC4.145`).
///
/// # Errors
///
/// A database failure.
pub async fn logout(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    keys: Option<Extension<Keys>>,
    session: Session<SessionPgPool>,
    Query(query): Query<Vec<(String, String)>>,
    headers: HeaderMap,
) -> Result<Response> {
    let settings = match served(&ctx, &site).await? {
        Ok(settings) => settings,
        Err(refused) => return Ok(refused),
    };
    // The OAuth session ends whatever the outcome (OpenEMR's `invalidate`).
    session.remove(HELD_KEY);
    session.remove(BOUND_KEY);
    let params = Params::new(query);
    let refuse = |status: u16, message: &str| {
        refused(
            &Refused::new(status, "invalid_request", message, None),
            &Params::default(),
            &headers,
        )
    };
    let Some(hint) = params.get("id_token_hint").filter(|h| !h.is_empty()) else {
        return Ok(refuse(400, "Id token missing from request"));
    };
    let uri = params.get("post_logout_redirect_uri").unwrap_or_default();
    let state = params.get("state").unwrap_or_default();
    let signing = match keys {
        Some(Extension(keys)) => keys.get(&ctx).await.ok(),
        None => None,
    };
    let Some(signing) = signing else {
        tracing::error!("OAuth2 public key not readable");
        return Ok(refuse(500, "Id token hint cannot be verified"));
    };
    let claims = match hint_claims(&signing, hint, &settings.base()) {
        Ok(claims) => claims,
        Err(HintError::Unparsed) => return Ok(refuse(400, "Id token hint could not be parsed")),
        Err(HintError::Unverified) => return Ok(refuse(400, "Id token hint failed verification")),
    };
    let client_id = match claims.get("aud") {
        Some(Value::String(aud)) => aud.clone(),
        Some(Value::Array(list)) => list
            .first()
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        _ => String::new(),
    };
    let user = claims
        .get("sub")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let nonce = claims
        .get("nonce")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut conn = ctx.db.acquire().await?;
    let lang = session_language(&session);
    let registered = oauth_tokens::logout_uris(&mut conn, &client_id)
        .await
        .map_err(Error::wrap)?
        .unwrap_or_default();
    let Some((id, cache)) = oauth_tokens::trusted_record(&mut conn, &client_id, user)
        .await
        .map_err(Error::wrap)?
    else {
        return farewell(
            &mut conn,
            lang,
            logout_location(&registered, uri, state),
            StatusCode::UNAUTHORIZED,
            "You are currently not signed in.",
        )
        .await;
    };
    let held = cache
        .as_deref()
        .and_then(|c| serde_json::from_str::<Value>(c).ok())
        .and_then(|c| c.get("nonce").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default();
    if held != nonce {
        tracing::error!(
            client_id,
            "OAuth error: Id token not issued from this server"
        );
        return Ok(refuse(400, "Id token not issued from this server"));
    }
    oauth_tokens::forget_trusted(&mut conn, id)
        .await
        .map_err(Error::wrap)?;
    farewell(
        &mut conn,
        lang,
        logout_location(&registered, uri, state),
        StatusCode::OK,
        "You have been signed out. Thank you.",
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_registered_uris_are_followed() {
        let registered = "https://app.example/bye|https://app.example/out?x=1";
        assert_eq!(
            logout_location(registered, "https://app.example/bye", ""),
            Some("https://app.example/bye".into())
        );
        assert_eq!(
            logout_location(registered, "https://app.example/out?x=1", "a b&c"),
            Some("https://app.example/out?x=1&state=a%20b%26c".into())
        );
        assert_eq!(
            logout_location(registered, "https://app.example/by", "s"),
            None
        );
        assert_eq!(logout_location(registered, "", "s"), None);
    }
}
