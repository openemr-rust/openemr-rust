//! The OAuth 2 login (`AC4.100`–`AC4.106`, `AC4.183`, `AC4.184`): the
//! front end's sign-in page posts here, as OpenEMR's
//! `oauth2-login.html.twig` posts to its controller (`W0.42`).

use axa::AppContext;
use axa::error::{Error, Result};
use axa_web_session::{Session, SessionPgPool};
use axum::body::Bytes;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use openemr_auth::login::Mode;
use openemr_auth::u2f::Assertion;
use openemr_db::login::{attempt, global, php_bool, settings};
use openemr_db::mfa;
use openemr_db::site_keys::SiteKeys;
use serde::{Deserialize, Serialize};

use crate::auth::{Peer, U2fRequest, client_of, u2f_request};
use crate::authorize::Held;
use crate::oauth::{HELD_KEY, served};

/// The session key of the user the held request is bound to (`AC4.104`).
pub const BOUND_KEY: &str = "openemr.oauth2_user";

/// The user a request is bound to, once every factor has passed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Bound {
    /// `users_secure.id`.
    pub user_id: i64,
    /// The username.
    pub username: String,
    /// The user's group.
    pub group: String,
    /// `persist_login` was ticked (for the consent step).
    pub persist_login: bool,
    /// `users_secure.password` when they signed in.
    #[serde(default)]
    pub password: String,
}

impl Bound {
    /// Whether the user is still active and has the password they signed in
    /// with (`AC4.190`).
    pub(crate) async fn still_valid(
        &self,
        conn: &mut sqlx::PgConnection,
    ) -> std::result::Result<bool, openemr_db::Error> {
        let held = mfa::Account {
            id: self.user_id,
            password: self.password.clone(),
        };
        mfa::still_valid(conn, &self.username, &held).await
    }
}

const REFUSED: &str = "Sorry, verify the information you have entered is correct";
const BAD_CSRF: &str = "Sorry. Invalid CSRF!";
const BAD_CODE: &str = "Sorry, Invalid code!";
const FAILED: &str =
    "Sorry, an error occurred while processing your request. Please try again later.";

/// The front end's sign-in page (`AC4.100`).
const SIGN_IN_PAGE: &str = "/oauth/sign-in";

/// The session key of a refusal the page has yet to show (`AC4.184`).
const MESSAGE_KEY: &str = "openemr.oauth2_message";

/// Back to the sign-in page, which shows `invalid` when set.
fn show(session: &Session<SessionPgPool>, invalid: Option<&str>) -> Response {
    match invalid {
        Some(message) => session.set(MESSAGE_KEY, message.to_owned()),
        None => {
            session.remove(MESSAGE_KEY);
        }
    }
    (
        StatusCode::SEE_OTHER,
        [
            (header::LOCATION, SIGN_IN_PAGE),
            (header::CACHE_CONTROL, "no-store"),
        ],
    )
        .into_response()
}

/// `GET provider/login` and `GET login` (`AC4.100`).
///
/// # Errors
///
/// A database failure, or no request held.
pub async fn form(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    session: Session<SessionPgPool>,
) -> Result<Response> {
    if let Err(refused) = served(&ctx, &site).await? {
        return Ok(refused);
    }
    if session.get::<Held>(HELD_KEY).is_none() {
        return Err(Error::InternalServerError);
    }
    Ok(show(&session, None))
}

/// What the sign-in page shows (`AC4.183`).
#[derive(Debug, Serialize)]
struct Shown {
    client_name: String,
    step: &'static str,
    totp: bool,
    u2f: Option<U2fRequest>,
    csrf_token: String,
    ask_email: bool,
    patients: bool,
    message: Option<String>,
}

/// `GET login/state` (`AC4.183`).
///
/// # Errors
///
/// A database failure, or no request held.
pub async fn state(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    session: Session<SessionPgPool>,
) -> Result<Response> {
    if let Err(refused) = served(&ctx, &site).await? {
        return Ok(refused);
    }
    let Some(held) = session.get::<Held>(HELD_KEY) else {
        return Err(Error::NotFound);
    };
    let mut conn = ctx.db.acquire().await?;
    let mut setting = async |name: &str| -> Result<String> {
        global(&mut conn, name, "0").await.map_err(Error::wrap)
    };
    let ask_email = php_bool(&setting("enforce_signin_email").await?);
    let portal = setting("rest_portal_api").await?;
    let fhir = setting("rest_fhir_api").await?;
    let patients = !matches!(portal.as_str(), "" | "0") || !matches!(fhir.as_str(), "" | "0");
    let message = session.get::<String>(MESSAGE_KEY);
    session.remove(MESSAGE_KEY);
    let pending = session.get::<Pending>(PENDING_KEY);
    let step = if pending.is_some() {
        "code"
    } else {
        "password"
    };
    let totp = pending.as_ref().is_some_and(|p| p.totp);
    let u2f = pending.and_then(|p| p.u2f);
    let shown = Shown {
        client_name: held.client_name,
        step,
        totp,
        u2f,
        csrf_token: axa_web_session::csrf_token(&session),
        ask_email,
        patients,
        message,
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], axum::Json(shown)).into_response())
}

/// `POST login` (`AC4.100`–`AC4.106`).
///
/// # Errors
///
/// A database failure.
pub async fn submit(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    session: Session<SessionPgPool>,
    Extension(keys): Extension<SiteKeys>,
    Peer(peer): Peer,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response> {
    let settings_here = match served(&ctx, &site).await? {
        Ok(settings) => settings,
        Err(refused) => return Ok(refused),
    };
    let Some(held) = session.get::<Held>(HELD_KEY) else {
        return Err(Error::InternalServerError);
    };
    if session.get::<Bound>(BOUND_KEY).is_some() {
        session.remove(BOUND_KEY);
    }
    let fields: std::collections::BTreeMap<String, String> =
        form_urlencoded::parse(&body).into_owned().collect();
    let field = |name: &str| fields.get(name).map_or("", String::as_str);
    if fields.contains_key("mfa_token") {
        let client = client_of(peer, &headers);
        return code_step(
            &ctx,
            &session,
            &held,
            &fields,
            &client,
            &keys,
            &settings_here.base(),
        )
        .await;
    }
    if session.get::<Pending>(PENDING_KEY).is_some() {
        session.remove(PENDING_KEY);
    }
    let (username, password) = (field("username"), field("password"));
    if username.is_empty() && password.is_empty() {
        return Ok(show(&session, None));
    }
    let Some(role) = fields.get("user_role") else {
        return Ok(show(&session, Some(REFUSED)));
    };
    if role != "api" && role != "portal-api" {
        return Ok(show(&session, Some(REFUSED)));
    }
    if !axa_web_session::csrf_verify(&session, field("csrf_token_form")) {
        tracing::warn!("OpenEMR CSRF token authentication error (OAuth 2 login)");
        return Ok(show(&session, Some(BAD_CSRF)));
    }
    if role == "portal-api" {
        // AC4.105: portal credentials come with the patient portal (PT12).
        return Ok(show(&session, Some(REFUSED)));
    }
    let client = client_of(peer, &headers);
    let mut tx = ctx.db.begin().await?;
    let login_settings = settings(&mut tx).await.map_err(Error::wrap)?;
    let outcome = attempt(
        &mut tx,
        Mode::Api,
        username,
        password,
        &client,
        &login_settings,
    )
    .await
    .map_err(Error::wrap)?;
    let account = match (&outcome.failure, &outcome.group) {
        (None, Some(_)) => mfa::account(&mut tx, username).await.map_err(Error::wrap)?,
        _ => None,
    };
    let methods = match &account {
        Some(a) => mfa::methods(&mut tx, a.id).await.map_err(Error::wrap)?,
        None => Vec::new(),
    };
    // Committed whatever the outcome: the counters and the audit rows.
    tx.commit().await?;
    let (Some(group), Some(account)) =
        (outcome.group.filter(|_| outcome.failure.is_none()), account)
    else {
        return Ok(show(&session, Some(REFUSED)));
    };
    let bound = Bound {
        user_id: account.id,
        username: username.to_owned(),
        group,
        persist_login: fields.contains_key("persist_login"),
        password: account.password.clone(),
    };
    if !methods.is_empty() {
        return second_factor(&ctx, &session, &headers, &methods, bound, account.password).await;
    }
    Ok(bind(&session, &held, bound, &settings_here.base()))
}

/// Hold the login for its second factor, offering what the user has
/// (`AC4.103`).
async fn second_factor(
    ctx: &AppContext,
    session: &Session<SessionPgPool>,
    headers: &HeaderMap,
    methods: &[String],
    bound: Bound,
    password: String,
) -> Result<Response> {
    let totp = methods.iter().any(|m| m == "TOTP");
    let u2f = if methods.iter().any(|m| m == "U2F") {
        Some(u2f_request(ctx, headers, bound.user_id).await?)
    } else {
        None
    };
    if !totp && u2f.is_none() {
        return Ok(show(session, Some(FAILED)));
    }
    session.set(
        PENDING_KEY,
        Pending {
            bound,
            password,
            held_at: unix_now(),
            totp,
            u2f,
        },
    );
    Ok(show(session, None))
}

/// Drop the request's user, and a sign-in waiting for its second factor.
pub(crate) fn forget(session: &Session<SessionPgPool>) {
    for key in [BOUND_KEY, PENDING_KEY] {
        if session.get::<serde_json::Value>(key).is_some() {
            session.remove(key);
        }
    }
}

/// Bind the request to `bound` and go on (`AC4.104`, `AC4.106`), under a
/// new session id, so that an id known before the sign-in is of no use.
fn bind(session: &Session<SessionPgPool>, held: &Held, bound: Bound, base: &str) -> Response {
    session.renew();
    session.set(BOUND_KEY, bound);
    let next = if held.scopes.iter().any(|s| s == "launch/patient") {
        "smart/patient-select"
    } else {
        "scope-authorize-confirm"
    };
    (
        StatusCode::SEE_OTHER,
        [(header::LOCATION, format!("{base}/{next}"))],
    )
        .into_response()
}

/// The session key of a login waiting for its code (`AC4.103`).
const PENDING_KEY: &str = "openemr.oauth2_pending_mfa";

/// A login whose password passed, waiting for its second factor. Nothing
/// is bound to the request meanwhile (`AC4.104`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Pending {
    bound: Bound,
    /// The password hash when the password passed, to notice a change.
    password: String,
    held_at: u64,
    /// Whether the user has an authenticator app.
    totp: bool,
    /// The security key request given out, when the user has keys.
    u2f: Option<U2fRequest>,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The answer to the code form (`AC4.103`, `AC4.104`).
async fn code_step(
    ctx: &AppContext,
    session: &Session<SessionPgPool>,
    held: &Held,
    fields: &std::collections::BTreeMap<String, String>,
    client: &openemr_db::login::Client,
    keys: &SiteKeys,
    base: &str,
) -> Result<Response> {
    let field = |name: &str| fields.get(name).map_or("", String::as_str);
    let Some(pending) = session.get::<Pending>(PENDING_KEY) else {
        return Ok(show(session, Some(REFUSED)));
    };
    if !axa_web_session::csrf_verify(session, field("csrf_token_form")) {
        tracing::warn!("OpenEMR CSRF token authentication error (OAuth 2 login)");
        return Ok(show(session, Some(BAD_CSRF)));
    }
    if unix_now().saturating_sub(pending.held_at) > crate::auth::CHALLENGE_SECONDS {
        session.remove(PENDING_KEY);
        return Ok(show(session, Some(REFUSED)));
    }
    match check_code(
        ctx,
        keys,
        &pending,
        field("mfa_type"),
        field("mfa_token"),
        client,
    )
    .await
    {
        Ok(Checked::Wrong) => Ok(show(session, Some(BAD_CODE))),
        Ok(Checked::Stale) => {
            session.remove(PENDING_KEY);
            Ok(show(session, Some(REFUSED)))
        }
        Ok(Checked::Passed) => {
            session.remove(PENDING_KEY);
            Ok(bind(session, held, pending.bound, base))
        }
        Err(error) => {
            tracing::error!(%error, "OAuth 2 second factor failed");
            Ok(show(session, Some(FAILED)))
        }
    }
}

enum Checked {
    Passed,
    Wrong,
    /// The account was disabled or its password changed meanwhile.
    Stale,
}

async fn check_code(
    ctx: &AppContext,
    keys: &SiteKeys,
    pending: &Pending,
    kind: &str,
    token: &str,
    client: &openemr_db::login::Client,
) -> std::result::Result<Checked, Box<dyn std::error::Error + Send + Sync>> {
    // Made before the transaction, which may need them (`AC4.61`). The check
    // itself says what fails.
    if let Err(error) = keys.make_missing(&ctx.db).await {
        tracing::error!(%error, "missing site keys were not made");
    }
    let mut tx = ctx.db.begin().await?;
    let limits = settings(&mut tx).await?.limits;
    let bound = &pending.bound;
    let passed = match kind {
        "TOTP" => {
            mfa::check_totp(
                &mut tx,
                keys,
                bound.user_id,
                token,
                client,
                &limits,
                unix_now(),
            )
            .await?
        }
        "U2F" => check_key(&mut tx, pending, token, client, &limits).await?,
        _ => false,
    };
    if !passed {
        let shown = match kind {
            "TOTP" | "U2F" => kind,
            _ => "unknown",
        };
        mfa::log_failure(
            &mut tx,
            &bound.username,
            &bound.group,
            client,
            &format!("OAuth2 MFA ({shown}) code incorrect"),
        )
        .await?;
        tx.commit().await?;
        return Ok(Checked::Wrong);
    }
    let account = mfa::Account {
        id: bound.user_id,
        password: pending.password.clone(),
    };
    mfa::accepted(&mut tx, &account, &bound.username, client, &limits).await?;
    let valid = mfa::still_valid(&mut tx, &bound.username, &account).await?;
    tx.commit().await?;
    Ok(if valid {
        Checked::Passed
    } else {
        Checked::Stale
    })
}

/// Whether the security key's answer `token` is accepted (`AC4.67`); a
/// refusal, a malformed answer included, counts against the MFA limits.
async fn check_key(
    conn: &mut sqlx::PgConnection,
    pending: &Pending,
    token: &str,
    client: &openemr_db::login::Client,
    limits: &openemr_auth::login::Limits,
) -> std::result::Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    let bound = &pending.bound;
    let (Some(request), Ok(assertion)) = (&pending.u2f, serde_json::from_str::<Assertion>(token))
    else {
        mfa::record_failure(conn, Some(&bound.username), &client.remote_addr, limits).await?;
        return Ok(false);
    };
    let challenge = URL_SAFE_NO_PAD.decode(&request.challenge)?;
    let checked = mfa::check_u2f(
        conn,
        bound.user_id,
        &request.app_id,
        &challenge,
        &assertion,
        client,
        limits,
    )
    .await?;
    Ok(checked.is_ok())
}
