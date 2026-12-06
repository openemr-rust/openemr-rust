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
