//! Login against PostgreSQL 19 (`AC4.37`–`AC4.40`). Ignored by default;
//! needs `OPENEMR_TEST_DATABASE_URL`. The test works in a transaction it
//! rolls back.

use base64::Engine as _;
use openemr_auth::login::{Failure, Mode};
use openemr_auth::{Algorithm, Policy, hash};
use openemr_db::audit::Entry;
use openemr_db::login::{Client, attempt, php_int, settings};
use sqlx::PgPool;

/// Lena (good), Otto (password 211 days old), Ines (inactive), all in the
/// default `clin` group (12); and a limit of two failures per user.
const FIXTURE: &str = "INSERT INTO users (id, username, active) VALUES (9301, 'lena', 1), (9302, 'otto', 1), (9303, 'ines', 0);
INSERT INTO groups (name, \"user\") VALUES ('Default', 'lena'), ('Default', 'otto'), ('Default', 'ines');
INSERT INTO gacl_aro (id, section_value, value, name) VALUES
(9301, 'users', 'lena', 'Lena'), (9302, 'users', 'otto', 'Otto'), (9303, 'users', 'ines', 'Ines');
INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9301), (12, 9302), (12, 9303);
INSERT INTO users_secure (id, username, password, last_update_password) VALUES
(9301, 'lena', NULL, LOCALTIMESTAMP(0)),
(9302, 'otto', NULL, LOCALTIMESTAMP(0) - interval '211 days'),
(9303, 'ines', NULL, LOCALTIMESTAMP(0));
INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ('password_max_failed_logins', 0, '2'), ('patient_reminder_sender_email', 0, 'emr@example.org'), ('practice_return_email_path', 0, 'admin@example.org')
ON CONFLICT (gl_name, gl_index) DO UPDATE SET gl_value = EXCLUDED.gl_value;";

fn assert_settings(s: &openemr_db::login::Settings) {
    assert_eq!(
        s.limits.user_max_failed, 2,
        "a globals row overrides the default"
    );
    assert_eq!(
        s.limits.ip_max_failed, 100,
        "OpenEMR's default without a row"
    );
    assert_eq!(s.expiration_days, 180);
}

fn client(addr: &str) -> Client {
    Client {
        remote_addr: addr.to_owned(),
        forwarded_for: None,
    }
}

fn old_policy() -> Policy {
    Policy {
        algorithm: Algorithm::Bcrypt,
        bcrypt_cost: Some(5),
        argon2_memory: None,
        argon2_time: None,
        argon2_threads: None,
        sha512_rounds: 100_000,
    }
}

async fn assert_one_block_notice(conn: &mut sqlx::PgConnection) {
    let notices: Vec<(String, String)> = sqlx::query_as(
        "SELECT subject, body FROM email_queue WHERE recipient = 'admin@example.org' AND sent = 0 ORDER BY id",
    )
    .fetch_all(&mut *conn)
    .await
    .expect("queue");
    assert_eq!(
        notices,
        [(
            "Username Block Notification For OpenEMR Admin".to_owned(),
            "Username 'lena' has been temporarily blocked.".to_owned()
        )],
        "one notice for the one block (AC4.50)"
    );
}

async fn assert_lenas_audit_rows(conn: &mut sqlx::PgConnection) {
    // Every attempt left an audit row whose checksum OpenEMR's tamper
    // report would accept (AU5.1-AU5.4).
    let rows: Vec<(String, String, String, String, i16, String)> = sqlx::query_as(
        r#"SELECT to_char(l.date, 'YYYY-MM-DD HH24:MI:SS'), l.event, l.groupname, l.comments, l.success, c.checksum
           FROM log l JOIN log_comment_encrypt c ON c.log_id = l.id
           WHERE l."user" = 'lena' ORDER BY l.id"#,
    )
    .fetch_all(&mut *conn)
    .await
    .expect("log rows");
    let comments: Vec<String> = rows
        .iter()
        .map(|r| {
            String::from_utf8(
                base64::engine::general_purpose::STANDARD
                    .decode(&r.3)
                    .expect("base64"),
            )
            .expect("utf-8")
        })
        .collect();
    assert_eq!(
        comments,
        [
            "success: 198.51.100.7",
            "failure: 198.51.100.7. user password incorrect",
            "failure: 198.51.100.7. user password incorrect",
            "failure: 198.51.100.7. user exceeded maximum number of failed logins",
            "Auth failure: 203.0.113.9. user password incorrect",
        ]
    );
    for (date, event, group, stored, success, checksum) in &rows {
        let mut entry = Entry::new_event(date, event, "lena", group, *success == 1, "");
        entry.comments.clone_from(stored);
        assert_eq!(&entry.checksum(), checksum);
    }
}

#[test]
fn globals_are_read_as_php_casts_them() {
    assert_eq!(php_int("20"), 20);
    assert_eq!(php_int(" 7 days"), 7);
    assert_eq!(php_int("-3"), -3);
    assert_eq!(php_int("DEFAULT"), 0);
    assert_eq!(php_int(""), 0);
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn logins_count_lock_rehash_and_expire_as_in_openemr() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL")
        .expect("OPENEMR_TEST_DATABASE_URL names a disposable PostgreSQL 19 database");
    let pool = PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    let mut tx = pool.begin().await.expect("begin");
    let old = hash(&old_policy(), "s3cret!").expect("hash");
    sqlx::raw_sql(FIXTURE)
        .execute(&mut *tx)
        .await
        .expect("fixture");
    sqlx::query("UPDATE users_secure SET password = $1 WHERE id IN (9301, 9302, 9303)")
        .bind(&old)
        .execute(&mut *tx)
        .await
        .expect("passwords");
    let s = settings(&mut tx).await.expect("settings");
    assert_settings(&s);

    let ip = &client("198.51.100.7");
    // A good login with an outdated hash: rehashed, counters reset.
    let ok = attempt(&mut tx, Mode::Login, "lena", "s3cret!", ip, &s)
        .await
        .expect("login");
    assert_eq!(ok.failure, None);
    let stored: Option<String> =
        sqlx::query_scalar("SELECT password FROM users_secure WHERE id = 9301")
            .fetch_one(&mut *tx)
            .await
            .expect("password");
    let stored = stored.expect("a password");
    assert!(
        stored.starts_with("$2y$12$"),
        "rehashed at PHP's default cost: {stored}"
    );
    assert!(openemr_auth::verify("s3cret!", &stored));

    // Usernames compare byte for byte.
    let upper = attempt(&mut tx, Mode::Login, "LENA", "s3cret!", ip, &s)
        .await
        .expect("login");
    assert_eq!(upper.failure, Some(Failure::NoUser));

    // Two wrong passwords lock the account; the right one is then refused.
    for _ in 0..2 {
        let wrong = attempt(&mut tx, Mode::Login, "lena", "nope", ip, &s)
            .await
            .expect("login");
        assert_eq!(wrong.failure, Some(Failure::WrongPassword));
    }
    let locked = attempt(&mut tx, Mode::Login, "lena", "s3cret!", ip, &s)
        .await
        .expect("login");
    assert_eq!(locked.failure, Some(Failure::UserLocked));
    let (count, total, emailed): (Option<i32>, Option<i64>, Option<i16>) = sqlx::query_as(
        "SELECT login_fail_counter, total_login_fail_counter, auto_block_emailed FROM users_secure WHERE id = 9301",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("counters");
    assert_eq!((count, total, emailed), (Some(3), Some(3), Some(1)));

    // Inactive and expired users; the e-sign mode counts nothing.
    let inactive = attempt(&mut tx, Mode::Login, "ines", "s3cret!", ip, &s)
        .await
        .expect("login");
    assert_eq!(inactive.failure, Some(Failure::Inactive));
    let expired = attempt(&mut tx, Mode::Login, "otto", "s3cret!", ip, &s)
        .await
        .expect("login");
    assert_eq!(
        expired.failure,
        Some(Failure::Expired),
        "211 days > 180 + 30"
    );
    let (ip_count, ip_total): (Option<i64>, Option<i64>) = sqlx::query_as(
        "SELECT ip_login_fail_counter, total_ip_login_fail_counter FROM ip_tracking WHERE ip_string = $1",
    )
    .bind(&ip.remote_addr)
    .fetch_one(&mut *tx)
    .await
    .expect("ip row");
    // The first success cleared the address (clear_ip_counter_on_auth_success
    // defaults on); then LENA, two wrong, locked, inactive, expired.
    assert_eq!((ip_count, ip_total), (Some(6), Some(6)));
    let esign = attempt(
        &mut tx,
        Mode::Other,
        "lena",
        "nope",
        &client("203.0.113.9"),
        &s,
    )
    .await
    .expect("auth");
    assert_eq!(esign.failure, Some(Failure::WrongPassword));
    let untracked: Option<i64> =
        sqlx::query_scalar("SELECT id FROM ip_tracking WHERE ip_string = '203.0.113.9'")
            .fetch_optional(&mut *tx)
            .await
            .expect("query");
    assert_eq!(untracked, None, "re-entering a password records no address");

    assert_lenas_audit_rows(&mut tx).await;
    assert_one_block_notice(&mut tx).await;
    tx.rollback().await.expect("rollback");
}

/// Nora, in the default `clin` group, with her password to be set.
const NORA: &str = "INSERT INTO users (id, username, active) VALUES (9311, 'nora', 1);
INSERT INTO groups (name, \"user\") VALUES ('Default', 'nora');
INSERT INTO gacl_aro (id, section_value, value, name) VALUES (9311, 'users', 'nora', 'Nora');
INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9311);
INSERT INTO users_secure (id, username, password, last_update_password) VALUES (9311, 'nora', NULL, LOCALTIMESTAMP(0));";

/// An address that guesses is refused whatever it sends next, others are
/// not, and the administrator is told once (`AC4.31`–`AC4.33`, `AC4.50`).
#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn an_address_that_guesses_is_blocked_and_reported_once() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL")
        .expect("OPENEMR_TEST_DATABASE_URL names a disposable PostgreSQL 19 database");
    let pool = PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    let mut tx = pool.begin().await.expect("begin");
    sqlx::raw_sql(NORA).execute(&mut *tx).await.expect("nora");
    sqlx::query("UPDATE users_secure SET password = $1 WHERE id = 9311")
        .bind(hash(&old_policy(), "s3cret!").expect("hash"))
        .execute(&mut *tx)
        .await
        .expect("password");
    let mut s = settings(&mut tx).await.expect("settings");
    s.limits.ip_max_failed = 2;
    s.limits.ip_reset_seconds = 3600;
    s.notice_sender = "emr@example.org".to_owned();
    s.notice_recipient = "block-notices@example.org".to_owned();

    // The header is the client's to write, so it never picks the counter.
    let from = |forwarded: &str| Client {
        remote_addr: "198.51.100.40".to_owned(),
        forwarded_for: Some(forwarded.to_owned()),
    };
    let elsewhere = client("198.51.100.41");
    let nora = async |tx: &mut sqlx::PgConnection, from: &Client, s: &_| {
        attempt(tx, Mode::Login, "nora", "s3cret!", from, s)
            .await
            .expect("login")
            .failure
    };
    for (name, forwarded) in [("nobody", "10.0.0.1"), ("no one", "10.0.0.2")] {
        let guess = attempt(&mut tx, Mode::Login, name, "x", &from(forwarded), &s)
            .await
            .expect("login");
        assert_eq!(guess.failure, Some(Failure::NoUser));
    }
    // The right password is refused too, and the notice is sent once.
    for _ in 0..2 {
        let refused = nora(&mut tx, &from("<b>10.0.0.3"), &s).await;
        assert_eq!(refused, Some(Failure::IpLocked));
    }
    let notices: Vec<(String, String)> = sqlx::query_as(
        "SELECT subject, body FROM email_queue WHERE recipient = 'block-notices@example.org'",
    )
    .fetch_all(&mut *tx)
    .await
    .expect("queue");
    assert_eq!(
        notices,
        [(
            "IP Address Block Notification For OpenEMR Admin".to_owned(),
            "IP address '198.51.100.40 (&lt;b&gt;10.0.0.3)' has been temporarily blocked."
                .to_owned()
        )]
    );
    assert_eq!(nora(&mut tx, &elsewhere, &s).await, None);

    // Once the window has passed, the address may try again.
    sqlx::query("UPDATE ip_tracking SET ip_last_login_fail = LOCALTIMESTAMP(0) - interval '3602 seconds' WHERE ip_string = '198.51.100.40'")
        .execute(&mut *tx)
        .await
        .expect("an hour later");
    assert_eq!(nora(&mut tx, &from(""), &s).await, None);

    // Blocked by hand, it is refused with no failure counted, but only
    // while the limit is on.
    sqlx::query("UPDATE ip_tracking SET ip_force_block = 1 WHERE ip_string = '198.51.100.40'")
        .execute(&mut *tx)
        .await
        .expect("blocked by hand");
    let by_hand = nora(&mut tx, &from(""), &s).await;
    assert_eq!(by_hand, Some(Failure::IpForceBlocked));
    s.limits.ip_max_failed = 0;
    assert_eq!(nora(&mut tx, &from(""), &s).await, None);
    tx.rollback().await.expect("rollback");
}
