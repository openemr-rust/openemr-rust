//! Discovery (`AC4.79`, `AC4.80`) through the router, live. It sets the
//! OAuth 2 globals and puts them back.

use axa::config::Config;
use axa::{AppContext, Environment};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt as _;

const NAMES: [&str; 6] = [
    "rest_api",
    "rest_fhir_api",
    "rest_portal_api",
    "site_addr_oath",
    "oauth_password_grant",
    "rest_system_scopes_api",
];

async fn set(pool: &sqlx::PgPool, values: &[(&str, &str)]) {
    sqlx::query("DELETE FROM globals WHERE gl_name = ANY($1)")
        .bind(NAMES.as_slice())
        .execute(pool)
        .await
        .expect("clear");
    for (name, value) in values {
        sqlx::query("INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ($1, 0, $2)")
            .bind(name)
            .bind(value)
            .execute(pool)
            .await
            .expect("set");
    }
}

async fn get(app: &axum::Router, path: &str) -> (StatusCode, Vec<u8>) {
    let response = app
        .clone()
        .oneshot(Request::get(path).body(Body::empty()).expect("request"))
        .await
        .expect("response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 22)
        .await
        .expect("body");
    (status, bytes.to_vec())
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn discovery_follows_the_globals() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    let saved: Vec<(String, i32, String)> =
        sqlx::query_as("SELECT gl_name, gl_index, gl_value FROM globals WHERE gl_name = ANY($1)")
            .bind(NAMES.as_slice())
            .fetch_all(&pool)
            .await
            .expect("save");
    let config = Config::from_lookup(&Environment::Test, &openemr_server::defaults(), |_| None)
        .expect("config");
    let app = openemr_server::router(
        AppContext::new(Environment::Test, pool.clone(), config),
        None,
        None,
    )
    .expect("router");
    let path = "/oauth2/default/.well-known/openid-configuration";

    set(&pool, &[]).await;
    let (status, body) = get(&app, path).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "AC4.75");
    let problem: serde_json::Value = serde_json::from_slice(&body).expect("problem document");
    assert_eq!(problem["status"], 404);

    set(
        &pool,
        &[
            ("rest_fhir_api", "1"),
            ("site_addr_oath", "https://emr.example"),
            ("oauth_password_grant", "3"),
        ],
    )
    .await;
    let (status, body) = get(&app, path).await;
    assert_eq!(status, StatusCode::OK);
    let doc: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(doc["issuer"], "https://emr.example/oauth2/default");
    assert!(
        doc["grant_types_supported"]
            .as_array()
            .expect("grants")
            .iter()
            .any(|g| g == "password")
    );

    let (status, _) = get(&app, "/oauth2/other/.well-known/openid-configuration").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "AC4.181");

    set(&pool, &[]).await;
    for (name, index, value) in saved {
        sqlx::query("INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ($1, $2, $3)")
            .bind(name)
            .bind(index)
            .bind(value)
            .execute(&pool)
            .await
            .expect("restore");
    }
}

fn app_with_site(pool: &sqlx::PgPool, sessions: &openemr_server::auth::Sessions) -> axum::Router {
    let config = Config::from_lookup(&Environment::Test, &openemr_server::defaults(), |_| None)
        .expect("config");
    openemr_server::router(
        AppContext::new(Environment::Test, pool.clone(), config),
        None,
        Some(sessions),
    )
    .expect("router")
}

async fn last_oauth2_comment(pool: &sqlx::PgPool) -> String {
    use base64::Engine as _;
    let stored: String = sqlx::query_scalar(
        "SELECT comments FROM log WHERE event = 'oauth2' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(pool)
    .await
    .expect("audit row");
    String::from_utf8(
        base64::engine::general_purpose::STANDARD
            .decode(stored)
            .expect("base64"),
    )
    .expect("utf-8")
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn keys_are_made_kept_and_remade_when_one_is_missing() {
    use openemr_db::site_keys::SiteKeys;
    use openemr_server::auth::{session_options, store};
    use std::os::unix::fs::PermissionsExt as _;

    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    let saved: Vec<(String, i32, String)> =
        sqlx::query_as("SELECT gl_name, gl_index, gl_value FROM globals WHERE gl_name = ANY($1)")
            .bind(NAMES.as_slice())
            .fetch_all(&pool)
            .await
            .expect("save");
    set(&pool, &[("rest_api", "1")]).await;
    sqlx::query("DELETE FROM keys WHERE name IN ('oauth2key', 'oauth2passphrase')")
        .execute(&pool)
        .await
        .expect("clear keys");
    // The site keys this test's new site makes in `keys`, to remove after.
    let before: Vec<String> = sqlx::query_scalar("SELECT name FROM keys")
        .fetch_all(&pool)
        .await
        .expect("keys before");

    let site = tempfile::tempdir().expect("site");
    let sessions = || async {
        let options = session_options(&|_| None, false, 7200).expect("options");
        store(pool.clone(), options, SiteKeys::new(site.path()))
            .await
            .expect("store")
    };
    let first = sessions().await;
    let app = app_with_site(&pool, &first);
    let (status, body) = get(&app, "/oauth2/default/jwk").await;
    assert_eq!(status, StatusCode::OK);
    let jwk: serde_json::Value = serde_json::from_slice(&body).expect("json");
    let n = jwk["keys"][0]["n"].clone();
    assert_eq!(jwk["keys"][0]["kty"], "RSA");
    assert_eq!(jwk["keys"][0]["e"], "AQAB");
    assert!(jwk["keys"][0].get("kid").is_none());
    assert_eq!(
        last_oauth2_comment(&pool).await,
        "Attempt create the first oauth2 keys: Successful"
    );
    let certificates = site.path().join("documents/certificates");
    let mode = |name: &str| {
        std::fs::metadata(certificates.join(name))
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!(mode("oaprivate.key"), 0o640);
    assert_eq!(mode("oapublic.key"), 0o660);
    let stored: String =
        sqlx::query_scalar("SELECT value FROM keys WHERE name = 'oauth2passphrase'")
            .fetch_one(&pool)
            .await
            .expect("passphrase row");
    assert!(
        stored.starts_with("00"),
        "encrypted for the database (AC4.56)"
    );

    // A second server loads the same keys.
    let again = app_with_site(&pool, &sessions().await);
    let (_, body) = get(&again, "/oauth2/default/jwk").await;
    let jwk: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(jwk["keys"][0]["n"], n);

    // With the public key gone, all four are made again.
    std::fs::remove_file(certificates.join("oapublic.key")).expect("remove");
    let remade = app_with_site(&pool, &sessions().await);
    let (status, body) = get(&remade, "/oauth2/default/jwk").await;
    assert_eq!(status, StatusCode::OK);
    let jwk: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_ne!(jwk["keys"][0]["n"], n);
    assert_eq!(
        last_oauth2_comment(&pool).await,
        "Missing oauth2 keys (public key), so attempt remove and recreate all the oauth2 keys: Successful"
    );

    sqlx::query("DELETE FROM keys WHERE NOT (name = ANY($1))")
        .bind(before.as_slice())
        .execute(&pool)
        .await
        .expect("remove the keys made here");
    set(&pool, &[]).await;
    for (name, index, value) in saved {
        sqlx::query("INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ($1, $2, $3)")
            .bind(name)
            .bind(index)
            .bind(value)
            .execute(&pool)
            .await
            .expect("restore");
    }
}
