//! Signing in and out (`AC4.41`–`AC4.46`): `/auth/login`, `/auth/logout`,
//! and `/auth/session`, over the login of `openemr_db::login` and a
//! session from `axa-web-session`.

use std::net::SocketAddr;
use std::time::Duration;

use axa::error::ErrorDetail;
use axa::routes::Routes;
use axa::{AppContext, Error, Result};
use axa_web_session::{Session, SessionOptions, SessionPgPool, SessionPgSessionStore};
use axum::Json;
use axum::extract::{ConnectInfo, Extension, FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use base64::Engine as _;
use openemr_auth::login::Mode;
use openemr_core::access::Wanted;
use openemr_db::login::{Client, attempt, global, php_int, settings};
use openemr_db::mfa::{self, Account};
use openemr_db::site_keys::SiteKeys;
use serde::{Deserialize, Serialize};

/// The signing key, base64, at least 64 bytes decoded (`AC4.42`).
pub const SIGNING_KEY_VAR: &str = "OPENEMR_SESSION_SIGNING_KEY";
/// The key that encrypts session data in the database, base64, at least
/// 64 bytes decoded, different from the signing key (`AC4.42`).
pub const DATABASE_KEY_VAR: &str = "OPENEMR_SESSION_DATABASE_KEY";
/// The session table (`20261205000800_sessions.sql`).
pub const SESSION_TABLE: &str = "sessions";
/// The session cookie.
pub const COOKIE_NAME: &str = "openemr_session";
/// The header carrying the session's form token on a sign-out (`AC4.45`).
pub const CSRF_HEADER: &str = "x-csrf-token";

/// The site directory (`OE_SITE_DIR`), whose
/// `documents/logs_and_misc/methods` holds the drive keys (`AC4.57`);
/// `sites/default` when unset.
pub const SITE_DIR_VAR: &str = "OPENEMR_SITE_DIR";

const HASH_KEY: &str = "openemr.auth_pass";
const TRACKER_KEY: &str = "openemr.session_database_uuid";
const ID_KEY: &str = "openemr.auth_user_id";
const USER_KEY: &str = "openemr.auth_user";
const GROUP_KEY: &str = "openemr.auth_group";
const LANG_KEY: &str = "openemr.language_choice";

/// Sessions: their options and their store.
#[derive(Clone)]
pub struct Sessions {
    /// How sessions behave.
    pub options: SessionOptions,
    /// Where they are kept.
    pub store: SessionPgSessionStore,
    /// The site's encryption keys, for second factors (`AC4.57`).
    pub site: SiteKeys,
}

/// Session options (`AC4.42`, `CP14.15`): signed and encrypted with the two
/// keys in a production-like environment, where both are required; unsigned
/// elsewhere unless both are given. Each key may come from `<NAME>` or from
/// the mounted file named by `<NAME>_FILE`. A session ends after
/// `idle_seconds` without a request (OpenEMR's `timeout` global).
///
/// # Errors
///
/// A message naming the variable, never its value or file path, when a key is
/// missing in production, set both directly and by file, unreadable, not
/// base64, too short, or the two are equal.
pub fn session_options_with_files(
    lookup: &impl Fn(&str) -> Option<String>,
    read_file: &impl Fn(&std::path::Path) -> std::io::Result<String>,
    production_like: bool,
    idle_seconds: u64,
) -> std::result::Result<SessionOptions, String> {
    let decode = |name: &str| -> std::result::Result<Option<Vec<u8>>, String> {
        crate::secret_from(name, lookup, read_file)?
            .map(|value| {
                base64::engine::general_purpose::STANDARD
                    .decode(value.trim())
                    .map_err(|_| format!("{name} is not base64"))
            })
            .transpose()
    };
    let signing = decode(SIGNING_KEY_VAR)?;
    let database = decode(DATABASE_KEY_VAR)?;
    let options = match (signing, database) {
        (Some(signing), Some(database)) => SessionOptions::production(&signing, &database)
            .map_err(|error| format!("{SIGNING_KEY_VAR}, {DATABASE_KEY_VAR}: {error}"))?,
        (None, None) if !production_like => SessionOptions::development(),
        _ => {
            return Err(format!(
                "set both {SIGNING_KEY_VAR} and {DATABASE_KEY_VAR} (base64, at least 64 bytes each, different)"
            ));
        }
    };
    Ok(options
        .cookie_name(COOKIE_NAME)
        .table_name(SESSION_TABLE)
        .create_table(false)
        .lifetime(Duration::from_secs(idle_seconds.max(1))))
}

/// Session options (`AC4.42`), reading `*_FILE` entries from the filesystem.
///
/// # Errors
///
/// As [`session_options_with_files`].
pub fn session_options(
    lookup: &impl Fn(&str) -> Option<String>,
    production_like: bool,
    idle_seconds: u64,
) -> std::result::Result<SessionOptions, String> {
    session_options_with_files(
        lookup,
        &|path| std::fs::read_to_string(path),
        production_like,
        idle_seconds,
    )
}

/// OpenEMR's idle timeout, the `timeout` global (default 7200 seconds).
///
/// # Errors
///
/// When the database cannot be read.
pub async fn idle_seconds(pool: &sqlx::PgPool) -> Result<u64> {
    let mut conn = pool.acquire().await?;
    let value = global(&mut conn, "timeout", "7200")
        .await
        .map_err(Error::wrap)?;
    Ok(u64::try_from(php_int(&value)).unwrap_or(0))
}

/// The routes, under the reserved prefix `/auth` (`OS1.8`).
#[must_use]
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/auth")
        .add("/login", post(login))
        .add("/logout", post(logout))
        .add("/session", get(current))
        .add("/acl/{section}/{value}", get(acl))
        .add("/password", post(change_password))
        .add("/mfa", post(second_factor))
        .add("/mfa/registrations", get(crate::mfa::list))
        .add("/mfa/registrations/delete", post(crate::mfa::delete))
        .add("/mfa/totp", post(crate::mfa::start_totp))
        .add("/mfa/totp/confirm", post(crate::mfa::confirm_totp))
        .add("/translations", get(translations))
        .add("/languages", get(languages))
}

/// The `lang` of `/auth/translations` and `/auth/languages`.
#[derive(Deserialize)]
pub struct LanguageQuery {
    /// The language; the session's when absent (`TR13.10`), then 1; 1 when
    /// not positive (`TR13.1`).
    pub lang: Option<i64>,
}

impl LanguageQuery {
    fn resolve(&self, session: &Session<SessionPgPool>) -> i32 {
        match self.lang {
            Some(lang) => openemr_db::translation::language_id(Some(lang)),
            None => session_language(session),
        }
    }
}

/// The sign-in page's languages (`TR13.8`, `TR13.9`), labelled in the
/// language asked for.
async fn languages(
    State(ctx): State<AppContext>,
    session: Session<SessionPgPool>,
    Query(query): Query<LanguageQuery>,
) -> Result<Json<openemr_db::translation::LoginLanguages>> {
    let mut conn = ctx.db.acquire().await?;
    Ok(Json(
        openemr_db::translation::login_languages(&mut conn, query.resolve(&session))
            .await
            .map_err(Error::wrap)?,
    ))
}

/// A language's translations (`TR13.6`), for the sign-in page as for a
/// signed-in user: they are no secret, as OpenEMR ships them.
async fn translations(
    State(ctx): State<AppContext>,
    session: Session<SessionPgPool>,
    Query(query): Query<LanguageQuery>,
) -> Result<Json<openemr_db::translation::Dictionary>> {
    let mut conn = ctx.db.acquire().await?;
    let lang_id = query.resolve(&session);
    Ok(Json(
        openemr_db::translation::dictionary(&mut conn, lang_id)
            .await
            .map_err(Error::wrap)?,
    ))
}

/// The sign-in request.
#[derive(Deserialize)]
pub struct Credentials {
    /// The username, compared byte for byte.
    pub username: String,
    /// The password.
    pub password: String,
    /// `languageChoice` (`TR13.10`): a language id, as a number or a
    /// string; absent, empty, or not one reads as 1.
    #[serde(default)]
    pub language: Option<serde_json::Value>,
}

impl Credentials {
    /// The language this sign-in names (`TR13.10`).
    #[must_use]
    pub fn language_id(&self) -> i32 {
        let text = match &self.language {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(serde_json::Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        openemr_db::translation::chosen_at_sign_in(Some(&text))
    }
}

/// Who is signed in, and the token a sign-out must carry.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Signed {
    /// `authUser`.
    pub username: String,
    /// `authProvider`: the user's `groups` name.
    pub group: String,
    /// The value for the [`CSRF_HEADER`] header.
    pub csrf_token: String,
    /// The password has expired and is in its grace time: ask the user to
    /// change it (`AC4.53`).
    #[serde(default)]
    pub password_expired: bool,
    /// The language chosen at sign-in (`TR13.10`).
    #[serde(default = "english")]
    pub lang_id: i32,
}

fn english() -> i32 {
    1
}

/// The session's language (`TR13.10`), 1 when none was chosen.
pub(crate) fn session_language(session: &Session<SessionPgPool>) -> i32 {
    openemr_db::translation::language_id(session.get::<i64>(LANG_KEY))
}

/// The peer address, when the server gave one.
pub struct Peer(pub(crate) Option<SocketAddr>);

impl<S: Send + Sync> FromRequestParts<S> for Peer {
    type Rejection = std::convert::Infallible;

    fn from_request_parts(
        parts: &mut Parts,
        _: &S,
    ) -> impl Future<Output = std::result::Result<Self, Self::Rejection>> + Send {
        let addr = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| *addr);
        std::future::ready(Ok(Self(addr)))
    }
}

fn refused() -> Error {
    // One answer for every refusal, as OpenEMR's login screen gives
    // (AC4.43): the reason is in the audit log, not the response.
    Error::CustomError(
        StatusCode::UNAUTHORIZED,
        ErrorDetail::new("invalid_credentials", "Invalid username or password"),
    )
}

async fn login(
    State(ctx): State<AppContext>,
    session: Session<SessionPgPool>,
    Peer(peer): Peer,
    headers: HeaderMap,
    Json(credentials): Json<Credentials>,
) -> Result<Json<LoginAnswer>> {
    let client = client_of(peer, &headers);
    // Set before the attempt, whatever its outcome, as OpenEMR does
    // (TR13.10).
    session.set(LANG_KEY, i64::from(credentials.language_id()));
    let mut tx = ctx.db.begin().await?;
    let settings = settings(&mut tx).await.map_err(Error::wrap)?;
    let outcome = attempt(
        &mut tx,
        Mode::Login,
        &credentials.username,
        &credentials.password,
        &client,
        &settings,
    )
    .await
    .map_err(Error::wrap)?;
    let account = if outcome.failure.is_none() {
        mfa::account(&mut tx, &credentials.username)
            .await
            .map_err(Error::wrap)?
    } else {
        None
    };
    let methods = match &account {
        Some(a) => mfa::methods(&mut tx, a.id).await.map_err(Error::wrap)?,
        None => Vec::new(),
    };
    let password_expired = if outcome.failure.is_none() {
        openemr_db::password::expiry_warning(&mut tx, &credentials.username, &settings)
            .await
            .map_err(Error::wrap)?
    } else {
        false
    };
    let tracker = if account.is_some() && methods.is_empty() {
        Some(
            openemr_db::session_tracker::start(&mut tx)
                .await
                .map_err(Error::wrap)?,
        )
    } else {
        None
    };
    // Committed whatever the outcome: it holds the counters and the audit
    // rows (AU5.4).
    tx.commit().await?;
    let (Some(group), Some(account)) =
        (outcome.group.filter(|_| outcome.failure.is_none()), account)
    else {
        return Err(refused());
    };
    if !methods.is_empty() {
        let u2f = if methods.iter().any(|m| m == "U2F") {
            Some(u2f_request(&ctx, &headers, account.id).await?)
        } else {
            None
        };
        return Ok(Json(LoginAnswer::Challenge(hold(
            &session,
            &Pending {
                username: credentials.username,
                group,
                user_id: account.id,
                password: account.password,
                challenge_id: uuid::Uuid::new_v4().simple().to_string(),
                held_at: unix_now(),
                password_expired,
                u2f,
            },
            methods,
        ))));
    }
    Ok(Json(LoginAnswer::Signed(sign_in(
        &session,
        credentials.username,
        group,
        &account,
        tracker.unwrap_or_default(),
        password_expired,
    ))))
}

fn sign_in(
    session: &Session<SessionPgPool>,
    username: String,
    group: String,
    account: &Account,
    tracker: sqlx::types::Uuid,
    password_expired: bool,
) -> Signed {
    axa_web_session::sign_in(session);
    session.set(USER_KEY, &username);
    session.set(GROUP_KEY, &group);
    // As OpenEMR's authUserID and authPass: checked on every request
    // (AC4.63).
    session.set(ID_KEY, account.id);
    session.set(HASH_KEY, &account.password);
    session.set(TRACKER_KEY, tracker);
    Signed {
        username,
        group,
        csrf_token: axa_web_session::csrf_token(session),
        password_expired,
        lang_id: session_language(session),
    }
}

/// What a correct password answers: signed in, or a second factor to give.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum LoginAnswer {
    /// Signed in.
    Signed(Signed),
    /// The password was right; now a second factor (`AC4.60`).
    Challenge(Challenge),
}

/// A second factor is wanted before the user is signed in (`AC4.60`).
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Challenge {
    /// Always true: tells this answer from [`Signed`].
    pub mfa_required: bool,
    /// Echo it back to `/auth/mfa`.
    pub challenge_id: String,
    /// The user's methods: `TOTP`, `U2F`.
    pub methods: Vec<String>,
    /// For `U2F`: what the browser asks the security key (AC4.67).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub u2f: Option<U2fRequest>,
}

/// The WebAuthn request for a user's U2F keys (`getU2fRequests`): the
/// browser calls `navigator.credentials.get` with `challenge`, the key
/// handles as allowed credentials, and the `appid` extension set to
/// `app_id`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct U2fRequest {
    /// 32 random bytes, base64url.
    pub challenge: String,
    /// OpenEMR's app id: `"https://"` and the request's `Host`.
    pub app_id: String,
    /// The registered credential ids, base64url.
    pub key_handles: Vec<String>,
}

/// A held sign-in (`PendingMfaLogin`): who, until the second factor.
#[derive(Debug, Serialize, Deserialize)]
struct Pending {
    username: String,
    group: String,
    user_id: i64,
    password: String,
    challenge_id: String,
    held_at: u64,
    password_expired: bool,
    /// The U2F request given out, when the user has keys.
    #[serde(default)]
    u2f: Option<U2fRequest>,
}

/// How long a held sign-in lasts (`PendingMfaLogin::TIMEOUT_SECONDS`).
pub const CHALLENGE_SECONDS: u64 = 300;

const PENDING_KEY: &str = "openemr.pending_mfa_login";

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Hold the sign-in: nobody is signed in until the second factor.
fn hold(session: &Session<SessionPgPool>, pending: &Pending, methods: Vec<String>) -> Challenge {
    let u2f = pending.u2f.clone();
    session.remove(USER_KEY);
    session.remove(GROUP_KEY);
    let challenge = Challenge {
        mfa_required: true,
        challenge_id: pending.challenge_id.clone(),
        methods,
        u2f,
    };
    // Sessions are stored only on opting in; a held sign-in must be, under
    // a fresh id. Signing in renews it again.
    session.set_store(true);
    session.set(PENDING_KEY, pending);
    session.renew();
    challenge
}

/// OpenEMR's app id for this request (`MfaUtils::getAppId`): always
/// `https://` and the `Host` header.
fn app_id(headers: &HeaderMap) -> String {
    let host = headers
        .get(axum::http::header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    format!("https://{host}")
}

/// The security key request for `user_id` (`AC4.67`).
pub(crate) async fn u2f_request(
    ctx: &AppContext,
    headers: &HeaderMap,
    user_id: i64,
) -> Result<U2fRequest> {
    let mut conn = ctx.db.acquire().await?;
    let key_handles = mfa::u2f_key_handles(&mut conn, user_id)
        .await
        .map_err(Error::wrap)?;
    let challenge =
        openemr_auth::u2f::new_challenge().map_err(|e| Error::string(&e.to_string()))?;
    Ok(U2fRequest {
        challenge: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(challenge),
        app_id: app_id(headers),
        key_handles,
    })
}

/// The answer to a [`Challenge`]: a TOTP code, or a security key's answer.
#[derive(Deserialize)]
pub struct MfaAnswer {
    /// The challenge's id.
    pub challenge_id: String,
    /// The TOTP code.
    #[serde(default)]
    pub code: String,
    /// The security key's answer (AC4.67).
    #[serde(default)]
    pub u2f: Option<openemr_auth::u2f::Assertion>,
}

/// OpenEMR's message on the MFA screen for a refused code.
pub const CODE_REFUSED: &str = "The code you entered was not valid";

async fn second_factor(
    State(ctx): State<AppContext>,
    Extension(keys): Extension<SiteKeys>,
    session: Session<SessionPgPool>,
    Peer(peer): Peer,
    headers: HeaderMap,
    Json(answer): Json<MfaAnswer>,
) -> Result<Json<Signed>> {
    let client = client_of(peer, &headers);
    let now = unix_now();
    let Some(pending) = session.get::<Pending>(PENDING_KEY) else {
        return Err(refused());
    };
    if now.saturating_sub(pending.held_at) > CHALLENGE_SECONDS {
        session.remove(PENDING_KEY);
        return Err(refused());
    }
    if !same(&pending.challenge_id, &answer.challenge_id) {
        return Err(refused());
    }
    if answer.u2f.is_none() && answer.code.trim().is_empty() {
        return Err(code_refused());
    }
    // Made before the transaction, which may need them (`AC4.61`). The check
    // itself says what fails.
    if let Err(error) = keys.make_missing(&ctx.db).await {
        tracing::error!(%error, "missing site keys were not made");
    }
    let mut tx = ctx.db.begin().await?;
    let settings = settings(&mut tx).await.map_err(Error::wrap)?;
    let held = Account {
        id: pending.user_id,
        password: pending.password.clone(),
    };
    let refusal = if let Some(assertion) = &answer.u2f {
        u2f_refusal(&mut tx, &pending, assertion, &client, &settings.limits).await?
    } else {
        let ok = mfa::check_totp(
            &mut tx,
            &keys,
            held.id,
            &answer.code,
            &client,
            &settings.limits,
            now,
        )
        .await
        .map_err(Error::wrap)?;
        (!ok).then(|| ("TOTP code incorrect".to_owned(), CODE_REFUSED.to_owned()))
    };
    if let Some((reason, shown)) = refusal {
        mfa::log_failure(&mut tx, &pending.username, &pending.group, &client, &reason)
            .await
            .map_err(Error::wrap)?;
        tx.commit().await?;
        return Err(Error::CustomError(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorDetail::new("mfa_refused", &shown),
        ));
    }
    mfa::accepted(&mut tx, &held, &pending.username, &client, &settings.limits)
        .await
        .map_err(Error::wrap)?;
    let valid = mfa::still_valid(&mut tx, &pending.username, &held)
        .await
        .map_err(Error::wrap)?;
    let tracker = if valid {
        openemr_db::session_tracker::start(&mut tx)
            .await
            .map_err(Error::wrap)?
    } else {
        sqlx::types::Uuid::nil()
    };
    if !valid {
        mfa::log_failure(
            &mut tx,
            &pending.username,
            &pending.group,
            &client,
            "account disabled or password changed while the challenge was open",
        )
        .await
        .map_err(Error::wrap)?;
    }
    tx.commit().await?;
    session.remove(PENDING_KEY);
    if !valid {
        return Err(refused());
    }
    Ok(Json(sign_in(
        &session,
        pending.username,
        pending.group,
        &held,
        tracker,
        pending.password_expired,
    )))
}

/// Why a security key's answer is refused, as `(logged, shown)`, or
/// `None` when it is accepted (AC4.67).
async fn u2f_refusal(
    conn: &mut sqlx::PgConnection,
    pending: &Pending,
    assertion: &openemr_auth::u2f::Assertion,
    client: &Client,
    limits: &openemr_auth::login::Limits,
) -> Result<Option<(String, String)>> {
    let Some(request) = &pending.u2f else {
        return Ok(Some((mfa::U2F_ERROR.to_owned(), mfa::U2F_ERROR.to_owned())));
    };
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(&request.challenge)
        .unwrap_or_default();
    let outcome = mfa::check_u2f(
        conn,
        pending.user_id,
        &request.app_id,
        &challenge,
        assertion,
        client,
        limits,
    )
    .await
    .map_err(Error::wrap)?;
    Ok(outcome
        .err()
        .map(|message| (message, mfa::U2F_ERROR.to_owned())))
}

/// Refuse with `403` unless the request carries the session's form token
/// in [`CSRF_HEADER`] (`AC4.45`).
///
/// # Errors
///
/// `403` without the token.
pub(crate) fn require_csrf(session: &Session<SessionPgPool>, headers: &HeaderMap) -> Result<()> {
    let token = headers
        .get(CSRF_HEADER)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if axa_web_session::csrf_verify(session, token) {
        Ok(())
    } else {
        Err(Error::CustomError(
            StatusCode::FORBIDDEN,
            ErrorDetail::new("csrf", "The form token is missing or wrong"),
        ))
    }
}

pub(crate) fn code_refused() -> Error {
    Error::CustomError(
        StatusCode::UNPROCESSABLE_ENTITY,
        ErrorDetail::new("mfa_refused", CODE_REFUSED),
    )
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

fn signed(session: &Session<SessionPgPool>) -> Option<Signed> {
    let username = session.get::<String>(USER_KEY)?;
    let group = session.get::<String>(GROUP_KEY)?;
    Some(Signed {
        username,
        group,
        csrf_token: axa_web_session::csrf_token(session),
        password_expired: false,
        lang_id: session_language(session),
    })
}

async fn current(
    State(ctx): State<AppContext>,
    session: Session<SessionPgPool>,
    _user: SignedIn,
) -> Result<Json<Signed>> {
    let mut signed =
        signed(&session).ok_or_else(|| Error::Unauthorized("no session".to_owned()))?;
    let mut conn = ctx.db.acquire().await?;
    let settings = settings(&mut conn).await.map_err(Error::wrap)?;
    signed.password_expired =
        openemr_db::password::expiry_warning(&mut conn, &signed.username, &settings)
            .await
            .map_err(Error::wrap)?;
    Ok(Json(signed))
}

async fn logout(
    State(ctx): State<AppContext>,
    session: Session<SessionPgPool>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    let token = headers
        .get(CSRF_HEADER)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if session.get::<String>(USER_KEY).is_none() {
        return Ok(StatusCode::NO_CONTENT);
    }
    if !axa_web_session::csrf_verify(&session, token) {
        return Err(Error::CustomError(
            StatusCode::FORBIDDEN,
            ErrorDetail::new("csrf", "The form token is missing or wrong"),
        ));
    }
    // As OpenEMR logs auth=logout (AC4.63).
    if let (Some(username), Some(group)) = (
        session.get::<String>(USER_KEY),
        session.get::<String>(GROUP_KEY),
    ) {
        let mut conn = ctx.db.acquire().await?;
        openemr_db::audit::new_event(&mut conn, "logout", &username, &group, true, "success")
            .await
            .map_err(Error::wrap)?;
    }
    axa_web_session::sign_out(&session);
    Ok(StatusCode::NO_CONTENT)
}

/// The session layer over `router`, with each request audited inside it
/// (`AU5.13`), and one session's requests in turn outside it (`AC4.191`).
pub fn layer(router: axum::Router, sessions: &Sessions, ctx: AppContext) -> axum::Router {
    router
        .layer(axum::middleware::from_fn_with_state(ctx, audit_request))
        .layer(axa_web_session::layer(
            sessions.store.clone(),
            &sessions.options,
        ))
        .layer(axum::middleware::from_fn_with_state(
            crate::turns::Turns::default(),
            crate::turns::in_turn,
        ))
        .layer(Extension(sessions.site.clone()))
}

/// `logHttpRequest` (`AU5.13`): before the request is served, as OpenEMR
/// logs from `globals.php`, with the session's user. The health probes
/// are not logged, as OpenEMR's set `$skipAuditLog`. A request whose
/// event cannot be written is refused, as OpenEMR's page stops when its
/// log write throws.
async fn audit_request(
    State(ctx): State<AppContext>,
    session: Session<SessionPgPool>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    let path = request.uri().path().to_owned();
    let method = request.method().as_str().to_owned();
    // An authorization server's query may hold a token (`AU5.22`).
    let query = request.uri().query().map(|query| {
        if path.starts_with("/oauth2/") && !query.is_empty() {
            "[REDACTED]".to_owned()
        } else {
            query.to_owned()
        }
    });
    if path == "/_health" || path.starts_with("/_health/") {
        return next.run(request).await;
    }
    let written = async {
        let mut conn = ctx.db.acquire().await?;
        let config = openemr_db::sql_audit::AuditConfig::load(&mut conn)
            .await
            .map_err(Error::wrap)?;
        let user = session.get::<String>(USER_KEY);
        let group = session.get::<String>(GROUP_KEY);
        openemr_db::sql_audit::http_request_event(
            &mut conn,
            &config,
            &openemr_db::sql_audit::HttpRequest {
                method: &method,
                path: &path,
                query: query.as_deref(),
                user: user.as_deref(),
                group: group.as_deref(),
                patient: None,
            },
        )
        .await
        .map_err(Error::wrap)?;
        Ok::<(), Error>(())
    }
    .await;
    match written {
        Ok(()) => next.run(request).await,
        Err(error) => error.into_response(),
    }
}

/// Make the store (`AC4.42`).
///
/// # Errors
///
/// When the options do not fit.
pub async fn store(
    pool: sqlx::PgPool,
    options: SessionOptions,
    site: SiteKeys,
) -> Result<Sessions> {
    let store = axa_web_session::postgres_store(pool, &options)
        .await
        .map_err(Error::wrap)?;
    Ok(Sessions {
        options,
        store,
        site,
    })
}

/// The signed-in user (`AC4.47`): a handler that takes one answers `401`
/// to anyone else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn {
    /// `authUser`.
    pub username: String,
    /// `authProvider`.
    pub group: String,
}

impl FromRequestParts<AppContext> for SignedIn {
    type Rejection = Error;

    /// `authCheckSession`: the session names a user who is still active,
    /// under the same name, with the password hash they signed in with;
    /// otherwise the session ends, logged as a forced logout (AC4.63).
    async fn from_request_parts(parts: &mut Parts, ctx: &AppContext) -> Result<Self> {
        let session = Session::<SessionPgPool>::from_request_parts(parts, ctx)
            .await
            .map_err(|_| Error::Unauthorized("no session layer".to_owned()))?;
        let (Some(username), Some(group)) = (
            session.get::<String>(USER_KEY),
            session.get::<String>(GROUP_KEY),
        ) else {
            return Err(Error::Unauthorized("not signed in".to_owned()));
        };
        let held = Account {
            id: session.get::<i64>(ID_KEY).unwrap_or(0),
            password: session.get::<String>(HASH_KEY).unwrap_or_default(),
        };
        let mut conn = ctx.db.acquire().await?;
        if !mfa::still_valid(&mut conn, &username, &held)
            .await
            .map_err(Error::wrap)?
        {
            let why = "authCheckSession() check failed, so force logout";
            return Err(force_logout(&mut conn, &session, &username, &group, why).await);
        }
        let timeout = php_int(
            &global(&mut conn, "timeout", "7200")
                .await
                .map_err(Error::wrap)?,
        );
        let tracker = session.get::<sqlx::types::Uuid>(TRACKER_KEY);
        let touch = !skips_timeout_reset(parts.uri.query());
        if openemr_db::session_tracker::expired(&mut conn, tracker, timeout, touch)
            .await
            .map_err(Error::wrap)?
        {
            return Err(force_logout(
                &mut conn,
                &session,
                &username,
                &group,
                "timeout, so force logout",
            )
            .await);
        }
        Ok(Self { username, group })
    }
}

/// Background polling may ask not to count as activity, as OpenEMR's
/// `skip_timeout_reset` does: present with a non-empty value.
fn skips_timeout_reset(query: Option<&str>) -> bool {
    query.is_some_and(|q| {
        q.split('&')
            .filter_map(|pair| pair.split_once('='))
            .any(|(key, value)| key == "skip_timeout_reset" && !value.is_empty())
    })
}

/// End the session, logged as a forced logout (AC4.63, AC4.64).
async fn force_logout(
    conn: &mut sqlx::PgConnection,
    session: &Session<SessionPgPool>,
    username: &str,
    group: &str,
    why: &str,
) -> Error {
    axa_web_session::sign_out(session);
    match openemr_db::audit::new_event(conn, "logout", username, group, false, why).await {
        Ok(_) => Error::Unauthorized("not signed in".to_owned()),
        Err(error) => Error::wrap(error),
    }
}

/// Refuse with `403` unless `user` passes OpenEMR's ACL check for
/// `section`/`value` and one of `wanted` (any return value when empty)
/// (`AC4.48`).
///
/// # Errors
///
/// `403` when refused; the database's error when it cannot be asked.
pub async fn permit(
    ctx: &AppContext,
    user: &SignedIn,
    section: &str,
    value: &str,
    wanted: &[&str],
) -> Result<()> {
    let mut conn = ctx.db.acquire().await?;
    let wanted = if wanted.is_empty() {
        Wanted::Any
    } else {
        Wanted::OneOf(wanted)
    };
    let allowed = openemr_db::access::check(&mut conn, &user.username, section, value, wanted)
        .await
        .map_err(Error::wrap)?;
    if allowed {
        Ok(())
    } else {
        Err(Error::CustomError(
            StatusCode::FORBIDDEN,
            ErrorDetail::new("forbidden", "You do not have permission to do this"),
        ))
    }
}

/// The return values asked for: `?return=write,addonly`.
#[derive(Deserialize)]
pub struct AclQuery {
    /// Comma-separated; absent means any.
    #[serde(rename = "return")]
    pub return_values: Option<String>,
}

/// The answer of `GET /auth/acl/{section}/{value}`.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AclAnswer {
    /// Whether the signed-in user passes.
    pub allowed: bool,
}

async fn acl(
    State(ctx): State<AppContext>,
    user: SignedIn,
    Path((section, value)): Path<(String, String)>,
    Query(query): Query<AclQuery>,
) -> Result<Json<AclAnswer>> {
    let wanted: Vec<&str> = query
        .return_values
        .as_deref()
        .map_or_else(Vec::new, |list| {
            list.split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .collect()
        });
    let allowed = match permit(&ctx, &user, &section, &value, &wanted).await {
        Ok(()) => true,
        Err(Error::CustomError(status, _)) if status == StatusCode::FORBIDDEN => false,
        Err(other) => return Err(other),
    };
    Ok(Json(AclAnswer { allowed }))
}

/// A request to change one's own password.
#[derive(Deserialize)]
pub struct PasswordChange {
    /// The current password.
    pub current_password: String,
    /// The new password.
    pub new_password: String,
}

pub(crate) fn client_of(peer: Option<SocketAddr>, headers: &HeaderMap) -> Client {
    Client {
        remote_addr: peer.map_or_else(String::new, |addr| addr.ip().to_string()),
        forwarded_for: headers
            .get("x-forwarded-for")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned),
    }
}

/// `POST /auth/password` (`AC4.54`): the signed-in user changes their own
/// password, with the session's token in [`CSRF_HEADER`].
async fn change_password(
    State(ctx): State<AppContext>,
    session: Session<SessionPgPool>,
    user: SignedIn,
    Peer(peer): Peer,
    headers: HeaderMap,
    Json(change): Json<PasswordChange>,
) -> Result<StatusCode> {
    let token = headers
        .get(CSRF_HEADER)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !axa_web_session::csrf_verify(&session, token) {
        return Err(Error::CustomError(
            StatusCode::FORBIDDEN,
            ErrorDetail::new("csrf", "The form token is missing or wrong"),
        ));
    }
    let client = client_of(peer, &headers);
    let mut tx = ctx.db.begin().await?;
    let settings = settings(&mut tx).await.map_err(Error::wrap)?;
    let outcome = openemr_db::password::change_own(
        &mut tx,
        &user.username,
        &user.group,
        &change.current_password,
        &change.new_password,
        &client,
        &settings,
    )
    .await
    .map_err(Error::wrap)?;
    let renewed = if outcome.is_ok() {
        mfa::account(&mut tx, &user.username)
            .await
            .map_err(Error::wrap)?
    } else {
        None
    };
    tx.commit().await?;
    // As OpenEMR sets authPass after the commit: this session stays valid.
    if let Some(account) = renewed {
        session.set(HASH_KEY, &account.password);
    }
    match outcome {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(refusal) => Err(Error::CustomError(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorDetail::new("password_refused", refusal.message()),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_keys_may_come_from_mounted_files_only_or_direct_only() {
        // AC4.42, CP14.15
        let k1 = base64::engine::general_purpose::STANDARD.encode([1_u8; 64]);
        let k2 = base64::engine::general_purpose::STANDARD.encode([2_u8; 64]);
        let ok = session_options_with_files(
            &|name| match name {
                "OPENEMR_SESSION_SIGNING_KEY_FILE" => Some("/run/secrets/sign".to_owned()),
                "OPENEMR_SESSION_DATABASE_KEY_FILE" => Some("/run/secrets/db".to_owned()),
                _ => None,
            },
            &|path| match path.to_str() {
                Some("/run/secrets/sign") => Ok(format!("{k1}\n")),
                Some("/run/secrets/db") => Ok(format!("{k2}\n")),
                _ => Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
            },
            true,
            7200,
        );
        assert!(ok.is_ok());

        let both = session_options_with_files(
            &|name| match name {
                "OPENEMR_SESSION_SIGNING_KEY" => Some(k1.clone()),
                "OPENEMR_SESSION_SIGNING_KEY_FILE" => Some("/run/secrets/sign".to_owned()),
                "OPENEMR_SESSION_DATABASE_KEY_FILE" => Some("/run/secrets/db".to_owned()),
                _ => None,
            },
            &|_| Ok(k2.clone()),
            true,
            7200,
        )
        .unwrap_err();
        assert!(both.contains(SIGNING_KEY_VAR), "{both}");
        assert!(!both.contains(&k1), "{both}");
        assert!(!both.contains("/run/secrets/sign"), "{both}");

        let unreadable = session_options_with_files(
            &|name| match name {
                "OPENEMR_SESSION_SIGNING_KEY_FILE" => Some("/run/secrets/missing".to_owned()),
                "OPENEMR_SESSION_DATABASE_KEY_FILE" => Some("/run/secrets/db".to_owned()),
                _ => None,
            },
            &|_| Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
            true,
            7200,
        )
        .unwrap_err();
        assert!(unreadable.contains("OPENEMR_SESSION_SIGNING_KEY_FILE"));
        assert!(!unreadable.contains("/run/secrets/missing"));
    }
}
