//! An event is written whatever becomes of its request (`AU5.19`,
//! `AU5.21`), through the authorization server's own audit layer.

use axa::config::Config;
use axa::{AppContext, Environment};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use tower::ServiceExt as _;

const URL: &str = "/oauth2/default/au519-panics";

async fn forget(pool: &sqlx::PgPool) {
    let logs: Vec<i64> =
        sqlx::query_scalar("DELETE FROM api_log WHERE request_url = $1 RETURNING log_id::int8")
            .bind(URL)
            .fetch_all(pool)
            .await
            .expect("api_log");
    for sql in [
        "DELETE FROM log_comment_encrypt WHERE log_id = ANY($1)",
        "DELETE FROM log WHERE id = ANY($1)",
    ] {
        sqlx::query(sql).bind(&logs).execute(pool).await.expect(sql);
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_request_that_panics_is_answered_and_audited() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    forget(&pool).await;
    let config = Config::from_lookup(&Environment::Test, &openemr_server::defaults(), |_| None)
        .expect("test configuration");
    let ctx = AppContext::new(Environment::Test, pool.clone(), config);
    let panics = || async {
        assert!(std::hint::black_box(false), "a test's own panic");
    };
    let app: axum::Router =
        axum::Router::new()
            .route(URL, get(panics))
            .layer(axum::middleware::from_fn_with_state(
                ctx,
                openemr_server::api_log::oauth,
            ));
    let answer = app
        .oneshot(Request::get(URL).body(Body::empty()).expect("request"))
        .await
        .expect("answer");
    assert_eq!(answer.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let rows: Vec<(String, i64)> =
        sqlx::query_as("SELECT method::text, user_id::int8 FROM api_log WHERE request_url = $1")
            .bind(URL)
            .fetch_all(&pool)
            .await
            .expect("rows");
    forget(&pool).await;
    assert_eq!(rows, [("GET".to_owned(), 0)]);
}
