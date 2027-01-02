//! `openemr-first-user` as an operator runs it (`AC4.12`, `AC4.70`): what it
//! makes, what it says, and what it refuses. Uses a private database for each
//! test (W0.46).

mod common;
use common::Database;

use std::process::{Command, Output};

const PASSWORD: &str = "Synthetic-pass-1";
const PASSWORD_VAR: &str = "OPENEMR_FIRST_USER_PASSWORD";

/// The command with only these settings.
fn run(settings: &[(&str, &str)], args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_openemr-first-user"))
        .env_clear()
        // Keeps what the command covers counted (`cargo llvm-cov`).
        .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|file| ("LLVM_PROFILE_FILE", file)))
        .env("APP_ENV", "test")
        .envs(settings.iter().copied())
        .args(args)
        .output()
        .expect("run")
}

/// All it said, which must not have the password.
fn said(output: &Output) -> String {
    let all = [&output.stdout[..], &output.stderr[..]].concat();
    let all = String::from_utf8(all).expect("utf-8");
    assert!(!all.contains(PASSWORD), "{all}");
    all
}

/// The address of the database `pool` is connected to.
fn address(pool: &sqlx::PgPool) -> String {
    let server = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let (base, _) = server.rsplit_once('/').expect("a database in the URL");
    let options = pool.connect_options();
    format!("{base}/{}", options.get_database().expect("a name"))
}

async fn users(pool: &sqlx::PgPool) -> Vec<String> {
    sqlx::query_scalar("SELECT username FROM users WHERE active = 1 ORDER BY id")
        .fetch_all(pool)
        .await
        .expect("users")
}

#[test]
fn it_stops_before_the_database_without_a_password() {
    let output = run(&[("DB_URL", "postgres://u:hunter2@127.0.0.1:1/none")], &[]);
    assert!(!output.status.success());
    let said = said(&output);
    assert!(said.contains(PASSWORD_VAR), "{said}");
    assert!(!said.contains("hunter2"), "{said}");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn it_makes_one_first_user_and_no_second() {
    let (_database, pool) = Database::create().await;
    let url = address(&pool);
    let settings = [("DB_URL", url.as_str()), (PASSWORD_VAR, PASSWORD)];

    // A refused name leaves nothing behind.
    let output = run(&settings, &["--username", "ad min"]);
    assert!(!output.status.success());
    let told = said(&output);
    assert!(told.contains("Initial user is invalid"), "{told}");
    assert_eq!(users(&pool).await, Vec::<String>::new());

    let output = run(&settings, &["--username", "pat", "--last-name", "Lee"]);
    let told = said(&output);
    assert!(output.status.success(), "{told}");
    assert!(told.contains("Made the first user, pat"), "{told}");
    assert!(!told.contains("TOTP"), "{told}");
    let stored: String =
        sqlx::query_scalar("SELECT password FROM users_secure WHERE username = 'pat'")
            .fetch_one(&pool)
            .await
            .expect("hash");
    assert!(openemr_auth::verify(PASSWORD, &stored));

    let output = run(&settings, &["--username", "eve"]);
    assert!(!output.status.success());
    let told = said(&output);
    assert!(told.contains("there is already a user"), "{told}");
    assert_eq!(users(&pool).await, ["pat"]);
}

/// With `--totp` the secret is printed, and stored only encrypted.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn it_prints_a_totp_secret_it_stores_encrypted() {
    let (_database, pool) = Database::create().await;
    let url = address(&pool);
    let output = run(&[("DB_URL", &url), (PASSWORD_VAR, PASSWORD)], &["--totp"]);
    let told = said(&output);
    assert!(output.status.success(), "{told}");
    let secret = told
        .lines()
        .find_map(|line| line.strip_prefix("TOTP secret, shown once: "))
        .expect("a secret");
    assert!(
        told.lines()
            .any(|line| line.starts_with("otpauth://totp/") && line.contains(secret)),
        "{told}"
    );
    let stored: Vec<(String, String)> =
        sqlx::query_as("SELECT method, var1 FROM login_mfa_registrations")
            .fetch_all(&pool)
            .await
            .expect("registrations");
    let [(method, var1)] = stored.as_slice() else {
        panic!("one registration: {}", stored.len());
    };
    assert_eq!(method, "TOTP");
    assert!(!var1.is_empty() && !var1.contains(secret));
}
