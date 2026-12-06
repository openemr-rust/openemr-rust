//! Changing one's own password in PostgreSQL 19 (`AC4.51`–`AC4.53`).
//! Ignored by default; needs `OPENEMR_TEST_DATABASE_URL`. Works in a
//! transaction it rolls back.

use openemr_auth::rules::Rejection;
use openemr_auth::{Algorithm, Policy, hash, verify};
use openemr_db::login::{Client, settings};
use openemr_db::password::{Refusal, change_own, comb_uuid, expiry_warning};
use sqlx::PgPool;

const FIXTURE: &str = "
INSERT INTO users (id, username, active) VALUES (9501, 'ac4_pat', 1);
INSERT INTO users_secure (id, username, last_update_password, login_fail_counter)
  VALUES (9501, 'ac4_pat', LOCALTIMESTAMP(0) - interval '190 days', 2);
INSERT INTO api_token (user_id, token, revoked) VALUES ('placeholder', 'ac4-token', 0);
";

fn fast() -> Policy {
    Policy {
        algorithm: Algorithm::Bcrypt,
        bcrypt_cost: Some(4),
        argon2_memory: None,
        argon2_time: None,
        argon2_threads: None,
        sha512_rounds: 100_000,
    }
}

async fn assert_changed(conn: &mut sqlx::PgConnection) -> sqlx::types::Uuid {
    let (password, history1, history2, fails, uuid): (
        String,
        String,
        String,
        i32,
        sqlx::types::Uuid,
    ) = sqlx::query_as(
        "SELECT s.password, s.password_history1, s.password_history2, s.login_fail_counter, u.uuid
         FROM users_secure s JOIN users u ON u.id = s.id WHERE s.id = 9501",
    )
    .fetch_one(&mut *conn)
    .await
    .expect("row");
    assert!(verify("Brand-new-3", &password));
    assert!(
        verify("Old-pass-1", &history1),
        "the old password is remembered"
    );
    assert!(verify("Older-pass-2", &history2), "history shifts down");
    assert_eq!(fails, 0, "the failure counter is reset");
    let registered: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM uuid_registry WHERE uuid = $1 AND table_name = 'users'",
    )
    .bind(uuid)
    .fetch_one(&mut *conn)
    .await
    .expect("registry");
    assert_eq!(registered, 1, "the missing uuid was made and registered");

    uuid
}

async fn assert_tokens_revoked(
    conn: &mut sqlx::PgConnection,
    uuid: sqlx::types::Uuid,
    me: &Client,
    s: &openemr_db::login::Settings,
) {
    // Tokens naming the user are revoked.
    sqlx::query("INSERT INTO api_token (user_id, token, revoked) VALUES ($1, 'ac4-token-2', 0)")
        .bind(uuid.to_string())
        .execute(&mut *conn)
        .await
        .expect("token");
    let again = change_own(
        &mut *conn,
        "ac4_pat",
        "Default",
        "Brand-new-3",
        "Another-new-4",
        me,
        s,
    )
    .await
    .expect("change");
    assert_eq!(again, Ok(()));
    let revoked: i16 =
        sqlx::query_scalar("SELECT revoked FROM api_token WHERE token = 'ac4-token-2'")
            .fetch_one(&mut *conn)
            .await
            .expect("token");
    assert_eq!(revoked, 1);
    let untouched: i16 =
        sqlx::query_scalar("SELECT revoked FROM api_token WHERE token = 'ac4-token'")
            .fetch_one(&mut *conn)
            .await
            .expect("token");
    assert_eq!(untouched, 0, "another user's token stays");
}

async fn assert_logged(conn: &mut sqlx::PgConnection) {
    let logs: Vec<(String, i16)> =
        sqlx::query_as("SELECT event, success FROM log WHERE \"user\" = 'ac4_pat' ORDER BY id")
            .fetch_all(&mut *conn)
            .await
            .expect("log");
    assert_eq!(logs.len(), 7);
    assert!(logs.iter().all(|(event, _)| event == "password-change"));
    assert_eq!(logs.iter().filter(|(_, ok)| *ok == 1).count(), 2);
}

#[test]
fn comb_uuids_start_with_the_time() {
    let a = comb_uuid();
    std::thread::sleep(std::time::Duration::from_millis(2));
    let b = comb_uuid();
    assert!(a.as_bytes()[..6] < b.as_bytes()[..6], "ordered by time");
    assert_eq!(a.get_version_num(), 4);
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn a_user_changes_their_own_password_as_in_openemr() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    let mut tx = pool.begin().await.expect("begin");
    sqlx::raw_sql(FIXTURE)
        .execute(&mut *tx)
        .await
        .expect("fixture");
    sqlx::query("UPDATE users_secure SET password = $1, password_history1 = $2 WHERE id = 9501")
        .bind(hash(&fast(), "Old-pass-1").expect("hash"))
        .bind(hash(&fast(), "Older-pass-2").expect("hash"))
        .execute(&mut *tx)
        .await
        .expect("passwords");
    let mut s = settings(&mut tx).await.expect("settings");
    s.policy = fast();
    let me = Client {
        remote_addr: "192.0.2.50".to_owned(),
        forwarded_for: None,
    };
    let change = |current: &'static str, new: &'static str| (current, new);

    // In grace time: 190 days > 180, not yet past 180 + 30.
    assert!(
        expiry_warning(&mut tx, "ac4_pat", &s)
            .await
            .expect("warning")
    );

    for ((current, new), refusal) in [
        (change("wrong", "Brand-new-3"), Refusal::Incorrect),
        (
            change("Old-pass-1", "short"),
            Refusal::Rule(Rejection::TooShort),
        ),
        (
            change("Old-pass-1", "alllowercase1!"),
            Refusal::Rule(Rejection::Weak),
        ),
        (
            change("Old-pass-1", "Old-pass-1"),
            Refusal::Rule(Rejection::Reused),
        ),
        (
            change("Old-pass-1", "Older-pass-2"),
            Refusal::Rule(Rejection::Reused),
        ),
    ] {
        let out = change_own(&mut tx, "ac4_pat", "Default", current, new, &me, &s)
            .await
            .expect("change");
        assert_eq!(out, Err(refusal), "{new}");
    }
    let ok = change_own(
        &mut tx,
        "ac4_pat",
        "Default",
        "Old-pass-1",
        "Brand-new-3",
        &me,
        &s,
    )
    .await
    .expect("change");
    assert_eq!(ok, Ok(()));

    let uuid = assert_changed(&mut tx).await;
    assert!(
        !expiry_warning(&mut tx, "ac4_pat", &s)
            .await
            .expect("warning"),
        "a fresh password"
    );
    assert_tokens_revoked(&mut tx, uuid, &me, &s).await;
    assert_logged(&mut tx).await;
    tx.rollback().await.expect("rollback");
}
