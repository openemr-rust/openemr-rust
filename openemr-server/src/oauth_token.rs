//! The token endpoint (`AC4.114`–`AC4.121`, `AC4.129`–`AC4.135`): the
//! `authorization_code` grant, as OpenEMR's `oauthAuthorizeToken`,
//! `CustomAuthCodeGrant` and league/oauth2-server 8.5.5's `AuthCodeGrant`
//! answer it.

use std::fmt::Write as _;

use axa::AppContext;
use axa::error::Result;
use axum::body::Bytes;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use openemr_auth::login::Mode;
use openemr_db::login::{
    Client as LoginClient, attempt, global, php_int, settings as login_settings,
};
use openemr_db::mfa;
use openemr_db::oauth_clients::{self, Authorizing, TrustedUser};
use openemr_db::oauth_keys::OauthKeys;
use openemr_db::oauth_tokens::{self, NewAccessToken, UserAccount};
use openemr_db::site_keys::SiteKeys;
use serde_json::{Map, Value, json};
use sqlx::types::Uuid;
use sqlx::{Connection as _, PgConnection};

use crate::assertion::{self, Rejection};
use crate::auth::{Peer, client_of};
use crate::authorize::{Params, Refused, grant_allowed, php_empty, redirect_matches};
use crate::client_keys::{self, Fetched};
use crate::launch;
use crate::oauth::{Keys, Settings, constant_time_eq, refused, served};
use crate::oauth_consent::{Issued, code_digest, unix_now};
use crate::registration;
use openemr_core::oauth::server_scopes;
use openemr_core::scope::{Groups, Scope};

/// How long an access token lives (`AC4.77`).
pub const ACCESS_SECONDS: u64 = 3600;

/// The assertion type of `private_key_jwt` (`AC4.115`).
pub(crate) const JWT_BEARER: &str = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";

pub(crate) type Failure = Box<dyn std::error::Error + Send + Sync>;

/// `OPTIONS token`: 200, no body (`AC4.114`).
pub async fn options() -> StatusCode {
    StatusCode::OK
}

/// The answer to an unexpected failure (`AC4.114`).
pub(crate) fn server_error() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        [(header::CONTENT_TYPE, "application/json")],
        r#"{"error":"server_error","error_description":"An unexpected server error occurred processing the request."}"#,
    )
        .into_response()
}

/// `POST token` (`AC4.114`).
///
/// # Errors
///
/// A database failure before the grant is read.
pub async fn token(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    keys: Option<Extension<Keys>>,
    Peer(peer): Peer,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response> {
    let settings = match served(&ctx, &site).await? {
        Ok(settings) => settings,
        Err(refused) => return Ok(refused),
    };
    let params = Params::new(form_urlencoded::parse(&body).into_owned());
    let refuse = |refusal: &Refused| refused(refusal, &Params::default(), &headers);
    let Some(grant) = params.get("grant_type").filter(|g| !g.is_empty()) else {
        return Ok(refuse(&Refused::new(
            400,
            "invalid_request",
            "The grant_type parameter is required",
            None,
        )));
    };
    let enabled = match grant {
        "authorization_code" | "refresh_token" | "client_credentials" => true,
        "password" => settings.password_grant,
        _ => false,
    };
    if !enabled {
        return Ok(refuse(&Refused::new(
            400,
            "unsupported_grant_type",
            "The authorization grant type is not supported by the authorization server.",
            Some("Check that all required parameters have been provided".to_owned()),
        )));
    }
    let Some(Extension(keys)) = keys else {
        return Ok(server_error());
    };
    let signing = keys.get(&ctx).await?;
    // Before the connection is taken: the client's server may be slow. The
    // password grant reads no assertion.
    let fetched = if grant == "password" {
        None
    } else {
        let token_url = format!("{}/token", settings.base());
        match client_keys::needed(&ctx.db, &params, &token_url).await {
            Ok(fetched) => fetched,
            Err(error) => {
                tracing::error!(%error, "OAuth 2 token request failed");
                return Ok(server_error());
            }
        }
    };
    let mut conn = ctx.db.acquire().await?;
    let answered = match grant {
        "refresh_token" => {
            refresh(
                &mut conn,
                &signing,
                keys.site(),
                &settings,
                &params,
                &headers,
                fetched.as_ref(),
            )
            .await
        }
        "password" => {
            let client = client_of(peer, &headers);
            password(
                &mut conn,
                &signing,
                keys.site(),
                &settings,
                &params,
                &headers,
                &client,
            )
            .await
        }
        "client_credentials" => {
            system_grant(&mut conn, &signing, &settings, &params, fetched.as_ref()).await
        }
        _ => {
            exchange(
                &mut conn,
                &signing,
                keys.site(),
                &settings,
                &params,
                &headers,
                fetched.as_ref(),
            )
            .await
        }
    };
    match answered {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(refusal)) => Ok(refuse(&refusal)),
        Err(error) => {
            tracing::error!(%error, "OAuth 2 token request failed");
            Ok(server_error())
        }
    }
}

/// `client_id` and `client_secret` from the body, else HTTP Basic
/// (league's `getClientCredentials`).
fn client_credentials(
    params: &Params,
    headers: &HeaderMap,
) -> std::result::Result<(String, Option<String>), Refused> {
    let basic = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Basic "))
        .and_then(|v| STANDARD.decode(v).ok())
        .and_then(|v| String::from_utf8(v).ok())
        .and_then(|v| v.split_once(':').map(|(a, b)| (a.to_owned(), b.to_owned())));
    let (basic_id, basic_secret) = basic.unzip();
    let id = if params.has("client_id") {
        params.get("client_id").map(str::to_owned)
    } else {
        basic_id
    }
    .ok_or_else(|| Refused::invalid_request("client_id", None))?;
    let secret = if params.has("client_secret") {
        Some(
            params
                .get("client_secret")
                .ok_or_else(|| Refused::invalid_request("client_secret", None))?
                .to_owned(),
        )
    } else {
        basic_secret
    };
    Ok((id, secret))
}

/// Whether a `client_id` sent with an assertion is not the client the
/// assertion names (RFC 7521 section 4.2; `AC4.115`).
fn names_another(params: &Params, id: &str) -> bool {
    params
        .get("client_id")
        .is_some_and(|sent| !sent.is_empty() && sent != id)
}

/// The client, authenticated for `grant` (`AC4.115`, `AC4.116`): by
/// assertion when one is sent, else by secret. For a code, only a
/// confidential client's credentials are checked, as league does; for a
/// refresh token, an assertion and a `redirect_uri` are checked whatever
/// the client (`CustomRefreshTokenGrant::validateClient`).
async fn authenticated(
    conn: &mut PgConnection,
    site: &SiteKeys,
    params: &Params,
    headers: &HeaderMap,
    token_url: &str,
    (grant, fetched): (&str, Option<&Fetched>),
) -> std::result::Result<std::result::Result<String, Refused>, Failure> {
    let assertion = params.get("client_assertion").filter(|a| {
        // The password grant reads no assertion (league's own
        // getClientCredentials).
        grant != "password"
            && !a.is_empty()
            && params.get("client_assertion_type") == Some(JWT_BEARER)
    });
    let (id, secret, parsed) = if let Some(jwt) = assertion {
        let Some(parsed) = assertion::parse(jwt) else {
            return Ok(Err(Refused::invalid_client()));
        };
        let Some(id) = parsed.subject().map(str::to_owned) else {
            return Ok(Err(Refused::invalid_client()));
        };
        if names_another(params, &id) {
            return Ok(Err(Refused::invalid_client()));
        }
        (id, None, Some(parsed))
    } else {
        match client_credentials(params, headers) {
            Ok((id, secret)) => (id, secret, None),
            Err(refusal) => return Ok(Err(refusal)),
        }
    };
    let Some(client) = oauth_clients::authorizing(conn, &id).await? else {
        return Ok(Err(Refused::invalid_client()));
    };
    let confidential = client.is_confidential == 1;
    let every_client = grant != "authorization_code";
    if confidential || every_client {
        let checked = match &parsed {
            Some(parsed) if confidential || every_client => {
                by_assertion(conn, &client, parsed, token_url, fetched).await?
            }
            None if confidential => by_secret(conn, site, &client, secret).await?,
            _ => Ok(()),
        };
        if let Err(refusal) = checked {
            return Ok(Err(refusal));
        }
        if params.has("redirect_uri") {
            let registered = split(client.redirect_uri.as_deref());
            match params.get("redirect_uri") {
                None => return Ok(Err(Refused::invalid_request("redirect_uri", None))),
                Some(uri) if !redirect_matches(uri, &registered) => {
                    return Ok(Err(Refused::invalid_client()));
                }
                Some(_) => {}
            }
        }
    }
    if client.is_enabled != 1 {
        return Ok(Err(Refused::invalid_client()));
    }
    if !grant_allowed(&split(client.grant_types.as_deref()), grant) {
        return Ok(Err(Refused::unauthorized_client(grant, None)));
    }
    Ok(Ok(client.client_id))
}

/// By secret (`AC4.116`).
pub(crate) async fn by_secret(
    conn: &mut PgConnection,
    site: &SiteKeys,
    client: &Authorizing,
    secret: Option<String>,
) -> std::result::Result<std::result::Result<(), Refused>, Failure> {
    let Some(sent) = secret.filter(|s| !s.is_empty()) else {
        return Ok(Err(Refused::invalid_client()));
    };
    let Some(stored) = client.client_secret.as_deref() else {
        return Ok(Err(Refused::invalid_client()));
    };
    let Ok(stored) = site.decrypt_from_database(conn, stored).await else {
        return Ok(Err(Refused::invalid_client()));
    };
    Ok(if constant_time_eq(&stored, sent.as_bytes()) {
        Ok(())
    } else {
        Err(Refused::invalid_client())
    })
}

/// By assertion (`AC4.117`, `AC4.118`;
/// `JWTClientAuthenticationService::validateJWTClientAssertion`).
pub(crate) async fn by_assertion(
    conn: &mut PgConnection,
    client: &Authorizing,
    parsed: &assertion::Assertion,
    token_url: &str,
    fetched: Option<&Fetched>,
) -> std::result::Result<std::result::Result<(), Refused>, Failure> {
    if client.is_enabled != 1 {
        return Ok(Err(Refused::invalid_client()));
    }
    let jwks_uri = client.jwks_uri.as_deref().unwrap_or_default();
    let jwks = client.jwks.as_deref().unwrap_or_default();
    #[allow(clippy::cast_precision_loss, reason = "seconds since the epoch")]
    let now = unix_now() as f64;
    // The claims first: an assertion refused for them had no key set fetched.
    let claims = if jwks_uri.is_empty() && jwks.is_empty() {
        Err(Rejection::Client)
    } else {
        parsed.claims_hold(&client.client_id, token_url, now)
    };
    let text = if jwks_uri.is_empty() {
        Some(jwks)
    } else {
        fetched
            .filter(|f| f.uri == jwks_uri)
            .map(|f| f.text.as_ref())
    };
    let failed = || Refused::new(400, "invalid_client", "Client authentication failed", None);
    let accepted = claims
        .and_then(|()| assertion::key_set(text.ok_or(Rejection::Client)?))
        .and_then(|keys| assertion::check(parsed, &client.client_id, token_url, &keys, now));
    let accepted = match accepted {
        Ok(accepted) => accepted,
        Err(Rejection::Client) => return Ok(Err(Refused::invalid_client())),
        Err(Rejection::Request(hint)) => {
            return Ok(Err(Refused::invalid_request(
                "client_assertion",
                Some(hint),
            )));
        }
        Err(Rejection::Failed) => return Ok(Err(failed())),
    };
    match oauth_tokens::use_jti(conn, &accepted.jti, &client.client_id, accepted.exp).await {
        Ok(true) => Ok(Ok(())),
        Ok(false) => {
            tracing::error!(client_id = %client.client_id, "Attempted duplicate usage of JWT token. This could be a replay attack");
            Ok(Err(failed()))
        }
        Err(error) => {
            tracing::error!(%error, "Failed to save JWT history");
            Ok(Err(Refused::new(
                500,
                "server_error",
                "The authorization server encountered an unexpected condition which prevented it from fulfilling the request.",
                Some("Server error occurred while processing JWT".to_owned()),
            )))
        }
    }
}

fn split(value: Option<&str>) -> Vec<String> {
    match value {
        None | Some("") => Vec::new(),
        Some(text) => text.split('|').map(str::to_owned).collect(),
    }
}

/// The code's checks, after the client's (`AC4.120`; league's
/// `validateAuthorizationCode` and `validateCodeChallenge`).
async fn code_checks(
    conn: &mut PgConnection,
    issued: &Issued,
    digest: &str,
    client_id: &str,
    params: &Params,
) -> std::result::Result<Option<Refused>, Failure> {
    if unix_now() > issued.expires_at {
        return Ok(Some(Refused::invalid_request(
            "code",
            Some("Authorization code has expired"),
        )));
    }
    if !oauth_tokens::redeem_code(conn, digest, &issued.client_id).await? {
        return Ok(Some(Refused::invalid_request(
            "code",
            Some("Authorization code has been revoked"),
        )));
    }
    if issued.client_id != client_id {
        return Ok(Some(Refused::invalid_request(
            "code",
            Some("Authorization code was not issued to this client"),
        )));
    }
    let sent = params.get("redirect_uri");
    if issued.redirect_uri.is_some() && !params.has("redirect_uri") {
        return Ok(Some(Refused::invalid_request("redirect_uri", None)));
    }
    if issued.redirect_uri.as_deref() != sent {
        return Ok(Some(Refused::invalid_request(
            "redirect_uri",
            Some("Invalid redirect URI"),
        )));
    }
    Ok(pkce(issued.code_challenge.as_deref(), params))
}

/// The PKCE check (`AC4.97`, `AC4.120`).
fn pkce(challenge: Option<&str>, params: &Params) -> Option<Refused> {
    let Some(challenge) = challenge.filter(|c| !c.is_empty()) else {
        return params.has("code_verifier").then(|| {
            Refused::invalid_request(
                "code_challenge",
                Some("code_verifier received when no code_challenge is present"),
            )
        });
    };
    let Some(verifier) = params.get("code_verifier") else {
        return Some(Refused::invalid_request("code_verifier", None));
    };
    let shaped = (43..=128).contains(&verifier.len())
        && verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'));
    if !shaped {
        return Some(Refused::invalid_request(
            "code_verifier",
            Some("Code Verifier must follow the specifications of RFC-7636."),
        ));
    }
    if !constant_time_eq(s256(verifier).as_bytes(), challenge.as_bytes()) {
        return Some(Refused::invalid_grant("Failed to verify `code_verifier`."));
    }
    None
}

/// The S256 transform of a verifier (RFC 7636 §4.2).
#[must_use]
pub fn s256(verifier: &str) -> String {
    use sha2::Digest as _;
    URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()))
}

/// The `authorization_code` grant: the code's record, the client, the
/// code, then the tokens (`AC4.120`, `AC4.121`).
async fn exchange(
    conn: &mut PgConnection,
    keys: &OauthKeys,
    site: &SiteKeys,
    settings: &Settings,
    params: &Params,
    headers: &HeaderMap,
    fetched: Option<&Fetched>,
) -> std::result::Result<std::result::Result<Response, Refused>, Failure> {
    let bad_request = || Refused::new(400, "invalid_request", "Bad request", None);
    let Some(digest) = params
        .get("code")
        .filter(|c| !c.is_empty())
        .map(code_digest)
    else {
        return Ok(Err(bad_request()));
    };
    let Some(issued) = oauth_tokens::trusted_by_code(conn, &digest)
        .await?
        .and_then(|cache| serde_json::from_str::<Issued>(&cache).ok())
    else {
        return Ok(Err(bad_request()));
    };
    let token_url = format!("{}/token", settings.base());
    let client_id = match authenticated(
        conn,
        site,
        params,
        headers,
        &token_url,
        ("authorization_code", fetched),
    )
    .await?
    {
        Ok(id) => id,
        Err(refusal) => return Ok(Err(refusal)),
    };
    if let Some(refusal) = code_checks(conn, &issued, &digest, &client_id, params).await? {
        return Ok(Err(refusal));
    }
    let issued = finalized(conn, issued, "authorization_code").await?;
    let context = match token_context(conn, site, settings, &issued).await? {
        Ok(context) => context,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let answer = mint(conn, keys, settings, &issued, &context).await?;
    oauth_tokens::forget_old_redemptions(conn).await?;
    Ok(Ok(answer))
}

/// league's `invalidRefreshToken`.
fn invalid_refresh_token(hint: &str) -> Refused {
    Refused::new(
        400,
        "invalid_grant",
        "The refresh token is invalid.",
        Some(hint.to_owned()),
    )
}

/// The scopes a refresh asks for, each known and among the `old` ones, which
/// it asks for when it names none (`AC4.127`).
fn refreshed_scopes(
    params: &Params,
    settings: &Settings,
    old: &[String],
) -> std::result::Result<Vec<String>, Refused> {
    let asked = params
        .get("scope")
        .map_or_else(|| old.join(" "), str::to_owned);
    let known = Groups::new(
        server_scopes(settings.system_scopes)
            .iter()
            .map(String::as_str),
    );
    let mut scopes = Vec::new();
    for scope in asked.split(' ').filter(|s| !s.is_empty()) {
        // `nonce` is the scope AC4.159 adds, kept as the token holds it.
        let usable = (scope == "nonce" || Scope::parse(scope).is_ok_and(|p| known.grants(&p)))
            && old.iter().any(|o| o == scope);
        if !usable {
            let refusal = registration::Refusal::invalid_scope(scope);
            return Err(Refused::new(
                400,
                refusal.code,
                &refusal.message,
                refusal.hint,
            ));
        }
        if !scopes.iter().any(|s| s == scope) {
            scopes.push(scope.to_owned());
        }
    }
    Ok(scopes)
}

/// The `refresh_token` grant (`AC4.127`, `AC4.128`): the client, the old
/// refresh token, the scopes, then the old tokens revoked and new ones
/// issued with the old context.
async fn refresh(
    conn: &mut PgConnection,
    keys: &OauthKeys,
    site: &SiteKeys,
    settings: &Settings,
    params: &Params,
    headers: &HeaderMap,
    fetched: Option<&Fetched>,
) -> std::result::Result<std::result::Result<Response, Refused>, Failure> {
    let token_url = format!("{}/token", settings.base());
    let client_id = match authenticated(
        conn,
        site,
        params,
        headers,
        &token_url,
        ("refresh_token", fetched),
    )
    .await?
    {
        Ok(id) => id,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let Some(presented) = params.get("refresh_token") else {
        return Ok(Err(Refused::invalid_request("refresh_token", None)));
    };
    let digest = code_digest(presented);
    let found = match presented.rsplit_once('.') {
        Some((_, jti)) => match oauth_tokens::refresh_token(conn, &digest).await? {
            Some(stored) => oauth_tokens::access_token(conn, jti)
                .await?
                .map(|access| (stored, access, jti.to_owned())),
            None => None,
        },
        None => None,
    };
    let Some((stored, access, old_jti)) = found else {
        return Ok(Err(invalid_refresh_token(
            "Cannot decrypt the refresh token",
        )));
    };
    if stored.client_id.as_deref() != Some(client_id.as_str())
        || access.client_id != stored.client_id
    {
        return Ok(Err(invalid_refresh_token("Token is not linked to client")));
    }
    if stored.expired {
        return Ok(Err(invalid_refresh_token("Token has expired")));
    }
    if stored.revoked {
        return Ok(Err(invalid_refresh_token("Token has been revoked")));
    }
    let old: Vec<String> = access
        .scope
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let scopes = match refreshed_scopes(params, settings, &old) {
        Ok(scopes) => scopes,
        Err(refusal) => return Ok(Err(refusal)),
    };
    // The registration may have been narrowed since (`AC4.127`).
    let (nonces, scopes): (Vec<_>, Vec<_>) = scopes.into_iter().partition(|s| s == "nonce");
    let nonce = !nonces.is_empty();
    let scopes = narrowed(conn, &client_id, &scopes, "refresh_token", nonce).await?;
    // The old tokens go only as the new ones come (`AC4.128`).
    let mut tx = conn.begin().await?;
    oauth_tokens::revoke_access_token(&mut tx, &old_jti).await?;
    if !oauth_tokens::revoke_refresh_token(&mut tx, &digest).await? {
        return Ok(Err(invalid_refresh_token("Token has been revoked")));
    }
    let issued = Issued {
        client_id,
        redirect_uri: None,
        refresh: scopes.iter().any(|s| s == "offline_access"),
        scopes,
        user_uuid: stored.user_id.unwrap_or_default(),
        code_challenge: None,
        nonce: None,
        launch: None,
        expires_at: 0,
        patient: None,
    };
    let existing = access
        .context
        .and_then(|c| serde_json::from_str::<Map<String, Value>>(&c).ok())
        .unwrap_or_default();
    let context = launch::refreshed_context(&existing, &issued.scopes, &style_url(settings));
    let answer = mint(&mut tx, keys, settings, &issued, &context).await?;
    tx.commit().await?;
    Ok(Ok(answer))
}

/// The password grant's user: a staff account by the sign-in rules
/// (`AC4.122`–`AC4.125`), its id; or the refusal.
async fn password_user(
    conn: &mut PgConnection,
    site: &SiteKeys,
    params: &Params,
    client: &LoginClient,
) -> std::result::Result<std::result::Result<i64, Refused>, Failure> {
    for name in ["username", "password", "user_role"] {
        if params.get(name).is_none() {
            return Ok(Err(Refused::invalid_request(name, None)));
        }
    }
    let (username, secret, role) = (
        params.get("username").unwrap_or_default(),
        params.get("password").unwrap_or_default(),
        params.get("user_role").unwrap_or_default(),
    );
    if role == "patient" && params.get("email").is_none() {
        return Ok(Err(Refused::invalid_request("email", None)));
    }
    let failed = || Refused::invalid_grant("Failed Authentication");
    let allowed = php_int(&global(conn, "oauth_password_grant", "0").await?);
    // AC4.125: patients wait for the portal's credentials (PT12).
    if role != "users"
        || !(allowed == 1 || allowed == 3)
        || php_empty(Some(username))
        || php_empty(Some(secret))
    {
        return Ok(Err(failed()));
    }
    let login = login_settings(conn).await?;
    let outcome = attempt(conn, Mode::Api, username, secret, client, &login).await?;
    if outcome.failure.is_some() || outcome.group.is_none() {
        return Ok(Err(failed()));
    }
    let Some(account) = mfa::account(conn, username).await? else {
        return Ok(Err(failed()));
    };
    let methods = mfa::methods(conn, account.id).await?;
    let token = params.get("mfa_token");
    let shaped = token.is_some_and(|t| t.len() == 6 && t.bytes().all(|b| b.is_ascii_digit()));
    if methods.is_empty() {
        if token.is_some() {
            return Ok(Err(Refused::new(
                403,
                "mfa_not_supported",
                "MFA not supported.",
                None,
            )));
        }
        return Ok(Ok(account.id));
    }
    if !methods.iter().any(|m| m == "TOTP") {
        return Ok(Err(Refused::new(
            403,
            "mfa_not_supported",
            "MFA required but not supported for this user via password grant.",
            None,
        )));
    }
    let Some(token) = token.filter(|_| shaped) else {
        if token.is_some() {
            mfa::record_failure(conn, Some(username), &client.remote_addr, &login.limits).await?;
        }
        return Ok(Err(Refused::new(
            401,
            "mfa_token_required",
            "MFA token required.",
            None,
        )));
    };
    if !mfa::check_totp(
        conn,
        site,
        account.id,
        token,
        client,
        &login.limits,
        unix_now(),
    )
    .await?
    {
        return Ok(Err(Refused::new(
            401,
            "mfa_token_invalid",
            mfa::INVALID_CODE,
            None,
        )));
    }
    mfa::reset_counters(conn, username, client, &login.limits).await?;
    Ok(Ok(account.id))
}

/// The password grant (`AC4.122`–`AC4.126`): the client, the scopes,
/// the user, then the tokens and the trusted user.
async fn password(
    conn: &mut PgConnection,
    keys: &OauthKeys,
    site: &SiteKeys,
    settings: &Settings,
    params: &Params,
    headers: &HeaderMap,
    client: &LoginClient,
) -> std::result::Result<std::result::Result<Response, Refused>, Failure> {
    let token_url = format!("{}/token", settings.base());
    let client_id =
        match authenticated(conn, site, params, headers, &token_url, ("password", None)).await? {
            Ok(id) => id,
            Err(refusal) => return Ok(Err(refusal)),
        };
    let scopes = match requested_scopes(params, settings) {
        Ok(scopes) => scopes,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let user_id = match password_user(conn, site, params, client).await? {
        Ok(id) => id,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let user_uuid = openemr_db::password::user_uuid(conn, user_id)
        .await?
        .to_string();
    let scopes = narrowed(conn, &client_id, &scopes, "password", false).await?;
    let issued = Issued {
        client_id: client_id.clone(),
        redirect_uri: None,
        refresh: scopes.iter().any(|s| s == "offline_access"),
        scopes,
        user_uuid: user_uuid.clone(),
        code_challenge: None,
        nonce: None,
        launch: None,
        expires_at: 0,
        patient: None,
    };
    let minted = minted(conn, keys, settings, &issued, &Map::new(), ACCESS_SECONDS).await?;
    let code = minted
        .answer
        .get("id_token")
        .and_then(Value::as_str)
        .map_or_else(|| minted.jti.clone(), str::to_owned);
    let cache = json!({
        "pass_user_id": user_uuid,
        "pass_username": params.get("username"),
        "pass_user_role": params.get("user_role"),
        "pass_user_email": params.get("email"),
    })
    .to_string();
    oauth_clients::save_trusted_user(
        conn,
        &TrustedUser {
            client_id: &client_id,
            user_id: &user_uuid,
            scope: params.get("scope").unwrap_or_default(),
            persist_login: false,
            code: Some(&code),
            session_cache: &cache,
            grant_type: "password",
        },
    )
    .await?;
    Ok(Ok(respond(minted.answer)))
}

/// The scopes narrowed before tokens are issued (`AC4.159`,
/// `ScopeRepository::finalizeScopes`): those the client's registration
/// grants, without `user/` and `patient/` scopes for
/// `client_credentials`, and `nonce` when the request sent one.
#[must_use]
pub fn finalize(scopes: &[String], registered: &str, grant: &str, nonce: bool) -> Vec<String> {
    let groups = Groups::new(registered.split(' ').filter(|s| !s.is_empty()));
    let mut kept: Vec<String> = openemr_core::consent::filter_to_registration(scopes, &groups)
        .into_iter()
        .filter(|s| {
            grant != "client_credentials" || !(s.starts_with("user/") || s.starts_with("patient/"))
        })
        .collect();
    if nonce {
        kept.push("nonce".to_owned());
    }
    kept
}

/// [`finalize`] with the client's registration as stored now.
async fn narrowed(
    conn: &mut PgConnection,
    client_id: &str,
    scopes: &[String],
    grant: &str,
    nonce: bool,
) -> std::result::Result<Vec<String>, Failure> {
    let registered = oauth_clients::scope_and_enabled(conn, client_id)
        .await?
        .map_or_else(String::new, |(scope, _)| scope);
    Ok(finalize(scopes, &registered, grant, nonce))
}

/// The code's grant, its scopes narrowed.
async fn finalized(
    conn: &mut PgConnection,
    mut issued: Issued,
    grant: &str,
) -> std::result::Result<Issued, Failure> {
    let asked = std::mem::take(&mut issued.scopes);
    issued.scopes = narrowed(
        conn,
        &issued.client_id,
        &asked,
        grant,
        issued.nonce.is_some(),
    )
    .await?;
    issued.refresh = issued.scopes.iter().any(|s| s == "offline_access");
    Ok(issued)
}

/// How long a client credentials token lives (`AC4.77`).
pub const SYSTEM_ACCESS_SECONDS: u64 = 300;

/// The scopes of a request, each known (`AC4.158`), without repeats.
fn requested_scopes(
    params: &Params,
    settings: &Settings,
) -> std::result::Result<Vec<String>, Refused> {
    let known = Groups::new(
        server_scopes(settings.system_scopes)
            .iter()
            .map(String::as_str),
    );
    let mut scopes: Vec<String> = Vec::new();
    for scope in params
        .get("scope")
        .unwrap_or_default()
        .split(' ')
        .filter(|s| !s.is_empty())
    {
        if !Scope::parse(scope).is_ok_and(|p| known.grants(&p)) {
            let refusal = registration::Refusal::invalid_scope(scope);
            return Err(Refused::new(
                400,
                refusal.code,
                &refusal.message,
                refusal.hint,
            ));
        }
        if !scopes.iter().any(|s| s == scope) {
            scopes.push(scope.to_owned());
        }
    }
    Ok(scopes)
}

/// The client of a client credentials request, which MUST authenticate by
/// assertion (`AC4.119`; `CustomClientCredentialsGrant::validateClient`).
async fn system_client(
    conn: &mut PgConnection,
    params: &Params,
    token_url: &str,
    fetched: Option<&Fetched>,
) -> std::result::Result<std::result::Result<String, Refused>, Failure> {
    let Some(jwt) = params
        .get("client_assertion")
        .filter(|a| !a.is_empty() && params.get("client_assertion_type") == Some(JWT_BEARER))
    else {
        return Ok(Err(Refused::invalid_request(
            "client_assertion_type",
            Some("assertion type is not supported"),
        )));
    };
    let Some(parsed) = assertion::parse(jwt) else {
        return Ok(Err(Refused::invalid_client()));
    };
    let Some(id) = parsed.subject() else {
        return Ok(Err(Refused::invalid_client()));
    };
    if names_another(params, id) {
        return Ok(Err(Refused::invalid_client()));
    }
    let Some(client) = oauth_clients::authorizing(conn, id).await? else {
        return Ok(Err(Refused::invalid_client()));
    };
    if client.is_confidential != 1 || client.is_enabled != 1 {
        return Ok(Err(Refused::invalid_client()));
    }
    if let Err(refusal) = by_assertion(conn, &client, &parsed, token_url, fetched).await? {
        return Ok(Err(refusal));
    }
    if params.has("redirect_uri") {
        match params.get("redirect_uri") {
            None => return Ok(Err(Refused::invalid_request("redirect_uri", None))),
            Some(uri) if !redirect_matches(uri, &split(client.redirect_uri.as_deref())) => {
                return Ok(Err(Refused::invalid_client()));
            }
            Some(_) => {}
        }
    }
    if !grant_allowed(&split(client.grant_types.as_deref()), "client_credentials") {
        return Ok(Err(Refused::unauthorized_client(
            "client_credentials",
            None,
        )));
    }
    Ok(Ok(client.client_id))
}

/// The client credentials grant (`AC4.119`, `AC4.130`): tokens for
/// OpenEMR's system user, five minutes, no refresh token.
async fn system_grant(
    conn: &mut PgConnection,
    keys: &OauthKeys,
    settings: &Settings,
    params: &Params,
    fetched: Option<&Fetched>,
) -> std::result::Result<std::result::Result<Response, Refused>, Failure> {
    let token_url = format!("{}/token", settings.base());
    let client_id = match system_client(conn, params, &token_url, fetched).await? {
        Ok(id) => id,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let scopes = match requested_scopes(params, settings) {
        Ok(scopes) => scopes,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let scopes = narrowed(conn, &client_id, &scopes, "client_credentials", false).await?;
    let Some(system) = oauth_tokens::system_user(conn).await? else {
        tracing::error!("SystemUser was missing. System is not setup properly");
        return Ok(Err(Refused::new(
            500,
            "server_error",
            "The authorization server encountered an unexpected condition which prevented it from fulfilling the request.",
            Some("Server was not properly setup".to_owned()),
        )));
    };
    let user_uuid = openemr_db::password::user_uuid(conn, system)
        .await?
        .to_string();
    let issued = Issued {
        client_id: client_id.clone(),
        redirect_uri: None,
        refresh: false,
        scopes,
        user_uuid: user_uuid.clone(),
        code_challenge: None,
        nonce: None,
        launch: None,
        expires_at: 0,
        patient: None,
    };
    let minted = minted(
        conn,
        keys,
        settings,
        &issued,
        &Map::new(),
        SYSTEM_ACCESS_SECONDS,
    )
    .await?;
    oauth_clients::save_trusted_user(
        conn,
        &TrustedUser {
            client_id: &client_id,
            user_id: &user_uuid,
            scope: &issued.scopes.join(" "),
            persist_login: false,
            code: None,
            session_cache: "[]",
            grant_type: "client_credentials",
        },
    )
    .await?;
    Ok(Ok(respond(minted.answer)))
}

/// The SMART style URL (`AC4.174`).
fn style_url(settings: &Settings) -> String {
    format!("{}{}", settings.base(), launch::STYLE_PATH)
}

/// The launch context of a code's tokens (`AC4.133`): the launch token is
/// read only for an EHR launch. Patients do not sign in here yet (`PT12`),
/// and no patient is selected yet for a standalone launch.
async fn token_context(
    conn: &mut PgConnection,
    site: &SiteKeys,
    settings: &Settings,
    issued: &Issued,
) -> std::result::Result<std::result::Result<Map<String, Value>, Refused>, Failure> {
    let has = |scope: &str| issued.scopes.iter().any(|s| s == scope);
    let token = match issued
        .launch
        .as_deref()
        .filter(|_| has("launch") && !has("launch/patient"))
    {
        Some(launch) => Some(
            crate::oauth::decrypt_launch(conn, site, launch)
                .await
                .and_then(|json| launch::read(&json).ok()),
        ),
        None => None,
    };
    let style = style_url(settings);
    let context = launch::context_for_scopes(
        &issued.scopes,
        issued.patient.as_deref(),
        &style,
        || match token {
            None => Ok(Map::new()),
            Some(None) => Err("Invalid launch parameter"),
            Some(Some(token)) => launch::ehr_context(&token, &style, None),
        },
    );
    Ok(context.map_err(|message| Refused::new(400, "invalid_launch_context", message, None)))
}

/// A compact JWT signed RS256 with the server's key.
fn signed(keys: &OauthKeys, claims: &Value) -> std::result::Result<String, Failure> {
    let header = URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"RS256"}"#);
    let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims)?);
    let input = format!("{header}.{payload}");
    let signature = URL_SAFE_NO_PAD.encode(keys.signer.sign_rs256(input.as_bytes()));
    Ok(format!("{input}.{signature}"))
}

/// A token id: 40 random bytes, hex (league's `generateUniqueIdentifier`).
fn token_id() -> std::result::Result<String, Failure> {
    let random = openemr_auth::oauth_keys::random_token(40)?;
    let bytes = URL_SAFE_NO_PAD.decode(random)?;
    Ok(bytes.iter().fold(String::with_capacity(80), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    }))
}

/// Issue the access token, and the refresh and ID tokens when granted
/// (`AC4.129`–`AC4.134`).
/// What was issued: the response's members and the access token's id.
struct Minted {
    answer: Map<String, Value>,
    jti: String,
}

/// The token response (`AC4.132`).
fn respond(answer: Map<String, Value>) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/json; charset=UTF-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::PRAGMA, "no-cache"),
        ],
        Value::Object(answer).to_string(),
    )
        .into_response()
}

/// [`minted`], answered.
async fn mint(
    conn: &mut PgConnection,
    keys: &OauthKeys,
    settings: &Settings,
    issued: &Issued,
    context: &Map<String, Value>,
) -> std::result::Result<Response, Failure> {
    Ok(respond(
        minted(conn, keys, settings, issued, context, ACCESS_SECONDS)
            .await?
            .answer,
    ))
}

async fn minted(
    conn: &mut PgConnection,
    keys: &OauthKeys,
    settings: &Settings,
    issued: &Issued,
    context: &Map<String, Value>,
    lifetime: u64,
) -> std::result::Result<Minted, Failure> {
    let now = unix_now();
    let exp = now + lifetime;
    let base = settings.base();
    let scope_json = serde_json::to_string(&issued.scopes)?;
    let context_json = launch::stored(context);
    let mut jti = token_id()?;
    let mut stored = false;
    for _ in 0..10 {
        let record = NewAccessToken {
            user_id: &issued.user_uuid,
            token_id: &jti,
            lifetime: i64::try_from(lifetime)?,
            client_id: &issued.client_id,
            scope: &scope_json,
            context: &context_json,
        };
        if oauth_tokens::insert_access_token(conn, &record).await? {
            stored = true;
            break;
        }
        jti = token_id()?;
    }
    if !stored {
        return Err("no unique access token id".into());
    }
    let access = signed(
        keys,
        &json!({
            "aud": issued.client_id,
            "jti": jti,
            "iat": now,
            "nbf": now,
            "exp": exp,
            "sub": issued.user_uuid,
            "scopes": issued.scopes,
            "iss": base,
        }),
    )?;
    let mut answer = context.clone();
    if issued.scopes.iter().any(|s| s == "openid") {
        answer.insert(
            "id_token".into(),
            Value::String(id_token(conn, keys, settings, issued, now, exp).await?),
        );
    }
    let shown: Vec<&str> = issued
        .scopes
        .iter()
        .map(String::as_str)
        .filter(|s| !s.starts_with("api:"))
        .collect();
    answer.insert("scope".into(), Value::String(shown.join(" ")));
    answer.insert("token_type".into(), Value::String("Bearer".into()));
    answer.insert("expires_in".into(), json!(lifetime));
    answer.insert("access_token".into(), Value::String(access));
    if issued.refresh {
        // The access token's id rides along, public as it is in the JWT,
        // to find the scopes and context at the next refresh (AC4.127).
        let refresh = format!("{}.{jti}", openemr_auth::oauth_keys::random_token(32)?);
        if !oauth_tokens::insert_refresh_token(
            conn,
            &issued.user_uuid,
            &code_digest(&refresh),
            &issued.client_id,
        )
        .await?
        {
            return Err("refresh token collision".into());
        }
        answer.insert("refresh_token".into(), Value::String(refresh));
    }
    Ok(Minted { answer, jti })
}

/// The claims each scope gives (`ClaimExtractor`, `ClaimRepository`;
/// `AC4.134`, `AC4.135`).
fn claims_of(scope: &str) -> &'static [&'static str] {
    match scope {
        "profile" => &[
            "name",
            "family_name",
            "given_name",
            "middle_name",
            "nickname",
            "preferred_username",
            "profile",
            "picture",
            "website",
            "gender",
            "birthdate",
            "zoneinfo",
            "locale",
            "updated_at",
        ],
        "email" => &["email"],
        "address" => &["address"],
        "phone" => &["phone_number"],
        "family_name" => &["family_name"],
        "given_name" => &["given_name"],
        "fhirUser" => &["fhirUser"],
        "locale" => &["locale"],
        "api:oemr" => &["api:oemr"],
        "api:fhir" => &["api:fhir"],
        "api:port" => &["api:port"],
        _ => &[],
    }
}

/// The user's claims (`UserEntity::getClaims`).
fn user_claims(account: Option<&UserAccount>, fhir_user: &str) -> Map<String, Value> {
    let text = |v: Option<&String>| v.map_or(Value::Null, |s| Value::String(s.clone()));
    let empty = || Value::String(String::new());
    let mut claims = Map::new();
    if let Some(a) = account {
        let part = |v: &Option<String>| v.clone().unwrap_or_default();
        claims.insert("name".into(), text(a.fullname.as_ref()));
        claims.insert("family_name".into(), text(a.lastname.as_ref()));
        claims.insert("given_name".into(), text(a.firstname.as_ref()));
        claims.insert("middle_name".into(), text(a.middlename.as_ref()));
        claims.insert(
            "preferred_username".into(),
            Value::String(part(&a.username)),
        );
        claims.insert("email".into(), text(a.email.as_ref()));
        claims.insert("phone_number".into(), text(a.phone.as_ref()));
        claims.insert(
            "address".into(),
            Value::String(format!(
                "{} {} {}",
                part(&a.street),
                part(&a.city),
                part(&a.state)
            )),
        );
        claims.insert("zip".into(), text(a.zip.as_ref()));
    } else {
        for name in [
            "name",
            "family_name",
            "given_name",
            "middle_name",
            "email",
            "phone_number",
            "zip",
        ] {
            claims.insert(name.into(), empty());
        }
        claims.insert("preferred_username".into(), Value::String("unknown".into()));
        claims.insert("address".into(), Value::String("  ".into()));
    }
    for name in [
        "nickname",
        "profile",
        "picture",
        "website",
        "gender",
        "birthdate",
        "zoneinfo",
        "updated_at",
    ] {
        claims.insert(name.into(), empty());
    }
    claims.insert("locale".into(), Value::String("US".into()));
    claims.insert("fhirUser".into(), Value::String(fhir_user.to_owned()));
    for name in ["api:fhir", "api:oemr", "api:port"] {
        claims.insert(name.into(), Value::Bool(true));
    }
    claims
}

/// The user's account and `fhirUser` (`FhirUserClaim::getFhirUser`):
/// `Practitioner` for a staff user with an NPI, else `Person`.
pub(crate) async fn fhir_user(
    conn: &mut PgConnection,
    settings: &Settings,
    user_uuid: &str,
) -> std::result::Result<(Option<UserAccount>, String), Failure> {
    let account = match Uuid::parse_str(user_uuid) {
        Ok(uuid) => oauth_tokens::user_account(conn, uuid).await?,
        Err(_) => None,
    };
    let resource = match &account {
        Some(a) if a.practitioner && a.username.as_deref() != Some("oe-system") => "Practitioner",
        _ => "Person",
    };
    let fhir_user = format!(
        "{}/apis/{}/fhir/{resource}/{user_uuid}",
        settings.site_address,
        crate::oauth::SITE,
    );
    Ok((account, fhir_user))
}

/// The ID token (`AC4.134`).
async fn id_token(
    conn: &mut PgConnection,
    keys: &OauthKeys,
    settings: &Settings,
    issued: &Issued,
    now: u64,
    exp: u64,
) -> std::result::Result<String, Failure> {
    let (account, fhir_user) = fhir_user(conn, settings, &issued.user_uuid).await?;
    let all = user_claims(account.as_ref(), &fhir_user);
    let mut claims = Map::new();
    claims.insert("aud".into(), Value::String(issued.client_id.clone()));
    claims.insert("iss".into(), Value::String(settings.base()));
    claims.insert("iat".into(), json!(now));
    claims.insert("exp".into(), json!(exp));
    claims.insert("sub".into(), Value::String(issued.user_uuid.clone()));
    if let Some(nonce) = &issued.nonce {
        claims.insert("nonce".into(), Value::String(nonce.clone()));
    }
    for scope in &issued.scopes {
        for name in claims_of(scope) {
            if let Some(value) = all.get(*name) {
                claims.insert((*name).to_owned(), value.clone());
            }
        }
    }
    signed(keys, &Value::Object(claims))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `AC4.159`: narrowed to the registration, then by the grant.
    #[test]
    fn scopes_are_narrowed_before_tokens_are_issued() {
        let asked: Vec<String> = [
            "openid",
            "patient/Patient.r",
            "patient/Patient.rs",
            "patient/Condition.rs",
            "user/Patient.rs",
            "system/Patient.rs",
        ]
        .map(str::to_owned)
        .to_vec();
        let registered = "openid patient/Patient.r user/Patient.rs system/Patient.rs";
        assert_eq!(
            finalize(&asked, registered, "authorization_code", false),
            [
                "openid",
                "patient/Patient.r",
                "user/Patient.rs",
                "system/Patient.rs"
            ]
        );
        assert_eq!(
            finalize(&asked, registered, "client_credentials", false),
            ["openid", "system/Patient.rs"]
        );
        assert_eq!(
            finalize(&asked[..1], registered, "authorization_code", true),
            ["openid", "nonce"]
        );
        let none: [&str; 0] = [];
        assert_eq!(finalize(&asked, "", "refresh_token", false), none);
    }

    #[test]
    fn s256_is_rfc_7636s() {
        assert_eq!(
            s256("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    fn params(pairs: &[(&str, &str)]) -> Params {
        Params::new(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
        )
    }

    #[test]
    fn pkce_checks_in_leagues_order() {
        let challenge = Some("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert!(
            pkce(
                challenge,
                &params(&[(
                    "code_verifier",
                    "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"
                )])
            )
            .is_none()
        );
        assert_eq!(
            pkce(challenge, &params(&[])).map(|r| r.hint),
            Some(Some("Check the `code_verifier` parameter".to_owned()))
        );
        assert_eq!(
            pkce(challenge, &params(&[("code_verifier", "short")])).map(|r| r.code),
            Some("invalid_request")
        );
        assert_eq!(
            pkce(challenge, &params(&[("code_verifier", &"a".repeat(43))])).map(|r| r.code),
            Some("invalid_grant")
        );
        assert!(pkce(None, &params(&[])).is_none());
        assert_eq!(
            pkce(None, &params(&[("code_verifier", "x")])).map(|r| r.code),
            Some("invalid_request")
        );
    }

    #[test]
    fn basic_credentials_yield_to_the_body() {
        let mut headers = HeaderMap::new();
        headers.insert(header::AUTHORIZATION, "Basic YTpi".parse().expect("header"));
        assert_eq!(
            client_credentials(&params(&[]), &headers).ok(),
            Some(("a".to_owned(), Some("b".to_owned())))
        );
        assert_eq!(
            client_credentials(&params(&[("client_id", "c")]), &headers).ok(),
            Some(("c".to_owned(), Some("b".to_owned())))
        );
        assert!(client_credentials(&params(&[]), &HeaderMap::new()).is_err());
    }
}
