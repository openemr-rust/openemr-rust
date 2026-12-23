//! Sending the email queue (`AC4.65`) to a fake SMTP server on loopback.
//! The live test needs `OPENEMR_TEST_DATABASE_URL`; it commits, so it uses
//! its own globals and queue rows and removes them again.

use std::sync::{Arc, Mutex};

use base64::Engine as _;
use openemr_db::email_queue::{NOT_CONFIGURED, Queued};
use openemr_db::site_keys::SiteKeys;
use openemr_server::api_services::{Status, run_if_due};
use openemr_server::mail::{message, run};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::TcpListener;

const SENDER: &str = "ac65-sender@example.test";

/// The live tests share the queue and the mail settings, so they take turns
/// (CI runs the tests of one file in parallel).
static QUEUE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const CLEANUP: &str = "
DELETE FROM email_queue WHERE sender = 'ac65-sender@example.test';
DELETE FROM globals WHERE gl_name IN ('EMAIL_METHOD', 'SMTP_HOST', 'SMTP_PORT', 'SMTP_SECURE', 'SMTP_USER', 'SMTP_PASS', 'SMTP_AUTH_METHOD');
DELETE FROM keys WHERE name IN ('sevena', 'sevenb');
";

/// What the fake server was given in one connection.
#[derive(Clone, Debug, Default)]
struct Delivery {
    auth: Option<String>,
    recipients: Vec<String>,
    data: String,
}

/// An SMTP server that offers `AUTH PLAIN`, refuses any recipient whose
/// address starts with `refuse`, and keeps what it accepts.
async fn fake_smtp() -> (u16, Arc<Mutex<Vec<Delivery>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let deliveries = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&deliveries);
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let kept = Arc::clone(&kept);
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut lines = BufReader::new(read).lines();
                let mut delivery = Delivery::default();
                write.write_all(b"220 fake ESMTP\r\n").await.ok();
                while let Ok(Some(line)) = lines.next_line().await {
                    let upper = line.to_ascii_uppercase();
                    let reply: &[u8] = if upper.starts_with("EHLO") {
                        b"250-fake\r\n250 AUTH PLAIN\r\n"
                    } else if let Some(plain) = line.strip_prefix("AUTH PLAIN ") {
                        delivery.auth = Some(plain.to_owned());
                        b"235 ok\r\n"
                    } else if upper.starts_with("RCPT TO:") {
                        if upper.contains("<REFUSE") {
                            b"550 5.1.1 no such user\r\n"
                        } else {
                            delivery.recipients.push(line[8..].to_owned());
                            b"250 ok\r\n"
                        }
                    } else if upper == "DATA" {
                        write.write_all(b"354 go on\r\n").await.ok();
                        while let Ok(Some(data)) = lines.next_line().await {
                            if data == "." {
                                break;
                            }
                            delivery.data.push_str(&data);
                            delivery.data.push('\n');
                        }
                        kept.lock().expect("lock").push(delivery.clone());
                        b"250 queued\r\n"
                    } else if upper == "QUIT" {
                        write.write_all(b"221 bye\r\n").await.ok();
                        return;
                    } else {
                        b"250 ok\r\n"
                    };
                    write.write_all(reply).await.ok();
                }
            });
        }
    });
    (port, deliveries)
}

fn queued(body: &str) -> Queued {
    Queued {
        id: 1,
        sender: SENDER.to_owned(),
        recipient: "admin@example.test".to_owned(),
        subject: "Username Block Notification For OpenEMR Admin".to_owned(),
        body: body.to_owned(),
    }
}

#[test]
fn the_parts_are_rendered_as_the_system_notification_templates() {
    let mail = queued("Username 'a&b <c>' has been \"blocked\".");
    assert_eq!(
        mail.html(),
        "<html><body><div class='wrapper'>Username 'a&amp;b &lt;c&gt;' has been \"blocked\".</div></body></html>\n"
    );
    assert_eq!(
        mail.text(),
        "Username 'a&amp;b &lt;c&gt;' has been \"blocked\".\n"
    );
    let formatted = String::from_utf8(message(&mail).expect("message").formatted()).expect("utf8");
    for header in [
        "From: ac65-sender@example.test",
        "Reply-To: ac65-sender@example.test",
        "To: admin@example.test",
        "Subject: Username Block Notification For OpenEMR Admin",
        "multipart/alternative",
        "text/plain",
        "text/html",
    ] {
        assert!(formatted.contains(header), "{header} in {formatted}");
    }
    assert!(
        message(&Queued {
            sender: "not an address".to_owned(),
            ..mail
        })
        .is_err()
    );
}

async fn set_globals(pool: &sqlx::PgPool, values: &[(&str, &str)]) {
    for (name, value) in values {
        sqlx::query(
            "INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ($1, 0, $2)
             ON CONFLICT (gl_name, gl_index) DO UPDATE SET gl_value = EXCLUDED.gl_value",
        )
        .bind(name)
        .bind(value)
        .execute(pool)
        .await
        .expect("global");
    }
}

async fn enqueue(pool: &sqlx::PgPool, recipient: &str, body: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO email_queue (sender, recipient, subject, body, datetime_queued)
         VALUES ($1, $2, 'AC4.65', $3, LOCALTIMESTAMP(0)) RETURNING id",
    )
    .bind(SENDER)
    .bind(recipient)
    .bind(body)
    .fetch_one(pool)
    .await
    .expect("enqueue")
}

/// `(sent, error, error_message)` of a row.
async fn state(pool: &sqlx::PgPool, id: i64) -> (i16, i16, Option<String>) {
    sqlx::query_as("SELECT sent, error, error_message FROM email_queue WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .expect("state")
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn the_queue_is_sent_and_stops_at_a_failure() {
    let _turn = QUEUE.lock().await;
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    sqlx::raw_sql(CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    let site_dir = tempfile::tempdir().expect("site");
    let site = SiteKeys::new(site_dir.path());
    let (port, deliveries) = fake_smtp().await;

    // Incomplete settings: the first row records why, nothing is sent.
    set_globals(
        &pool,
        &[
            ("EMAIL_METHOD", "SMTP"),
            ("SMTP_HOST", "127.0.0.1"),
            ("SMTP_PORT", "0"),
        ],
    )
    .await;
    let first = enqueue(
        &pool,
        "admin@example.test",
        "Username 'a&b' has been blocked.",
    )
    .await;
    let refused = enqueue(&pool, "refuse@example.test", "second").await;
    let after = enqueue(&pool, "admin@example.test", "third").await;
    let outcome = run(&pool, &site).await.expect("run");
    assert_eq!(
        (outcome.sent, outcome.failed.clone()),
        (0, Some((first, NOT_CONFIGURED.to_owned())))
    );
    assert_eq!(
        state(&pool, first).await,
        (0, 1, Some(NOT_CONFIGURED.to_owned()))
    );

    // With a user, the password is read as decryptFromDatabase reads it.
    let mut conn = pool.acquire().await.expect("conn");
    let stored = site
        .encrypt_for_database(&mut conn, "smtp-secret", true)
        .await
        .expect("encrypt");
    drop(conn);
    let port_text = port.to_string();
    set_globals(
        &pool,
        &[
            ("SMTP_PORT", &port_text),
            ("SMTP_USER", "mailer"),
            ("SMTP_PASS", &stored),
        ],
    )
    .await;
    let outcome = run(&pool, &site).await.expect("run");
    assert_eq!(outcome.sent, 1);
    let (failed, why) = outcome.failed.expect("the refused recipient fails");
    assert_eq!(failed, refused);
    assert!(why.starts_with("Email sending failed: "), "{why}");
    assert_eq!(state(&pool, first).await.0, 1);
    let (sent, error, message) = state(&pool, refused).await;
    assert_eq!(
        (sent, error, message.as_deref()),
        (0, 1, Some(why.as_str()))
    );
    assert_eq!(
        state(&pool, after).await.0,
        0,
        "the run stops at the failure"
    );
    {
        let deliveries = deliveries.lock().expect("lock");
        assert_eq!(deliveries.len(), 1);
        let plain = base64::engine::general_purpose::STANDARD
            .decode(deliveries[0].auth.as_deref().expect("signed in"))
            .expect("base64");
        assert_eq!(plain, b"\0mailer\0smtp-secret");
        assert_eq!(deliveries[0].recipients, ["<admin@example.test>"]);
        assert!(
            deliveries[0]
                .data
                .contains("Username 'a&amp;b' has been blocked."),
            "{}",
            deliveries[0].data
        );
    }

    // Once the bad row is gone, the rest is sent; sent rows are not resent.
    sqlx::query("DELETE FROM email_queue WHERE id = $1")
        .bind(refused)
        .execute(&pool)
        .await
        .expect("delete");
    let outcome = run(&pool, &site).await.expect("run");
    assert_eq!((outcome.sent, outcome.failed), (1, None));
    assert_eq!(state(&pool, after).await.0, 1);
    assert_eq!(deliveries.lock().expect("lock").len(), 2);

    sqlx::raw_sql(CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn the_loop_obeys_the_service_row() {
    let _turn = QUEUE.lock().await;
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    sqlx::raw_sql(CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    let site_dir = tempfile::tempdir().expect("site");
    let site = SiteKeys::new(site_dir.path());
    // No usable settings: a run shows itself by recording why on the row.
    let row = enqueue(&pool, "admin@example.test", "synthetic").await;
    let run = async || {
        run_if_due(&pool, &site, "Email_Service")
            .await
            .expect("run")
    };
    let due = |active: i16| {
        sqlx::query(
            "UPDATE background_services SET active = $1, execute_interval = 2, running = 0,
             lock_expires_at = NULL, next_run = '2001-01-01 00:00:00' WHERE name = 'Email_Service'",
        )
        .bind(active)
        .execute(&pool)
    };

    due(0).await.expect("off");
    assert_eq!(run().await, Some(Status::Skipped));
    assert_eq!(state(&pool, row).await.1, 0, "nothing while it is off");

    due(1).await.expect("on");
    assert_eq!(run().await, Some(Status::Executed));
    assert_eq!(state(&pool, row).await.1, 1);
    assert_eq!(run().await, Some(Status::NotDue), "until its interval ends");

    due(1).await.expect("restore");
    sqlx::raw_sql(CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
}
