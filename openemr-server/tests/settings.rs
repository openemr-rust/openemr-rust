//! What the service itself does with its environment (`OS1.3`).

use std::process::Command;

/// Run the service with only these settings, which must stop it, and give
/// what it said.
fn refused(settings: &[(&str, &str)]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_openemr-server"))
        .env_clear()
        // Keeps what the command covers counted (`cargo llvm-cov`).
        .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|file| ("LLVM_PROFILE_FILE", file)))
        .envs(settings.iter().copied())
        .output()
        .expect("run");
    assert!(!output.status.success(), "{settings:?}");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Nothing listens on port 1, so a start that is not refused fails there.
const NOWHERE: &str = "postgres://openemr:hunter2@127.0.0.1:1/openemr?sslmode=verify-full";

#[test]
fn production_does_not_start_on_an_invalid_setting() {
    let production = ("APP_ENV", "production");
    let said = refused(&[production]);
    assert!(said.contains("DB_URL is required"), "{said}");

    // sqlx's name for the database is not the service's.
    let said = refused(&[production, ("DATABASE_URL", NOWHERE)]);
    assert!(said.contains("DATABASE_URL"), "{said}");
    assert!(!said.contains("hunter2"), "{said}");

    for setting in [("PORT", "12x"), ("HTTP_HSTS", "tru")] {
        let said = refused(&[production, ("DB_URL", NOWHERE), setting]);
        assert!(said.contains(setting.0), "{said}");
        assert!(!said.contains("hunter2"), "{said}");
    }

    // OS1.3, CP14.15: both direct and *_FILE set stops startup without quoting secrets.
    let said = refused(&[
        production,
        ("DB_URL", NOWHERE),
        ("DB_URL_FILE", "/nonexistent/db_url"),
    ]);
    assert!(said.contains("DB_URL"), "{said}");
    assert!(said.contains("DB_URL_FILE"), "{said}");
    assert!(!said.contains("hunter2"), "{said}");
}
