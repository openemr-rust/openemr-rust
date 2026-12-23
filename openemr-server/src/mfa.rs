//! Managing one's own second factors (`AC4.62`): `mfa_registrations.php`
//! and `mfa_totp.php` as endpoints under `/auth/mfa`.

use axa::error::ErrorDetail;
use axa::{AppContext, Error, Result};
use axa_web_session::{Session, SessionPgPool};
use axum::Json;
use axum::extract::{Extension, State};
use axum::http::{HeaderMap, StatusCode};
use openemr_auth::login::Mode;
use openemr_auth::totp::{matched_step, new_secret, otpauth_uri};
use openemr_db::login::{Client, attempt, global, php_bool, settings};
use openemr_db::mfa::{self, Registration};
use openemr_db::site_keys::SiteKeys;
use serde::{Deserialize, Serialize};

use crate::auth::{Peer, SignedIn, client_of, code_refused, require_csrf};

/// The issuer an authenticator app shows (`Totp::$_issuer`).
pub const ISSUER: &str = "OpenEMR";

const SECRET_KEY: &str = "openemr.totp_secret";

/// The user's second factors.
#[derive(Debug, Serialize, Deserialize)]
pub struct Registrations {
    /// By method and name.
    pub registrations: Vec<RegistrationView>,
}

/// One registration.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistrationView {
    /// `TOTP`, `U2F`.
    pub method: String,
    /// Its name.
    pub name: String,
}

impl From<Registration> for RegistrationView {
    fn from(r: Registration) -> Self {
        Self {
            method: r.method,
            name: r.name,
        }
    }
}

async fn user_id(conn: &mut sqlx::PgConnection, user: &SignedIn) -> Result<i64> {
    mfa::account(conn, &user.username)
        .await
        .map_err(Error::wrap)?
        .map(|a| a.id)
        .ok_or_else(|| Error::Unauthorized("not signed in".to_owned()))
}

pub(crate) async fn list(
    State(ctx): State<AppContext>,
    user: SignedIn,
) -> Result<Json<Registrations>> {
    let mut conn = ctx.db.acquire().await?;
    let id = user_id(&mut conn, &user).await?;
    let registrations = mfa::registrations(&mut conn, id)
        .await
        .map_err(Error::wrap)?;
    Ok(Json(Registrations {
        registrations: registrations.into_iter().map(Into::into).collect(),
    }))
}

/// The password again, as `confirmPassword` asks for it.
#[derive(Deserialize)]
pub struct Confirm {
    /// The user's password.
    pub password: String,
}

/// A new secret to scan: shown once, held in the session until confirmed.
#[derive(Debug, Serialize, Deserialize)]
pub struct TotpStart {
    /// Base32, for typing in.
    pub secret: String,
    /// The `otpauth://` URI.
    pub uri: String,
    /// The URI as a QR code, SVG.
    pub qr_svg: String,
}

/// OpenEMR's message when the password is wrong (`mfa_totp.php`).
pub const INVALID_PASSWORD: &str = "Invalid password";
/// OpenEMR's message when a TOTP registration exists.
pub const TOTP_EXISTS: &str = "TOTP Method already exists and is enabled. Try again.";

fn refuse(status: StatusCode, code: &str, message: &str) -> Error {
    Error::CustomError(status, ErrorDetail::new(code, message))
}

/// `AuthUtils::confirmPassword` in its `auth` mode: logged, no counters.
async fn confirm(
    ctx: &AppContext,
    user: &SignedIn,
    password: &str,
    client: &Client,
) -> Result<bool> {
    let mut tx = ctx.db.begin().await?;
    let settings = settings(&mut tx).await.map_err(Error::wrap)?;
    let outcome = attempt(
        &mut tx,
        Mode::Other,
        &user.username,
        password,
        client,
        &settings,
    )
    .await
    .map_err(Error::wrap)?;
    tx.commit().await?;
    Ok(outcome.failure.is_none())
}

pub(crate) async fn start_totp(
    State(ctx): State<AppContext>,
    session: Session<SessionPgPool>,
    user: SignedIn,
    Peer(peer): Peer,
    headers: HeaderMap,
    Json(body): Json<Confirm>,
) -> Result<Json<TotpStart>> {
    require_csrf(&session, &headers)?;
    if !confirm(&ctx, &user, &body.password, &client_of(peer, &headers)).await? {
        return Err(refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            "password_refused",
            INVALID_PASSWORD,
        ));
    }
    let mut conn = ctx.db.acquire().await?;
    let id = user_id(&mut conn, &user).await?;
    let has_totp = mfa::registrations(&mut conn, id)
        .await
        .map_err(Error::wrap)?
        .iter()
        .any(|r| r.method == "TOTP");
    if has_totp {
        return Err(refuse(StatusCode::CONFLICT, "totp_exists", TOTP_EXISTS));
    }
    let secret = new_secret().map_err(|_| Error::string("no randomness"))?;
    let uri = otpauth_uri(ISSUER, &user.username, &secret);
    let qr_svg = qrcode::QrCode::new(uri.as_bytes())
        .map_err(|e| Error::string(&e.to_string()))?
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(200, 200)
        .build();
    session.set(SECRET_KEY, &secret);
    Ok(Json(TotpStart {
        secret,
        uri,
        qr_svg,
    }))
}

/// A code from the new secret, proving the app has it.
#[derive(Deserialize)]
pub struct ConfirmCode {
    /// The six digits.
    pub code: String,
}

pub(crate) async fn confirm_totp(
    State(ctx): State<AppContext>,
    Extension(keys): Extension<SiteKeys>,
    session: Session<SessionPgPool>,
    user: SignedIn,
    headers: HeaderMap,
    Json(body): Json<ConfirmCode>,
) -> Result<StatusCode> {
    require_csrf(&session, &headers)?;
    let Some(secret) = session.get::<String>(SECRET_KEY) else {
        return Err(refuse(
            StatusCode::CONFLICT,
            "no_secret",
            "Start again: no new key is waiting",
        ));
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let step = matched_step(&secret, body.code.trim(), now);
    if step == 0 {
        return Err(code_refused());
    }
    keys.make_missing(&ctx.db).await.map_err(Error::wrap)?;
    let mut tx = ctx.db.begin().await?;
    let id = user_id(&mut tx, &user).await?;
    let encrypt = php_bool(
        &global(&mut tx, "database_encryption", "1")
            .await
            .map_err(Error::wrap)?,
    );
    let added = mfa::register_totp(
        &mut tx,
        &keys,
        id,
        &secret,
        encrypt,
        i64::try_from(step).unwrap_or(i64::MAX),
    )
    .await
    .map_err(Error::wrap)?;
    tx.commit().await?;
    session.remove(SECRET_KEY);
    if added {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(refuse(StatusCode::CONFLICT, "totp_exists", TOTP_EXISTS))
    }
}

/// Which registration to delete, and the password again.
#[derive(Deserialize)]
pub struct Delete {
    /// Its method.
    pub method: String,
    /// Its name.
    pub name: String,
    /// The user's password.
    pub password: String,
}

pub(crate) async fn delete(
    State(ctx): State<AppContext>,
    session: Session<SessionPgPool>,
    user: SignedIn,
    Peer(peer): Peer,
    headers: HeaderMap,
    Json(body): Json<Delete>,
) -> Result<StatusCode> {
    require_csrf(&session, &headers)?;
    if !confirm(&ctx, &user, &body.password, &client_of(peer, &headers)).await? {
        return Err(refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            "password_refused",
            "Invalid password.",
        ));
    }
    let mut conn = ctx.db.acquire().await?;
    let id = user_id(&mut conn, &user).await?;
    if mfa::delete(&mut conn, id, &body.method, &body.name)
        .await
        .map_err(Error::wrap)?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(refuse(
            StatusCode::NOT_FOUND,
            "not_found",
            "No such registration",
        ))
    }
}
