//! The TOTP second factor (AC4.58, AC4.59), live in a rolled-back
//! transaction.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use openemr_auth::cryptogen::{KeyPair, encrypt};
use openemr_auth::login::Limits;
use openemr_auth::totp::{PERIOD, base32_decode, code};
use openemr_db::login::Client;
use openemr_db::mfa::{check_totp, required};
use openemr_db::site_keys::SiteKeys;
use sqlx::{Connection as _, PgConnection};

const SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
const USER: i64 = 9701;

fn limits() -> Limits {
    Limits {
        user_max_failed: 3,
        user_reset_seconds: 900,
        ip_max_failed: 100,
        ip_reset_seconds: 900,
        clear_ip_on_success: false,
    }
}

fn client() -> Client {
    Client {
        remote_addr: "192.0.2.77".to_owned(),
        forwarded_for: None,
    }
}

/// A site with version 7 keys, and the user with two TOTP registrations:
/// "apple", whose secret does not decrypt, before "phone".
async fn fixture(conn: &mut PgConnection, site: &std::path::Path) -> SiteKeys {
    let methods = site.join("documents/logs_and_misc/methods");
    std::fs::create_dir_all(&methods).expect("methods");
    let database = KeyPair {
        encryption: vec![0x41; 32],
        authentication: vec![0x42; 32],
    };
    let drive = KeyPair {
        encryption: vec![0x51; 32],
        authentication: vec![0x52; 32],
    };
    for (name, key) in [
        ("sevena", &database.encryption),
        ("sevenb", &database.authentication),
    ] {
        sqlx::query!(
            r#"INSERT INTO "keys" ("name", "value") VALUES ($1, $2)"#,
            name,
            STANDARD.encode(key)
        )
        .execute(&mut *conn)
        .await
        .expect("key");
    }
    std::fs::write(
        methods.join("sevena"),
        encrypt(&drive.encryption, &database).expect("a"),
    )
    .expect("write");
    std::fs::write(
        methods.join("sevenb"),
        encrypt(&drive.authentication, &database).expect("b"),
    )
    .expect("write");
    sqlx::query!(
        "INSERT INTO users_secure (id, username) VALUES ($1, 'mfa_mo')",
        USER
    )
    .execute(&mut *conn)
    .await
    .expect("user");
    let broken = encrypt(
        SECRET.as_bytes(),
        &KeyPair {
            encryption: vec![1; 32],
            authentication: vec![2; 32],
        },
    )
    .expect("broken");
    let good = encrypt(SECRET.as_bytes(), &drive).expect("good");
    for (name, var1) in [("phone", good), ("apple", broken)] {
        sqlx::query!(
            "INSERT INTO login_mfa_registrations (user_id, name, method, var1) VALUES ($1, $2, 'TOTP', $3)",
            USER,
            name,
            var1
        )
        .execute(&mut *conn)
        .await
        .expect("registration");
    }
    SiteKeys::new(site)
}

async fn counters(conn: &mut PgConnection) -> (Option<i64>, Option<i64>, Option<i64>) {
    let user = sqlx::query_scalar!(
        "SELECT mfa_fail_counter FROM users_secure WHERE id = $1",
        USER
    )
    .fetch_one(&mut *conn)
    .await
    .expect("user counter");
    let ip = sqlx::query_scalar!(
        "SELECT mfa_login_fail_counter FROM ip_tracking WHERE ip_string = '192.0.2.77'"
    )
    .fetch_optional(&mut *conn)
    .await
    .expect("ip counter")
    .flatten();
    let step = sqlx::query_scalar!(
        "SELECT last_used_step FROM login_mfa_registrations WHERE user_id = $1 AND name = 'phone'",
        USER
    )
    .fetch_one(&mut *conn)
    .await
    .expect("step");
    (user, ip, step)
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn totp_codes_are_checked_and_used_once_as_in_openemr() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = PgConnection::connect(&url).await.expect("connect");
    let mut tx = conn.begin().await.expect("begin");
    let site = tempfile::tempdir().expect("tempdir");
    let keys = fixture(&mut tx, site.path()).await;
    let (me, lim) = (client(), limits());
    let key = base32_decode(SECRET).expect("key");
    let now = 1_800_000_000;
    let step = now / PERIOD;
    let at = |s: u64| code(&key, s);

    assert!(required(&mut tx, USER).await.expect("required"));
    assert!(!required(&mut tx, USER + 1).await.expect("not required"));

    // A wrong code counts for the user and the address.
    assert!(
        !check_totp(&mut tx, &keys, USER, "000000", &me, &lim, now)
            .await
            .expect("wrong")
    );
    assert_eq!(counters(&mut tx).await, (Some(1), Some(1), None));

    // The current code signs in, past the registration that does not decrypt.
    assert!(
        check_totp(&mut tx, &keys, USER, &at(step), &me, &lim, now)
            .await
            .expect("good")
    );
    assert_eq!(
        counters(&mut tx).await,
        (Some(1), Some(1), Some(i64::try_from(step).expect("step")))
    );

    // The same code again, and an earlier one still in the window, are replays.
    assert!(
        !check_totp(&mut tx, &keys, USER, &at(step), &me, &lim, now)
            .await
            .expect("replay")
    );
    assert!(
        !check_totp(&mut tx, &keys, USER, &at(step - 1), &me, &lim, now)
            .await
            .expect("a-b-a")
    );
    assert_eq!(counters(&mut tx).await.0, Some(3));

    // At the limit the user is blocked: a fresh valid code is refused and
    // not counted.
    assert!(
        !check_totp(&mut tx, &keys, USER, &at(step + 1), &me, &lim, now)
            .await
            .expect("blocked")
    );
    assert_eq!(
        counters(&mut tx).await,
        (Some(3), Some(3), Some(i64::try_from(step).expect("step")))
    );

    // Once the window has passed since the last failure, the counter resets.
    sqlx::query!("UPDATE users_secure SET mfa_last_fail = LOCALTIMESTAMP(0) - interval '901 seconds' WHERE id = $1", USER)
        .execute(&mut *tx)
        .await
        .expect("age");
    assert!(
        check_totp(&mut tx, &keys, USER, &at(step + 1), &me, &lim, now)
            .await
            .expect("after window")
    );
    assert_eq!(counters(&mut tx).await.0, Some(0));

    // The address has its own limit.
    let strict = Limits {
        ip_max_failed: 3,
        ..lim
    };
    assert!(
        !check_totp(
            &mut tx,
            &keys,
            USER,
            &at(step + 2),
            &me,
            &strict,
            now + PERIOD * 2
        )
        .await
        .expect("ip blocked")
    );
    tx.rollback().await.expect("rollback");
}

/// A TOTP secret OpenEMR's installer wrote under the user's password hash,
/// made by OpenEMR 8.6.0's own `PasswordBasedCrypto` (see
/// `openemr-auth/tests/fixtures/password-crypto-golden.php`).
const INSTALLER_HASH: &str = "$2y$12$abcdefghijklmnopqrstuuJ8yS3QG0n8ZbXyzZ3m5bE0V3k1d2e3W";
const INSTALLER_SECRET: &str = "007ZaRTPFMhxrZ7YX441ouo5sImegTWMrZjCnYMU4RYsTmBD3LmfAhSF30c9K292EFrrSrzDgB6tTAJxOzPFBqsWxoiBmRJpl0YLcdxCPSGobKFlJaqq7BvxXDrwftwyIPw2q2xehTsJ33L3AYfm3Lz6ZpqE3khNaUF4NLulhzS3SU=";

async fn installer_var1(tx: &mut PgConnection) -> String {
    sqlx::query_scalar!(
        "SELECT var1 FROM login_mfa_registrations WHERE user_id = $1 AND name = 'App Based 2FA'",
        USER
    )
    .fetch_one(tx)
    .await
    .expect("var1")
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_installer_secret_is_read_with_the_password_hash_and_moved_to_the_site_keys() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = PgConnection::connect(&url).await.expect("connect");
    let mut tx = conn.begin().await.expect("begin");
    let site = tempfile::tempdir().expect("tempdir");
    let keys = fixture(&mut tx, site.path()).await;
    sqlx::query!(
        "DELETE FROM login_mfa_registrations WHERE user_id = $1",
        USER
    )
    .execute(&mut *tx)
    .await
    .expect("clear");
    sqlx::query!(
        "INSERT INTO login_mfa_registrations (user_id, name, method, var1) VALUES ($1, 'App Based 2FA', 'TOTP', $2)",
        USER,
        INSTALLER_SECRET
    )
    .execute(&mut *tx)
    .await
    .expect("registration");
    let (me, lim) = (client(), limits());
    let key = base32_decode("JBSWY3DPEHPK3PXP").expect("key");
    let now = 1_800_000_000;
    let right = code(&key, now / PERIOD);

    // Without a password hash, the secret reads as nothing.
    assert!(
        !check_totp(&mut tx, &keys, USER, &right, &me, &lim, now)
            .await
            .expect("no hash")
    );
    assert_eq!(installer_var1(&mut tx).await, INSTALLER_SECRET);

    // With the hash, it is rewritten under the site's keys before the code
    // is checked, so even a wrong code leaves it moved.
    sqlx::query!(
        "UPDATE users_secure SET password = $1 WHERE id = $2",
        INSTALLER_HASH,
        USER
    )
    .execute(&mut *tx)
    .await
    .expect("hash");
    assert!(
        !check_totp(&mut tx, &keys, USER, "000000", &me, &lim, now)
            .await
            .expect("wrong")
    );
    let moved = installer_var1(&mut tx).await;
    assert_ne!(moved, INSTALLER_SECRET);
    assert_eq!(
        keys.decrypt_from_database(&mut tx, &moved)
            .await
            .expect("site keys read it"),
        b"JBSWY3DPEHPK3PXP"
    );
    assert!(
        check_totp(&mut tx, &keys, USER, &right, &me, &lim, now)
            .await
            .expect("right")
    );
    assert_eq!(installer_var1(&mut tx).await, moved, "written once");
    tx.rollback().await.expect("rollback");
}
