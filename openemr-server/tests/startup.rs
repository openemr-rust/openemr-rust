//! The service started as an operator starts it, on an empty database
//! (`OS1.2`, `OS1.5`). Uses a private database (W0.46).
#![cfg(unix)]

mod common;
use common::Database;

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The service, killed if the test ends before it does.
struct Service(Child);

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Service {
    /// Whether it ended well, once it has, within a minute.
    fn ended(&mut self) -> bool {
        let start = Instant::now();
        loop {
            if let Some(status) = self.0.try_wait().expect("wait") {
                return status.success();
            }
            assert!(start.elapsed() < Duration::from_secs(60), "still running");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

async fn tables(pool: &sqlx::PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM pg_tables WHERE schemaname = 'public'")
        .fetch_one(pool)
        .await
        .expect("tables")
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_empty_database_is_migrated_only_when_allowed() {
    let (_database, pool) = Database::create().await;
    sqlx::raw_sql("DROP SCHEMA public CASCADE; CREATE SCHEMA public")
        .execute(&pool)
        .await
        .expect("empty");
    let server = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let (base, _) = server.rsplit_once('/').expect("a database in the URL");
    let options = pool.connect_options();
    let url = format!("{base}/{}", options.get_database().expect("a name"));
    let site = tempfile::tempdir().expect("site");
    // A port that was free a moment ago.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a port")
        .port()
        .to_string();
    let start = |migrate: &str| {
        let child = Command::new(env!("CARGO_BIN_EXE_openemr-server"))
            .env_clear()
            // Keeps what the command covers counted (`cargo llvm-cov`).
            .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|file| ("LLVM_PROFILE_FILE", file)))
            .env("APP_ENV", "test")
            .env("DB_URL", &url)
            .env("DB_AUTO_MIGRATE", migrate)
            .env("BINDING", "127.0.0.1")
            .env("PORT", &port)
            .env("OPENEMR_SITE_DIR", site.path())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start");
        Service(child)
    };

    assert!(!start("false").ended(), "it has no schema to serve");
    assert_eq!(tables(&pool).await, 0, "nothing was made");

    let mut service = start("true");
    let lookup = |name: &str| match name {
        "BINDING" => Some("127.0.0.1".to_owned()),
        "PORT" => Some(port.clone()),
        _ => None,
    };
    let begun = Instant::now();
    while openemr_server::probe_health(true, None, &lookup)
        .await
        .is_err()
    {
        assert!(service.0.try_wait().expect("wait").is_none(), "it stopped");
        assert!(begun.elapsed() < Duration::from_secs(120), "never ready");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let applied: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success")
        .fetch_one(&pool)
        .await
        .expect("migrations");
    let known = openemr_db::MIGRATOR
        .iter()
        .filter(|m| !m.migration_type.is_down_migration())
        .count();
    assert_eq!(usize::try_from(applied), Ok(known));

    // Told to stop, as a container runtime tells it, it ends well.
    let told = Command::new("kill")
        .args(["-TERM", &service.0.id().to_string()])
        .status()
        .expect("kill");
    assert!(told.success());
    assert!(service.ended(), "a clean stop");
}
