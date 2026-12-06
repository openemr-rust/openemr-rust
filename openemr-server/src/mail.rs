//! Send the email queue over SMTP, as OpenEMR's `emailServiceRun` does
//! (AC4.65).

use std::time::Duration;

use lettre::message::{Mailbox, MultiPart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use openemr_db::email_queue::{self, Queued, Security, Settings};
use openemr_db::site_keys::SiteKeys;
use sqlx::PgPool;

/// How often the queue is sent: OpenEMR's `Email_Service` background
/// service runs every 2 minutes.
pub const INTERVAL: Duration = Duration::from_secs(120);

/// How long one SMTP exchange may take.
const SMTP_TIMEOUT: Duration = Duration::from_secs(30);

/// What a run did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Run {
    /// Emails sent.
    pub sent: usize,
    /// The email that failed, which ended the run, and why.
    pub failed: Option<(i64, String)>,
}

/// Send every unsent email, oldest first, each in its own transaction, and
/// stop at the first that fails, recording why on its row.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn run(pool: &PgPool, site: &SiteKeys) -> Result<Run, openemr_db::Error> {
    let mut outcome = Run::default();
    let mut conn = pool.acquire().await?;
    let ids = email_queue::unsent(&mut conn).await?;
    let Some(&first) = ids.first() else {
        return Ok(outcome);
    };
    let settings = match email_queue::settings(&mut conn, site).await? {
        Ok(settings) => settings,
        Err(reason) => {
            email_queue::failed(&mut conn, first, reason).await?;
            outcome.failed = Some((first, reason.to_owned()));
            return Ok(outcome);
        }
    };
    drop(conn);
    for id in ids {
        let mut tx = pool.begin().await?;
        let Some(queued) = email_queue::claim(&mut tx, id).await? else {
            continue;
        };
        match send(&settings, &queued).await {
            Ok(()) => {
                tx.commit().await?;
                outcome.sent += 1;
            }
            Err(why) => {
                tx.rollback().await?;
                let message = format!("Email sending failed: {why}");
                let mut conn = pool.acquire().await?;
                email_queue::failed(&mut conn, id, &message).await?;
                outcome.failed = Some((id, message));
                break;
            }
        }
    }
    Ok(outcome)
}

/// Run the queue every [`INTERVAL`], logging failures by id only: the
/// addresses and text may be patient information.
pub async fn every(pool: PgPool, site: SiteKeys, interval: Duration) {
    let mut ticks = tokio::time::interval(interval);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        match run(&pool, &site).await {
            Ok(Run {
                failed: Some((id, _)),
                ..
            }) => {
                tracing::error!(
                    email_queue_id = id,
                    "email not sent; see email_queue.error_message"
                );
            }
            Ok(_) => {}
            Err(error) => tracing::error!(%error, "email queue run failed"),
        }
    }
}

/// The message as `MyMailer` builds it: From and Reply-To the sender, To
/// the recipient, a text part and an HTML part.
///
/// # Errors
///
/// When an address does not parse or the message cannot be built.
pub fn message(queued: &Queued) -> Result<Message, String> {
    let sender: Mailbox = queued
        .sender
        .parse()
        .map_err(|e| format!("Invalid address: (From): {e}"))?;
    let recipient: Mailbox = queued
        .recipient
        .parse()
        .map_err(|e| format!("Invalid address: (to): {e}"))?;
    Message::builder()
        .from(sender.clone())
        .reply_to(sender)
        .to(recipient)
        .subject(queued.subject.clone())
        .multipart(MultiPart::alternative_plain_html(
            queued.text(),
            queued.html(),
        ))
        .map_err(|e| e.to_string())
}

/// The transport `emailMethod` sets up. With no `SMTP_SECURE`, STARTTLS is
/// still used when the server offers it, as `PHPMailer`'s `SMTPAutoTLS` does.
///
/// # Errors
///
/// When the TLS parameters cannot be made for the host.
pub fn transport(settings: &Settings) -> Result<AsyncSmtpTransport<Tokio1Executor>, String> {
    let parameters = TlsParameters::new(settings.host.clone()).map_err(|e| e.to_string())?;
    let tls = match settings.security {
        Security::None => Tls::Opportunistic(parameters),
        Security::Ssl => Tls::Wrapper(parameters),
        Security::StartTls => Tls::Required(parameters),
    };
    let mut builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&settings.host)
        .port(settings.port)
        .tls(tls)
        .timeout(Some(SMTP_TIMEOUT));
    if let Some((user, password)) = &settings.credentials {
        builder = builder.credentials(Credentials::new(user.clone(), password.clone()));
    }
    Ok(builder.build())
}

async fn send(settings: &Settings, queued: &Queued) -> Result<(), String> {
    let message = message(queued)?;
    transport(settings)?
        .send(message)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}
