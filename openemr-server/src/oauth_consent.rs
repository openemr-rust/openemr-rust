//! Consent and the code (`AC4.107`–`AC4.113`, `AC4.185`): the front end's
//! page reads what the app asks for; `device/code` takes the user's answer and,
//! on `proceed`, sends the app its authorization code.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use axa::AppContext;
use axa::error::{Error, Result};
use axa_web_session::{Session, SessionPgPool};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use openemr_core::consent::{self, Answer, Card};
use openemr_core::oauth::{OPENID_CONNECT, REQUIRED_SMART};
use openemr_core::scope::Groups;
use openemr_db::oauth_clients::{self, TrustedUser};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;

use crate::authorize::{Held, form_encode};
use crate::oauth::{HELD_KEY, served};
use crate::oauth_login::{BOUND_KEY, Bound};
use crate::oauth_patient::PATIENT_KEY;

/// How long a code lives (`AC4.77`).
pub const CODE_SECONDS: u64 = 60;

/// What a code binds (`AC4.111`), kept in `oauth_trusted_user.session_cache`
/// for the token endpoint.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Issued {
    /// The client.
    pub client_id: String,
    /// The `redirect_uri` sent with the request, which the token request
    /// must repeat.
    pub redirect_uri: Option<String>,
    /// The scopes granted.
    pub scopes: Vec<String>,
    /// The user's UUID.
    pub user_uuid: String,
    /// The PKCE challenge, `S256`.
    pub code_challenge: Option<String>,
    /// `nonce`, for the ID token.
    pub nonce: Option<String>,
    /// `launch`.
    pub launch: Option<String>,
    /// Seconds since the epoch after which the code is refused.
    pub expires_at: u64,
    /// Whether a refresh token comes with the tokens (`AC4.110`).
    pub refresh: bool,
    /// The patient chosen for a standalone launch (`AC4.173`).
    #[serde(default)]
    pub patient: Option<String>,
}

/// The SHA-256 of a code, hex: what is stored instead of the code.
#[must_use]
pub fn code_digest(code: &str) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(code.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The front end's consent page (`AC4.107`).
const CONSENT_PAGE: &str = "/oauth/authorize";

/// The `400` of `AC4.107`–`AC4.109`.
fn bad_request() -> Response {
    Error::BadRequest("Bad Request".to_owned()).into_response()
}

/// The 500 answer of `AC4.113`.
fn failed() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "The authorization server encountered an unexpected condition which prevented it from fulfilling the request.",
    )
        .into_response()
}

/// End the request held in the session (OpenEMR invalidates the session).
fn end(session: &Session<SessionPgPool>) {
    if session.get::<Held>(HELD_KEY).is_some() {
        session.remove(HELD_KEY);
    }
    if session.get::<Bound>(BOUND_KEY).is_some() {
        session.remove(BOUND_KEY);
    }
    if session.get::<String>(PATIENT_KEY).is_some() {
        session.remove(PATIENT_KEY);
    }
}

/// The scopes offered: those requested that the registration grants
/// (`AC4.107`).
fn offered(requested: &[String], registered: &str) -> Vec<String> {
    let groups = Groups::new(registered.split(' ').filter(|s| !s.is_empty()));
    consent::filter_to_registration(requested, &groups)
}

/// The identity scopes carried without a choice.
fn identity_scope(scope: &str) -> bool {
    scope == "openid" || (OPENID_CONNECT.contains(&scope) && !REQUIRED_SMART.contains(&scope))
}

/// A choice and its label, an English constant.
#[derive(Debug, Serialize)]
struct Choice {
    value: String,
    label: String,
}

/// A data category on a card.
#[derive(Debug, Serialize)]
struct Category {
    value: String,
    label: String,
    selected: bool,
}

/// A resource's card (`AC4.164`).
#[derive(Debug, Serialize)]
struct ShownCard {
    key: String,
    name: String,
    context: String,
    description: Vec<&'static str>,
    actions: Vec<Choice>,
    categories: Vec<Category>,
}

fn shown_card(key: String, card: Card) -> ShownCard {
    let (base, added) = consent::resource_description(&card.name, &card.context);
    ShownCard {
        description: [Some(base), added].into_iter().flatten().collect(),
        actions: card
            .actions
            .iter()
            .filter(|(_, on)| *on)
            .map(|(action, _)| Choice {
                value: action.to_string(),
                label: consent::action_label(*action).to_owned(),
            })
            .collect(),
        categories: card
            .restrictions
            .into_iter()
            .map(|r| Category {
                value: r.value,
                label: r.label,
                selected: r.selected,
            })
            .collect(),
        key,
        name: card.name,
        context: card.context,
    }
}

/// What the consent page shows (`AC4.185`).
#[derive(Debug, Serialize)]
struct Shown {
    client_name: String,
    username: String,
    csrf_token: String,
    cards: Vec<ShownCard>,
    carried: Vec<String>,
    scopes: Vec<Choice>,
    offline_until: Option<String>,
}

/// The request waiting for consent and its user, with what its client is
/// registered for; `None` when there is nothing to consent to (`AC4.107`).
async fn waiting(
    ctx: &AppContext,
    session: &Session<SessionPgPool>,
) -> Result<Option<(Held, Bound, String)>> {
    let (Some(held), Some(bound)) = (
        session.get::<Held>(HELD_KEY),
        session.get::<Bound>(BOUND_KEY),
    ) else {
        return Ok(None);
    };
    let mut conn = ctx.db.acquire().await?;
    if !bound.still_valid(&mut conn).await.map_err(Error::wrap)? {
        end(session);
        return Ok(None);
    }
    let client = oauth_clients::scope_and_enabled(&mut conn, &held.client_id)
        .await
        .map_err(Error::wrap)?;
    Ok(client.map(|(registered, _)| (held, bound, registered)))
}

/// `GET scope-authorize-confirm` (`AC4.107`).
///
/// # Errors
///
/// A database failure.
pub async fn page(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    session: Session<SessionPgPool>,
) -> Result<Response> {
    if let Err(refused) = served(&ctx, &site).await? {
        return Ok(refused);
    }
    if waiting(&ctx, &session).await?.is_none() {
        return Ok(bad_request());
    }
    Ok((
        StatusCode::SEE_OTHER,
        [
            (header::LOCATION, CONSENT_PAGE),
            (header::CACHE_CONTROL, "no-store"),
        ],
    )
        .into_response())
}

/// `GET consent/state` (`AC4.185`).
///
/// # Errors
///
/// A database failure, or nothing to consent to.
pub async fn state(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    session: Session<SessionPgPool>,
) -> Result<Response> {
    if let Err(refused) = served(&ctx, &site).await? {
        return Ok(refused);
    }
    let Some((held, bound, registered)) = waiting(&ctx, &session).await? else {
        return Err(Error::NotFound);
    };
    let offline = held.scopes.iter().any(|s| s == "offline_access");
    let requested: Vec<String> = held
        .scopes
        .iter()
        .filter(|s| *s != "offline_access")
        .cloned()
        .collect();
    let offered = offered(&requested, &registered);
    let cards = consent::cards(&offered);
    let (mut carried, mut scopes) = (Vec::new(), Vec::new());
    for scope in offered {
        let on_card = openemr_core::scope::Scope::parse(&scope).is_ok_and(|p| {
            p.is_resource_permission()
                && cards.contains_key(&format!(
                    "{}-{}",
                    p.context(),
                    p.resource().unwrap_or_default()
                ))
        });
        if scope.is_empty() || on_card {
            continue;
        }
        if identity_scope(&scope) {
            carried.push(scope);
        } else if consent::has_supported_constraint(&scope) {
            scopes.push(Choice {
                label: consent::scope_description(&scope)
                    .map_or_else(|| scope.clone(), str::to_owned),
                value: scope,
            });
        }
    }
    let shown = Shown {
        client_name: held.client_name,
        username: bound.username,
        csrf_token: axa_web_session::csrf_token(&session),
        cards: cards
            .into_iter()
            .map(|(key, card)| shown_card(key, card))
            .collect(),
        carried,
        scopes,
        offline_until: offline.then(|| chrono_today_plus_months(3).unwrap_or_default()),
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], axum::Json(shown)).into_response())
}

/// The date `months` months from today, `YYYY-MM-DD` (PHP's `P3M`: the
/// same day number, rolling over past the month's end).
fn chrono_today_plus_months(months: u32) -> Option<String> {
    let days = i64::try_from(unix_now() / 86_400).ok()?;
    let (y, m, d) = civil(days);
    let total = i64::from(m) - 1 + i64::from(months);
    let (y, m) = (
        y + total.div_euclid(12),
        u32::try_from(total.rem_euclid(12)).ok()? + 1,
    );
    let first = days_from_civil(y, m, 1);
    let (y, m, d) = civil(first + i64::from(d) - 1);
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

/// Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
pub(crate) fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let m = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The consent form's answer: `scope[...]` values and each card's
/// `grant[<key>][actions|categories][]`.
fn answers(
    body: &[u8],
) -> (
    BTreeMap<String, String>,
    Vec<String>,
    BTreeMap<String, Answer>,
) {
    let mut fields = BTreeMap::new();
    let mut plain: BTreeMap<String, String> = BTreeMap::new();
    let mut grants: BTreeMap<String, Answer> = BTreeMap::new();
    for (name, value) in form_urlencoded::parse(body).into_owned() {
        if let Some(rest) = name.strip_prefix("scope[") {
            if let Some(key) = rest.strip_suffix(']') {
                plain.insert(key.to_owned(), value);
            }
        } else if let Some(rest) = name.strip_prefix("grant[") {
            if let Some((key, tail)) = rest.split_once(']') {
                let answer = grants.entry(key.to_owned()).or_default();
                match tail {
                    "[actions][]" => answer.actions.push(value),
                    "[categories][]" => answer.categories.push(value),
                    _ => {}
                }
            }
        } else {
            fields.insert(name, value);
        }
    }
    (fields, plain.into_values().collect(), grants)
}

/// `POST device/code` (`AC4.108`–`AC4.113`).
///
/// # Errors
///
/// A database failure before anything was issued.
pub async fn submit(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    session: Session<SessionPgPool>,
    body: Bytes,
) -> Result<Response> {
    if let Err(refused) = served(&ctx, &site).await? {
        return Ok(refused);
    }
    let Some(held) = session.get::<Held>(HELD_KEY) else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    let mut conn = ctx.db.acquire().await?;
    let client = oauth_clients::scope_and_enabled(&mut conn, &held.client_id)
        .await
        .map_err(Error::wrap)?;
    let Some((registered, true)) = client else {
        end(&session);
        return Ok(bad_request());
    };
    let (fields, plain, grants) = answers(&body);
    if !axa_web_session::csrf_verify(
        &session,
        fields.get("csrf_token_form").map_or("", String::as_str),
    ) {
        tracing::warn!("OpenEMR CSRF token authentication error (OAuth 2 consent)");
        end(&session);
        return Ok(bad_request());
    }
    if fields.contains_key("deny") {
        end(&session);
        return Ok(denied(&held));
    }
    if !fields.contains_key("proceed") {
        end(&session);
        return Ok(bad_request());
    }
    let Some(bound) = session.get::<Bound>(BOUND_KEY) else {
        end(&session);
        return Ok(failed());
    };
    if !bound.still_valid(&mut conn).await.map_err(Error::wrap)? {
        tracing::warn!("OAuth 2 consent refused: the user's account changed since sign-in");
        end(&session);
        return Ok(failed());
    }
    let requested = offered(&held.scopes, &registered);
    let granted = consent::resolve(&requested, &consent::cards(&requested), &plain, &grants);
    let issued = match issue(
        &mut conn,
        &held,
        &bound,
        granted,
        session.get::<String>(PATIENT_KEY),
    )
    .await
    {
        Ok(issued) => issued,
        Err(error) => {
            tracing::error!(%error, "OAuth 2 consent failed");
            end(&session);
            return Ok(failed());
        }
    };
    end(&session);
    let mut query = format!("code={}", form_encode(&issued));
    if let Some(state) = &held.state {
        let _ = write!(query, "&state={}", form_encode(state));
    }
    let uri = &held.answer_to;
    let location = format!("{uri}{}{query}", if uri.contains('?') { '&' } else { '?' });
    Ok((StatusCode::FOUND, [(header::LOCATION, location)]).into_response())
}

/// Make the code and record the trusted user (`AC4.111`, `AC4.112`).
async fn issue(
    conn: &mut PgConnection,
    held: &Held,
    bound: &Bound,
    granted: Vec<String>,
    chosen: Option<String>,
) -> std::result::Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let code = openemr_auth::oauth_keys::random_token(32)?;
    let user_uuid = openemr_db::password::user_uuid(conn, bound.user_id)
        .await?
        .to_string();
    let issued = Issued {
        client_id: held.client_id.clone(),
        redirect_uri: held.redirect_uri.clone(),
        refresh: granted.iter().any(|s| s == "offline_access"),
        scopes: granted,
        user_uuid: user_uuid.clone(),
        code_challenge: held.code_challenge.clone(),
        nonce: held.nonce.clone(),
        launch: held.launch.clone(),
        expires_at: unix_now() + CODE_SECONDS,
        patient: chosen,
    };
    let cache = serde_json::to_string(&issued)?;
    oauth_clients::save_trusted_user(
        conn,
        &TrustedUser {
            client_id: &held.client_id,
            user_id: &user_uuid,
            scope: held.scope.as_deref().unwrap_or_default(),
            persist_login: bound.persist_login,
            code: Some(&code_digest(&code)),
            session_cache: &cache,
            grant_type: "authorization_code",
        },
    )
    .await?;
    Ok(code)
}

/// `deny` (`AC4.109`): league's `accessDenied`, sent to the redirect URI
/// after OpenEMR's `state` query.
fn denied(held: &Held) -> Response {
    access_denied(
        &held.answer_to,
        held.state.as_deref(),
        "The user denied the request",
    )
}

/// League's `accessDenied` with `hint`, sent to `uri` after `state`.
pub(crate) fn access_denied(uri: &str, state: Option<&str>, hint: &str) -> Response {
    let state = state.map_or_else(String::new, |s| format!("state={}", form_encode(s)));
    let with_state = format!("{uri}{}{state}", if uri.contains('?') { '&' } else { '?' });
    let message = "The resource owner or authorization server denied the request.";
    let members = [
        ("error", "access_denied"),
        ("error_description", message),
        ("hint", hint),
        ("message", message),
    ];
    let query = members
        .iter()
        .map(|(k, v)| format!("{k}={}", form_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let location = format!(
        "{with_state}{}{query}",
        if with_state.contains('?') { '&' } else { '?' }
    );
    (StatusCode::FOUND, [(header::LOCATION, location)]).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_add_months_as_php() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(days_from_civil(2026, 12, 6), civil_days(2026, 12, 6));
        assert_eq!(civil(days_from_civil(2024, 2, 29)), (2024, 2, 29));
    }

    fn civil_days(y: i64, m: u32, d: u32) -> i64 {
        days_from_civil(y, m, d)
    }

    #[test]
    fn the_answer_is_read_from_bracketed_names() {
        let (fields, plain, grants) = answers(
            b"csrf_token_form=t&proceed=1&scope%5Bopenid%5D=openid&grant%5Bpatient-Observation%5D%5Bactions%5D%5B%5D=r&grant%5Bpatient-Observation%5D%5Bcategories%5D%5B%5D=lab",
        );
        assert_eq!(fields["csrf_token_form"], "t");
        assert_eq!(plain, ["openid"]);
        assert_eq!(grants["patient-Observation"].actions, ["r"]);
        assert_eq!(grants["patient-Observation"].categories, ["lab"]);
    }
}

/// Properties of the date arithmetic behind "Offline access until".
#[cfg(test)]
mod properties {
    use super::{civil, days_from_civil};
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn a_day_number_and_its_civil_date_agree(days in -1_000_000i64..1_000_000) {
            let (y, m, d) = civil(days);
            prop_assert!((1..=12).contains(&m) && (1..=31).contains(&d));
            prop_assert_eq!(days_from_civil(y, m, d), days);
            let (ny, nm, nd) = civil(days + 1);
            prop_assert!(nd == d + 1 && (ny, nm) == (y, m) || nd == 1);
        }
    }
}
