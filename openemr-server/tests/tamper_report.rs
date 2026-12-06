//! `GET /audit/tamper` (`AU5.14`), live: it commits its own users and
//! one tampered row in 2097, and removes them again.

use axa::config::Config;
use axa::{AppContext, Environment};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use openemr_auth::{Algorithm, Policy, hash};
use openemr_db::site_keys::SiteKeys;
use openemr_server::auth::{session_options, store};
use tower::ServiceExt as _;

const CLEANUP: &str = "
DELETE FROM users_secure WHERE id IN (9514, 9515);
DELETE FROM users WHERE id IN (9514, 9515);
DELETE FROM groups WHERE \"user\" IN ('au514_ada', 'au514_dan');
DELETE FROM gacl_groups_aro_map WHERE aro_id IN (9514, 9515);
DELETE FROM gacl_aro WHERE id IN (9514, 9515);
DELETE FROM ip_tracking WHERE ip_string = '192.0.2.17';
DELETE FROM log_comment_encrypt WHERE log_id IN (SELECT id FROM log WHERE \"user\" = 'au514_tampered');
DELETE FROM log WHERE \"user\" = 'au514_tampered';
";

const FIXTURE: &str = "
INSERT INTO users (id, username, active) VALUES (9514, 'au514_ada', 1), (9515, 'au514_dan', 1);
INSERT INTO groups (name, \"user\") VALUES ('Default', 'au514_ada'), ('Default', 'au514_dan');
INSERT INTO gacl_aro (id, section_value, value, name) VALUES (9514, 'users', 'au514_ada', 'Ada'), (9515, 'users', 'au514_dan', 'Dan');
INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9514), (13, 9515);
INSERT INTO users_secure (id, username, last_update_password) VALUES
  (9514, 'au514_ada', LOCALTIMESTAMP(0)), (9515, 'au514_dan', LOCALTIMESTAMP(0));
";

async fn get(app: &axum::Router, path: &str, jar: &str) -> (StatusCode, serde_json::Value) {
    let response = app
        .clone()
        .oneshot(
            Request::get(path)
                .header(header::COOKIE, jar)
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 22)
        .await
        .expect("body");
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

async fn sign_in(app: &axum::Router, username: &str) -> String {
    let mut request = Request::post("/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(format!(
            r#"{{"username":"{username}","password":"correct horse"}}"#
        )))
        .expect("request");
    request
        .extensions_mut()
        .insert(ConnectInfo(std::net::SocketAddr::from((
            [192, 0, 2, 17],
            50_000,
        ))));
    let response = app.clone().oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::OK, "{username}");
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|v| v.split(';').next())
        .collect::<Vec<_>>()
        .join("; ")
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn only_an_administrator_reads_the_tamper_report() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    sqlx::raw_sql(CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    sqlx::raw_sql(FIXTURE)
        .execute(&pool)
        .await
        .expect("fixture");
    let policy = Policy {
        algorithm: Algorithm::Bcrypt,
        bcrypt_cost: Some(4),
        argon2_memory: None,
        argon2_time: None,
        argon2_threads: None,
        sha512_rounds: 100_000,
    };
    sqlx::query("UPDATE users_secure SET password = $1 WHERE id IN (9514, 9515)")
        .bind(hash(&policy, "correct horse").expect("hash"))
        .execute(&pool)
        .await
        .expect("password");
    // One row, written, then edited: Main fails.
    let mut conn = pool.acquire().await.expect("conn");
    let id = openemr_db::audit::new_event(
        &mut conn,
        "view",
        "au514_tampered",
        "Default",
        true,
        "as written",
    )
    .await
    .expect("event");
    sqlx::query("UPDATE log SET date = '2097-01-02 03:04:05' WHERE id = $1")
        .bind(id)
        .execute(&pool)
        .await
        .expect("tamper");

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

    let range = "/audit/tamper?start_date=2097-01-02%2000:00:00&end_date=2097-01-02%2023:59:59&form_user=au514_tampered";
    assert_eq!(get(&app, range, "").await.0, StatusCode::UNAUTHORIZED);
    let dan = sign_in(&app, "au514_dan").await;
    assert_eq!(get(&app, range, &dan).await.0, StatusCode::FORBIDDEN);

    let ada = sign_in(&app, "au514_ada").await;
    let (status, json) = get(&app, range, &ada).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["start_date"], "2097-01-02 00:00:00");
    let lines = json["lines"].as_array().expect("lines");
    assert_eq!(lines.len(), 1, "{json}");
    assert_eq!(lines[0]["kind"], "changed");
    assert_eq!(lines[0]["id"], id);
    assert_eq!(lines[0]["date"], "2097-01-02 03:04:05");
    assert!(lines[0]["main"]["old"].is_string() && lines[0]["main"]["new"].is_string());
    assert!(lines[0]["api"].is_null());

    // Today, by default; refused dates and sorts.
    let (status, json) = get(&app, "/audit/tamper?form_user=au514_tampered", &ada).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        json["start_date"]
            .as_str()
            .is_some_and(|d| d.ends_with(" 00:00:00"))
    );
    assert!(
        json["end_date"]
            .as_str()
            .is_some_and(|d| d.ends_with(" 23:59:59"))
    );
    for bad in [
        "/audit/tamper?start_date=2097-01-03%2000:00:00&end_date=2097-01-02%2000:00:00",
        "/audit/tamper?start_date=yesterday",
        "/audit/tamper?sortby=id",
    ] {
        assert_eq!(
            get(&app, bad, &ada).await.0,
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }
    sqlx::raw_sql(CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
}
