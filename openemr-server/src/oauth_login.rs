//! The OAuth 2 login (`AC4.100`–`AC4.106`): a server-rendered form, as
//! OpenEMR's `oauth2-login.html.twig`, so that a third-party app's sign-in
//! needs no script and no other origin.

use axa::AppContext;
use axa::error::{Error, Result};
use axa_web_session::{Session, SessionPgPool};
use axum::body::Bytes;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse as _, Response};
use openemr_auth::login::Mode;
use openemr_db::login::{attempt, global, php_bool, settings};
use openemr_db::mfa;
use openemr_db::site_keys::SiteKeys;
use openemr_db::translation::xl;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;

use crate::auth::{Peer, client_of, session_language};
use crate::authorize::Held;
use crate::oauth::{HELD_KEY, SITE, served};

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
}

const REFUSED: &str = "Sorry, verify the information you have entered is correct";
const BAD_CSRF: &str = "Sorry. Invalid CSRF!";
const FAILED: &str =
    "Sorry, an error occurred while processing your request. Please try again later.";

/// Text for HTML: the five special characters escaped.
pub(crate) fn escape(text: &str) -> String {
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

/// What the form shows.
struct Page<'a> {
    client_name: &'a str,
    csrf: &'a str,
    ask_email: bool,
    patients: bool,
    invalid: Option<String>,
    username: &'a str,
}

/// The form (`AC4.100`), its text translated (`TR13`).
async fn render(conn: &mut PgConnection, lang: i32, page: &Page<'_>) -> Result<String> {
    let mut t = async |s: &str| -> Result<String> {
        Ok(escape(&xl(conn, lang, s).await.map_err(Error::wrap)?))
    };
    let title = t("Sign in").await?;
    let wants = t("is requesting access").await?;
    let username = t("Username").await?;
    let password = t("Password").await?;
    let email = t("Email").await?;
    let role = t("Sign in as").await?;
    let staff = t("Staff").await?;
    let patient = t("Patient").await?;
    let remember = t("Remember me").await?;
    let submit = t("Sign in").await?;
    let invalid = match &page.invalid {
        Some(message) => format!("<p role=\"alert\">{}</p>\n", escape(message)),
        None => String::new(),
    };
    let email_field = if page.ask_email {
        format!(
            "<label>{email} <input type=\"email\" name=\"email\" autocomplete=\"email\" required></label>\n"
        )
    } else {
        String::new()
    };
    let role_field = if page.patients {
        format!(
            "<fieldset><legend>{role}</legend>\n<label><input type=\"radio\" name=\"user_role\" value=\"api\" checked> {staff}</label>\n<label><input type=\"radio\" name=\"user_role\" value=\"portal-api\"> {patient}</label>\n</fieldset>\n"
        )
    } else {
        "<input type=\"hidden\" name=\"user_role\" value=\"api\">\n".to_owned()
    };
    Ok(format!(
        "<!doctype html>\n<html lang=\"en\">\n<head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{title}</title></head>\n<body>\n<main>\n<h1>{title}</h1>\n<p><strong>{client}</strong> {wants}</p>\n{invalid}<form method=\"post\" action=\"/oauth2/{SITE}/login\">\n<input type=\"hidden\" name=\"csrf_token_form\" value=\"{csrf}\">\n<label>{username} <input name=\"username\" value=\"{user}\" autocomplete=\"username\" required></label>\n<label>{password} <input type=\"password\" name=\"password\" autocomplete=\"current-password\" required></label>\n{email_field}{role_field}<label><input type=\"checkbox\" name=\"persist_login\" value=\"1\"> {remember}</label>\n<button type=\"submit\">{submit}</button>\n</form>\n</main>\n</body>\n</html>\n",
        client = escape(page.client_name),
        csrf = escape(page.csrf),
        user = escape(page.username),
    ))
}

/// A page, never cached, framed by no one.
pub(crate) fn html(status: StatusCode, body: String) -> Response {
    (
        status,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_FRAME_OPTIONS, "DENY"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; form-action 'self'; frame-ancestors 'none'",
            ),
        ],
        Html(body),
    )
        .into_response()
}

/// The 500 page when no request is held (`AC4.100`).
fn nothing_held() -> Response {
    html(
        StatusCode::INTERNAL_SERVER_ERROR,
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>500</title></head><body><h1>500 Internal Server Error</h1></body></html>\n".to_owned(),
    )
}

/// The form for `held`, with `invalid` when set.
async fn show(
    ctx: &AppContext,
    session: &Session<SessionPgPool>,
    held: &Held,
    invalid: Option<&str>,
    username: &str,
) -> Result<Response> {
    let mut conn = ctx.db.acquire().await?;
    let lang = session_language(session);
    let ask_email = php_bool(
        &global(&mut conn, "enforce_signin_email", "0")
            .await
            .map_err(Error::wrap)?,
    );
    let portal = global(&mut conn, "rest_portal_api", "0")
        .await
        .map_err(Error::wrap)?;
    let fhir = global(&mut conn, "rest_fhir_api", "0")
        .await
        .map_err(Error::wrap)?;
    let patients = !matches!(portal.as_str(), "" | "0") || !matches!(fhir.as_str(), "" | "0");
    let invalid = match invalid {
        Some(text) => Some(xl(&mut conn, lang, text).await.map_err(Error::wrap)?),
        None => None,
    };
    let csrf = axa_web_session::csrf_token(session);
    let page = Page {
        client_name: &held.client_name,
        csrf: &csrf,
        ask_email,
        patients,
        invalid,
        username,
    };
    Ok(html(StatusCode::OK, render(&mut conn, lang, &page).await?))
}

/// `GET provider/login` and `GET login` (`AC4.100`).
///
/// # Errors
///
/// A database failure.
pub async fn form(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    session: Session<SessionPgPool>,
) -> Result<Response> {
    if let Err(refused) = served(&ctx, &site).await? {
        return Ok(refused);
    }
    let Some(held) = session.get::<Held>(HELD_KEY) else {
        return Ok(nothing_held());
    };
    show(&ctx, &session, &held, None, "").await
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
        return Ok(nothing_held());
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
        return show(&ctx, &session, &held, None, "").await;
    }
    let Some(role) = fields.get("user_role") else {
        return show(&ctx, &session, &held, Some(REFUSED), "").await;
    };
    if role != "api" && role != "portal-api" {
        return show(&ctx, &session, &held, Some(REFUSED), "").await;
    }
    if !axa_web_session::csrf_verify(&session, field("csrf_token_form")) {
        tracing::warn!("OpenEMR CSRF token authentication error (OAuth 2 login)");
        return show(&ctx, &session, &held, Some(BAD_CSRF), "").await;
    }
    if role == "portal-api" {
        // AC4.105: portal credentials come with the patient portal (PT12).
        return show(&ctx, &session, &held, Some(REFUSED), "").await;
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
        return show(&ctx, &session, &held, Some(REFUSED), "").await;
    };
    let bound = Bound {
        user_id: account.id,
        username: username.to_owned(),
        group,
        persist_login: fields.contains_key("persist_login"),
    };
    if !methods.is_empty() {
        if !methods.iter().any(|m| m == "TOTP") {
            // A security key needs a script in the page (AC4.67); this page
            // has none, so a user with only keys cannot finish here.
            return show(&ctx, &session, &held, Some(FAILED), "").await;
        }
        session.set(
            PENDING_KEY,
            Pending {
                bound,
                password: account.password,
                held_at: unix_now(),
            },
        );
        return show_code(&ctx, &session, &held, None).await;
    }
    Ok(bind(&session, &held, bound, &settings_here.base()))
}

/// Bind the request to `bound` and go on (`AC4.104`, `AC4.106`).
fn bind(session: &Session<SessionPgPool>, held: &Held, bound: Bound, base: &str) -> Response {
    session.set(BOUND_KEY, bound);
    let next = if held.scopes.iter().any(|s| s == "launch/patient") {
        "smart/patient-select"
    } else {
        "scope-authorize-confirm"
    };
    (
        StatusCode::TEMPORARY_REDIRECT,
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
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

const BAD_CODE: &str = "Sorry, Invalid code!";

/// The code form (`AC4.103`).
async fn show_code(
    ctx: &AppContext,
    session: &Session<SessionPgPool>,
    held: &Held,
    invalid: Option<&str>,
) -> Result<Response> {
    let mut conn = ctx.db.acquire().await?;
    let lang = session_language(session);
    let mut t = async |s: &str| -> Result<String> {
        Ok(escape(&xl(&mut conn, lang, s).await.map_err(Error::wrap)?))
    };
    let title = t("Sign in").await?;
    let wants = t("is requesting access").await?;
    let prompt = t("Enter the code from your authenticator app").await?;
    let code = t("Code").await?;
    let submit = t("Verify").await?;
    let invalid = match invalid {
        Some(text) => format!("<p role=\"alert\">{}</p>\n", t(text).await?),
        None => String::new(),
    };
    let csrf = escape(&axa_web_session::csrf_token(session));
    let client = escape(&held.client_name);
    Ok(html(
        StatusCode::OK,
        format!(
            "<!doctype html>\n<html lang=\"en\">\n<head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{title}</title></head>\n<body>\n<main>\n<h1>{title}</h1>\n<p><strong>{client}</strong> {wants}</p>\n{invalid}<form method=\"post\" action=\"/oauth2/{SITE}/login\">\n<input type=\"hidden\" name=\"csrf_token_form\" value=\"{csrf}\">\n<input type=\"hidden\" name=\"user_role\" value=\"api\">\n<input type=\"hidden\" name=\"mfa_type\" value=\"TOTP\">\n<p>{prompt}</p>\n<label>{code} <input name=\"mfa_token\" inputmode=\"numeric\" autocomplete=\"one-time-code\" required></label>\n<button type=\"submit\">{submit}</button>\n</form>\n</main>\n</body>\n</html>\n"
        ),
    ))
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
        return show(ctx, session, held, Some(REFUSED), "").await;
    };
    if !axa_web_session::csrf_verify(session, field("csrf_token_form")) {
        tracing::warn!("OpenEMR CSRF token authentication error (OAuth 2 login)");
        return show_code(ctx, session, held, Some(BAD_CSRF)).await;
    }
    if unix_now().saturating_sub(pending.held_at) > crate::auth::CHALLENGE_SECONDS {
        session.remove(PENDING_KEY);
        return show(ctx, session, held, Some(REFUSED), "").await;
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
        Ok(Checked::Wrong) => show_code(ctx, session, held, Some(BAD_CODE)).await,
        Ok(Checked::Stale) => {
            session.remove(PENDING_KEY);
            show(ctx, session, held, Some(REFUSED), "").await
        }
        Ok(Checked::Passed) => {
            session.remove(PENDING_KEY);
            Ok(bind(session, held, pending.bound, base))
        }
        Err(error) => {
            tracing::error!(%error, "OAuth 2 second factor failed");
            show_code(ctx, session, held, Some(FAILED)).await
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
    let mut tx = ctx.db.begin().await?;
    let limits = settings(&mut tx).await?.limits;
    let bound = &pending.bound;
    let passed = kind == "TOTP"
        && mfa::check_totp(
            &mut tx,
            keys,
            bound.user_id,
            token,
            client,
            &limits,
            unix_now(),
        )
        .await?;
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
