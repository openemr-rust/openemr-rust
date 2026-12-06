//! The email queue as OpenEMR's `MyMailer` keeps it (AC4.65): rows in
//! `email_queue`, the mail settings from `globals`. Sending is the
//! server's (`openemr-server` `mail`).

use sqlx::{PgConnection, Postgres, Transaction};

use crate::Error;
use crate::login::{global, php_text};
use crate::site_keys::SiteKeys;

/// How to reach the SMTP server: `SMTP_SECURE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    /// `''`: plain SMTP.
    None,
    /// `ssl`: TLS from the first byte.
    Ssl,
    /// `tls`: STARTTLS.
    StartTls,
}

/// The SMTP settings, as `emailMethod` reads them.
#[derive(Clone, PartialEq, Eq)]
pub struct Settings {
    /// `SMTP_HOST`.
    pub host: String,
    /// `SMTP_PORT`.
    pub port: u16,
    /// `SMTP_SECURE`.
    pub security: Security,
    /// `SMTP_USER` and the decrypted `SMTP_PASS`, when `SMTP_USER` is set
    /// (OpenEMR's `SMTP_Auth`).
    pub credentials: Option<(String, String)>,
}

impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("security", &self.security)
            .field(
                "credentials",
                &self
                    .credentials
                    .as_ref()
                    .map(|(user, _)| (user, "<redacted>")),
            )
            .finish()
    }
}

/// OpenEMR's error text when the mail settings are incomplete.
pub const NOT_CONFIGURED: &str = "Email method not configured";
/// Ours, when `EMAIL_METHOD` or `SMTP_AUTH_METHOD` names a way this port
/// does not send (PHP `mail()`, sendmail, Microsoft 365 OAuth).
pub const NOT_SUPPORTED: &str = "Email method not supported";

/// The settings, or why mail cannot be sent (`isConfigured`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn settings(
    conn: &mut PgConnection,
    site: &SiteKeys,
) -> Result<Result<Settings, &'static str>, Error> {
    if global(conn, "EMAIL_METHOD", "SMTP").await? != "SMTP"
        || global(conn, "SMTP_AUTH_METHOD", "password").await? != "password"
    {
        return Ok(Err(NOT_SUPPORTED));
    }
    let host = global(conn, "SMTP_HOST", "localhost").await?;
    let port = global(conn, "SMTP_PORT", "25").await?;
    let Ok(port) = port.trim().parse::<u16>() else {
        return Ok(Err(NOT_CONFIGURED));
    };
    if host.is_empty() || port == 0 {
        return Ok(Err(NOT_CONFIGURED));
    }
    let security = match global(conn, "SMTP_SECURE", "").await?.as_str() {
        "ssl" => Security::Ssl,
        "tls" => Security::StartTls,
        _ => Security::None,
    };
    let user = global(conn, "SMTP_USER", "").await?;
    let credentials = if user.is_empty() {
        None
    } else {
        let stored = global(conn, "SMTP_PASS", "").await?;
        if stored.is_empty() {
            return Ok(Err(NOT_CONFIGURED));
        }
        match site
            .decrypt_from_database(conn, &stored)
            .await
            .map(String::from_utf8)
        {
            Ok(Ok(password)) => Some((user, password)),
            _ => return Ok(Err(NOT_CONFIGURED)),
        }
    };
    Ok(Ok(Settings {
        host,
        port,
        security,
        credentials,
    }))
}

/// A queued email.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Queued {
    /// `email_queue.id`.
    pub id: i64,
    /// From and Reply-To.
    pub sender: String,
    /// To.
    pub recipient: String,
    /// Subject.
    pub subject: String,
    /// The plain message, as queued.
    pub body: String,
}

impl Queued {
    /// The HTML part, as `emails/system/system-notification.html.twig`
    /// renders it (autoescape off; `text` is `htmlspecialchars` with
    /// `ENT_NOQUOTES`).
    #[must_use]
    pub fn html(&self) -> String {
        format!(
            "<html><body><div class='wrapper'>{}</div></body></html>\n",
            php_text(&self.body)
        )
    }

    /// The text part, as `system-notification.text.twig` renders it.
    #[must_use]
    pub fn text(&self) -> String {
        format!("{}\n", php_text(&self.body))
    }
}

/// The ids of unsent, untemplated emails, oldest first. Templated rows
/// (`template_name`) are not yet sent (AC4.65).
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn unsent(conn: &mut PgConnection) -> Result<Vec<i64>, Error> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM email_queue WHERE sent = 0 AND template_name IS NULL ORDER BY id"
    )
    .fetch_all(conn)
    .await?)
}

/// Take one email to send: lock it, skip it when another worker holds it
/// or has sent it, and mark it sent in `tx`. Commit `tx` once it is sent;
/// roll back when it fails.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn claim(tx: &mut Transaction<'_, Postgres>, id: i64) -> Result<Option<Queued>, Error> {
    let row = sqlx::query!(
        r#"SELECT sender, recipient, subject, body FROM email_queue
           WHERE id = $1 AND sent = 0 FOR UPDATE SKIP LOCKED"#,
        id
    )
    .fetch_optional(&mut **tx)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    sqlx::query!(
        "UPDATE email_queue SET sent = 1, datetime_sent = date_trunc('second', localtimestamp) WHERE id = $1",
        id
    )
    .execute(&mut **tx)
    .await?;
    Ok(Some(Queued {
        id,
        sender: row.sender.unwrap_or_default(),
        recipient: row.recipient.unwrap_or_default(),
        subject: row.subject.unwrap_or_default(),
        body: row.body.unwrap_or_default(),
    }))
}

/// Record why an email was not sent, leaving it unsent.
///
/// # Errors
///
/// [`Error::Sqlx`] when the database fails.
pub async fn failed(conn: &mut PgConnection, id: i64, message: &str) -> Result<(), Error> {
    sqlx::query!(
        r#"UPDATE email_queue SET sent = 0, datetime_sent = NULL, error = 1, error_message = $2,
           datetime_error = date_trunc('second', localtimestamp) WHERE id = $1"#,
        id,
        message
    )
    .execute(conn)
    .await?;
    Ok(())
}
