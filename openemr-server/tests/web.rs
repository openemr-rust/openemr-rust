//! Serving the openemr-web build (`OS1.8`).

use axa::config::Config;
use axa::{AppContext, Environment};
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt as _;

/// A router over a fake build directory. The database is never asked.
fn router(dir: &std::path::Path) -> axum::Router {
    let config = Config::from_lookup(&Environment::Test, &openemr_server::defaults(), |_| None)
        .expect("test configuration");
    let pool = PgPoolOptions::new()
        .connect_lazy("postgres://openemr:unused@127.0.0.1:1/openemr_test")
        .expect("lazy pool");
    openemr_server::router(
        AppContext::new(Environment::Test, pool, config),
        Some(dir),
        None,
    )
    .expect("router")
}

fn build() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("index.html"), "<p>index</p>").expect("index");
    std::fs::write(dir.path().join("200.html"), "<p>spa</p>").expect("spa");
    std::fs::create_dir(dir.path().join("_app")).expect("_app");
    std::fs::write(dir.path().join("_app/app.js"), "export {};").expect("js");
    dir
}

async fn get(router: axum::Router, path: &str) -> (StatusCode, String, Option<String>, String) {
    let response = router
        .oneshot(Request::get(path).body(Body::empty()).expect("request"))
        .await
        .expect("response");
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let nosniff = response
        .headers()
        .get("x-content-type-options")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("body");
    (
        status,
        content_type,
        nosniff,
        String::from_utf8_lossy(&body).into_owned(),
    )
}

#[tokio::test]
async fn the_root_and_assets_are_served_with_axa_security_headers() {
    let dir = build();
    let (status, _, nosniff, body) = get(router(dir.path()), "/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "<p>index</p>");
    assert_eq!(nosniff.as_deref(), Some("nosniff"));

    let (status, content_type, _, _) = get(router(dir.path()), "/_app/app.js").await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type.contains("javascript"), "{content_type}");
}

#[tokio::test]
async fn an_app_route_gets_the_single_page_fallback() {
    let dir = build();
    let (status, _, _, body) = get(router(dir.path()), "/patients/42").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "<p>spa</p>");
}

#[tokio::test]
async fn a_mistyped_api_path_is_a_problem_404_never_html() {
    let dir = build();
    for path in [
        "/apis/default/nope",
        "/oauth2/default/nope",
        "/_health/nope",
    ] {
        let (status, content_type, _, body) = get(router(dir.path()), path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(content_type, "application/problem+json", "{path}");
        assert!(!body.contains("<p>"), "{path}: {body}");
    }
}

#[tokio::test]
async fn a_standard_api_path_is_json_never_html() {
    // Under /apis/<site>/api/ the API answers OpenEMR's error bodies (AP6.5).
    let dir = build();
    let (_, content_type, _, body) = get(router(dir.path()), "/apis/default/api/nope").await;
    assert_eq!(content_type, "application/json");
    assert!(!body.contains("<p>"), "{body}");
}

#[tokio::test]
async fn no_page_may_be_framed_by_another_site() {
    let dir = build();
    for path in ["/", "/oauth/sign-in", "/_app/app.js"] {
        let response = router(dir.path())
            .oneshot(Request::get(path).body(Body::empty()).expect("request"))
            .await
            .expect("response");
        let header = |name| response.headers().get(name).and_then(|v| v.to_str().ok());
        assert_eq!(header(header::X_FRAME_OPTIONS), Some("DENY"), "{path}");
        assert!(
            header(header::CONTENT_SECURITY_POLICY)
                .is_some_and(|v| v.contains("frame-ancestors 'none'")),
            "{path}"
        );
    }
}

#[tokio::test]
async fn health_probes_still_answer_with_a_web_directory() {
    let dir = build();
    let (status, _, _, _) = get(router(dir.path()), "/_health/live").await;
    assert_eq!(status, StatusCode::OK);
}
