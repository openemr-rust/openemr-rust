//! The health probes, through the service's own router (`OS1.2`).

use axa::config::Config;
use axa::{AppContext, Environment};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use sqlx::postgres::PgPoolOptions;
use std::time::Duration;
use tower::ServiceExt as _;

/// A router whose database is unreachable: nothing listens on port 1.
fn router_with_unreachable_database() -> axum::Router {
    let config = Config::from_lookup(&Environment::Test, &openemr_server::defaults(), |_| None)
        .expect("test configuration");
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy("postgres://openemr:unused@127.0.0.1:1/openemr_test")
        .expect("lazy pool");
    let ctx = AppContext::new(Environment::Test, pool, config);
    openemr_server::router(ctx, None, None).expect("router")
}

async fn status(router: axum::Router, path: &str) -> StatusCode {
    router
        .oneshot(Request::get(path).body(Body::empty()).expect("request"))
        .await
        .expect("response")
        .status()
}

#[tokio::test]
async fn liveness_answers_while_the_database_is_down() {
    assert_eq!(
        status(router_with_unreachable_database(), "/_health/live").await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn readiness_fails_while_the_database_is_down() {
    assert_eq!(
        status(router_with_unreachable_database(), "/_health/ready").await,
        StatusCode::SERVICE_UNAVAILABLE
    );
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn readiness_passes_with_a_live_postgresql_19() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let config = Config::from_lookup(&Environment::Test, &openemr_server::defaults(), |_| None)
        .expect("test configuration");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    openemr_db::check_server(&pool)
        .await
        .expect("PostgreSQL 19");
    let router =
        openemr_server::router(AppContext::new(Environment::Test, pool, config), None, None)
            .expect("router");
    assert_eq!(status(router, "/_health/ready").await, StatusCode::OK);
}

#[tokio::test]
async fn the_binary_probes_liveness_and_readiness_without_curl() {
    // OS1.12
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router_with_unreachable_database()).await;
    });

    let port_str = port.to_string();
    let live = tokio::task::spawn_blocking(move || {
        std::process::Command::new(env!("CARGO_BIN_EXE_openemr-server"))
            .env("BINDING", "192.0.2.1") // OS1.12 probes loopback even with an explicit bind.
            .args(["health", "--port", &port_str])
            .output()
            .expect("run live probe")
    })
    .await
    .expect("join");
    assert!(
        live.status.success(),
        "live probe failed: {}{}",
        String::from_utf8_lossy(&live.stdout),
        String::from_utf8_lossy(&live.stderr)
    );

    let port_str = port.to_string();
    let ready = tokio::task::spawn_blocking(move || {
        std::process::Command::new(env!("CARGO_BIN_EXE_openemr-server"))
            .args(["health", "--ready", "--port", &port_str])
            .output()
            .expect("run ready probe")
    })
    .await
    .expect("join");
    assert!(
        !ready.status.success(),
        "ready probe should fail when database is unreachable"
    );

    let bad = tokio::task::spawn_blocking(|| {
        std::process::Command::new(env!("CARGO_BIN_EXE_openemr-server"))
            .arg("--not-a-flag")
            .output()
            .expect("run bad flag")
    })
    .await
    .expect("join");
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("usage: openemr-server"));

    server.abort();
}
