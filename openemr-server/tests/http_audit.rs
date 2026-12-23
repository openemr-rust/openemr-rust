//! Each request audited (`AU5.13`), live: the rows it finds carry a
//! marker of their own in the query string; it removes them again.

use axa::config::Config;
use axa::{AppContext, Environment};
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use openemr_db::site_keys::SiteKeys;
use openemr_server::auth::{session_options, store};
use tower::ServiceExt as _;

async fn app(pool: &sqlx::PgPool) -> (axum::Router, tempfile::TempDir) {
    let config = Config::from_lookup(&Environment::Test, &openemr_server::defaults(), |_| None)
        .expect("config");
    let options = session_options(&|_| None, false, 7200).expect("options");
    let site = tempfile::tempdir().expect("site");
    let sessions = store(pool.clone(), options, SiteKeys::new(site.path()))
        .await
        .expect("store");
    let app = openemr_server::router(
        AppContext::new(Environment::Test, pool.clone(), config),
        None,
        Some(&sessions),
    )
    .expect("router");
    (app, site)
}

/// The rows whose comment holds `marker`: event, user, comment.
async fn rows(pool: &sqlx::PgPool, marker: &str) -> Vec<(String, Option<String>, String)> {
    sqlx::query_as(
        "SELECT event, \"user\", convert_from(decode(comments, 'base64'), 'UTF8') AS c FROM log
          WHERE convert_from(decode(comments, 'base64'), 'UTF8') LIKE '%' || $1 || '%' ORDER BY id",
    )
    .bind(marker)
    .fetch_all(pool)
    .await
    .expect("rows")
}

async fn remove(pool: &sqlx::PgPool, marker: &str) {
    sqlx::query(
        "WITH gone AS (DELETE FROM log WHERE convert_from(decode(comments, 'base64'), 'UTF8') LIKE '%' || $1 || '%' RETURNING id)
         DELETE FROM log_comment_encrypt WHERE log_id IN (SELECT id FROM gone)",
    )
    .bind(marker)
    .execute(pool)
    .await
    .expect("remove");
}

async fn send(app: &axum::Router, request: Request<Body>) -> StatusCode {
    app.clone()
        .oneshot(request)
        .await
        .expect("response")
        .status()
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn each_request_is_one_log_row_before_it_is_served() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    sqlx::query(
        "DELETE FROM globals WHERE gl_name IN ('enable_auditlog', 'audit_events_http-request')",
    )
    .execute(&pool)
    .await
    .expect("defaults");
    let (app, _site) = app(&pool).await;
    let marker = format!("au513{}", uuid::Uuid::new_v4().simple());

    // A read and an update, nobody signed in: the path and query, no user.
    let get = format!("/auth/translations?lang=1&m={marker}");
    assert_eq!(
        send(&app, Request::get(&get).body(Body::empty()).expect("get")).await,
        StatusCode::OK
    );
    let post = format!("/auth/logout?m={marker}");
    let status = send(
        &app,
        Request::post(&post)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .expect("post"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        rows(&pool, &marker).await,
        vec![
            ("http-request-select".to_owned(), None, get.clone()),
            ("http-request-update".to_owned(), None, post),
        ]
    );
    // The health probes are not logged.
    let health = format!("/_health/live?m={marker}");
    send(
        &app,
        Request::get(&health).body(Body::empty()).expect("health"),
    )
    .await;
    assert_eq!(rows(&pool, &marker).await.len(), 2);

    // An authorization server's query may hold a token, so it is not kept.
    let signed = format!("/oauth2/default/logout?id_token_hint={marker}");
    send(
        &app,
        Request::get(&signed).body(Body::empty()).expect("logout"),
    )
    .await;
    assert_eq!(rows(&pool, &marker).await.len(), 2, "AU5.22");
    let last: String = sqlx::query_scalar(
        "SELECT convert_from(decode(comments, 'base64'), 'UTF8') FROM log
          WHERE event LIKE 'http-request-%' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .expect("last");
    assert_eq!(last, "/oauth2/default/logout?[REDACTED]", "AU5.22");

    // Off when request events, or audit logging, are off.
    for name in ["audit_events_http-request", "enable_auditlog"] {
        sqlx::query("INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ($1, 0, '0')")
            .bind(name)
            .execute(&pool)
            .await
            .expect("off");
        send(&app, Request::get(&get).body(Body::empty()).expect("get")).await;
        sqlx::query("DELETE FROM globals WHERE gl_name = $1")
            .bind(name)
            .execute(&pool)
            .await
            .expect("on");
    }
    assert_eq!(rows(&pool, &marker).await.len(), 2);
    remove(&pool, &marker).await;
}
