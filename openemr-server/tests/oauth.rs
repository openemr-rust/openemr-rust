//! Discovery (`AC4.79`, `AC4.80`) through the router, live. It sets the
//! OAuth 2 globals and puts them back.

use axa::config::Config;
use axa::{AppContext, Environment};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt as _;

const NAMES: [&str; 7] = [
    "rest_api",
    "rest_fhir_api",
    "rest_portal_api",
    "site_addr_oath",
    "oauth_password_grant",
    "rest_system_scopes_api",
    "api_log_option",
];

/// Every test here rewrites the same globals and site keys, so they take
/// turns: one holds this from its first write until it has put them back.
static SHARED_SITE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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
    let _turn = SHARED_SITE.lock().await;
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

    // System scopes are on for exactly 1 (AC4.182).
    for (value, on) in [("1", true), ("2", false), ("01", false)] {
        set(
            &pool,
            &[("rest_api", "1"), ("rest_system_scopes_api", value)],
        )
        .await;
        let (_, body) = get(&app, path).await;
        let doc: serde_json::Value = serde_json::from_slice(&body).expect("json");
        let scopes = doc["scopes_supported"].as_array().expect("scopes");
        assert_eq!(
            scopes.iter().any(|s| s == "system/*.$export"),
            on,
            "{value}"
        );
    }

    let (status, _) = get(&app, "/oauth2/other/.well-known/openid-configuration").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "AC4.181");
    // Each path is matched whole (AC4.74); OpenEMR answers these.
    for path in ["registration/token", "jwk/more", "tokens", "userinfo", ""] {
        let (status, body) = get(&app, &format!("/oauth2/default/{path}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        let problem: serde_json::Value = serde_json::from_slice(&body).expect("a problem document");
        assert_eq!(problem["status"], 404, "{path}");
    }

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
    let _turn = SHARED_SITE.lock().await;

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
    the_jwk_is_a_bare_rsa_key(&jwk["keys"][0]);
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
    assert_eq!(mode(""), 0o750, "the directory");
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
    a_key_that_does_not_decrypt_is_kept(&pool, &app_with_site(&pool, &sessions().await)).await;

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

/// The generated values and dates of a registration's answer (`AC4.90`,
/// `AC4.91`), each unpadded base64url.
fn registration_answered(body: &serde_json::Value, id: &str) {
    assert_eq!(id.len(), 43, "32 bytes");
    let token = body["registration_access_token"].as_str().expect("token");
    assert_eq!(token.len(), 43, "32 bytes");
    let uri = body["registration_client_uri"].as_str().expect("uri");
    let path = uri
        .strip_prefix("https://emr.example/oauth2/default/client/")
        .expect("under the base");
    assert_eq!(path.len(), 22, "16 bytes");
    for value in [id, token, path] {
        assert!(!value.contains(['=', '+', '/']), "{value}");
    }
    assert!(body["client_id_issued_at"].as_u64().expect("seconds") > 1_700_000_000);
    assert_eq!(body["client_secret_expires_at"], 0);
}

/// `AC4.149`: a 2048-bit RSA key, with no `kid` or `alg`.
fn the_jwk_is_a_bare_rsa_key(key: &serde_json::Value) {
    let mut members: Vec<&str> = key
        .as_object()
        .expect("a key")
        .keys()
        .map(String::as_str)
        .collect();
    members.sort_unstable();
    assert_eq!(members, ["e", "kty", "n", "use"]);
    assert_eq!(
        (&key["kty"], &key["e"], &key["use"]),
        (&"RSA".into(), &"AQAB".into(), &"sig".into())
    );
    let n = key["n"].as_str().expect("n");
    assert!(n.len() == 342 && !n.contains(['=', '+', '/']), "{n}");
}

/// `AC4.148`: a key that is there and does not decrypt stops the OAuth 2
/// server, audited, and is never replaced; mended, the server goes on.
async fn a_key_that_does_not_decrypt_is_kept(pool: &sqlx::PgPool, app: &axum::Router) {
    let row = "SELECT value FROM keys WHERE name = 'oauth2key'";
    let good: String = sqlx::query_scalar(row).fetch_one(pool).await.expect("key");
    let put = "UPDATE keys SET value = $1 WHERE name = 'oauth2key'";
    let bad = format!("{}AAA=", &good[..good.len() - 4]);
    exec(pool, put, &bad).await;
    let (status, _) = get(app, "/oauth2/default/jwk").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        last_oauth2_comment(pool).await,
        "oauth2 ConfigKeyPairs: oauth2 encryption key decryption failed"
    );
    let kept: String = sqlx::query_scalar(row).fetch_one(pool).await.expect("key");
    assert_eq!(kept, bad);
    exec(pool, put, &good).await;
    let (status, _) = get(app, "/oauth2/default/jwk").await;
    assert_eq!(status, StatusCode::OK, "a failure is not remembered");
}

async fn post_json(
    app: &axum::Router,
    path: &str,
    body: &serde_json::Value,
) -> (StatusCode, axum::http::HeaderMap, serde_json::Value) {
    let response = app
        .clone()
        .oneshot(
            Request::post(path)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("request"),
        )
        .await
        .expect("response");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 22)
        .await
        .expect("body");
    (
        status,
        headers,
        serde_json::from_slice(&bytes).expect("json"),
    )
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn clients_register_as_in_openemr() {
    use base64::Engine as _;
    use openemr_db::site_keys::SiteKeys;
    use openemr_server::auth::{session_options, store};
    let _turn = SHARED_SITE.lock().await;

    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    let saved: Vec<(String, i32, String)> =
        sqlx::query_as("SELECT gl_name, gl_index, gl_value FROM globals WHERE gl_name = ANY($1)")
            .bind(NAMES.as_slice())
            .fetch_all(&pool)
            .await
            .expect("save");
    set(
        &pool,
        &[
            ("rest_fhir_api", "1"),
            ("site_addr_oath", "https://emr.example"),
            ("rest_system_scopes_api", "1"),
        ],
    )
    .await;
    let before: Vec<String> = sqlx::query_scalar("SELECT name FROM keys")
        .fetch_all(&pool)
        .await
        .expect("keys before");
    let site = tempfile::tempdir().expect("site");
    let options = session_options(&|_| None, false, 7200).expect("options");
    let sessions = store(pool.clone(), options, SiteKeys::new(site.path()))
        .await
        .expect("store");
    let app = app_with_site(&pool, &sessions);
    let path = "/oauth2/default/registration";

    // A patient app: public, enabled, no secret.
    let (status, headers, body) = post_json(
        &app,
        path,
        &serde_json::json!({
            "client_name": "AC4 test patient app",
            "redirect_uris": ["https://app.example/cb"],
            "scope": "openid offline_access patient/Patient.rs",
            "contacts": ["a@example.com"],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(headers["pragma"], "no-cache");
    assert_eq!(body["client_secret"], "");
    assert_eq!(body["client_role"], "patient");
    assert_eq!(
        body["grant_types"],
        serde_json::json!(["authorization_code"])
    );
    assert_eq!(body["contacts"], serde_json::json!(["a@example.com"]));
    assert_eq!(body["dsi_type"], "none");
    let patient_id = body["client_id"].as_str().expect("client_id").to_owned();
    registration_answered(&body, &patient_id);
    let (enabled, secret, role, redirect): (i16, Option<String>, String, String) = sqlx::query_as(
        "SELECT is_enabled, client_secret, client_role, redirect_uri FROM oauth_clients WHERE client_id = $1",
    )
    .bind(&patient_id)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(
        (enabled, secret, role.as_str(), redirect.as_str()),
        (1, None, "patient", "https://app.example/cb")
    );

    // A backend service: confidential, held for approval, secret encrypted,
    // decision support attributes stored for every option.
    let (status, _, body) = post_json(
        &app,
        path,
        &serde_json::json!({
            "application_type": "private",
            "client_name": "AC4 test backend",
            "redirect_uris": ["https://bulk.example/cb"],
            "scope": "system/Patient.rs system/*.$export",
            "jwks": {"keys": [{"kty": "RSA", "n": "x", "e": "AQAB"}]},
            "dsi_type": "evidence",
            "dsi_source_attributes": [{"name": "no_such_option", "value": "ignored"}],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let backend_id = body["client_id"].as_str().expect("client_id").to_owned();
    let secret = body["client_secret"].as_str().expect("secret").to_owned();
    assert_eq!(secret.len(), 86, "64 bytes, unpadded base64url");
    assert_eq!(
        body["grant_types"],
        serde_json::json!(["authorization_code", "client_credentials"])
    );
    assert_eq!(body["jwks"]["keys"][0]["kty"], "RSA");
    let (enabled, stored, dsi): (i16, String, i16) = sqlx::query_as(
        "SELECT is_enabled, client_secret, dsi_type FROM oauth_clients WHERE client_id = $1",
    )
    .bind(&backend_id)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!((enabled, dsi), (0, 1));
    assert_ne!(stored, secret);
    assert_eq!(
        SiteKeys::new(site.path())
            .decrypt_from_database(&mut pool.acquire().await.expect("conn"), &stored)
            .await
            .expect("decrypts"),
        secret.as_bytes()
    );
    let (rows, options): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM dsi_source_attributes WHERE client_id = $1), \
         (SELECT count(*) FROM list_options WHERE list_id = 'dsi_evidence_source_attributes')",
    )
    .bind(&backend_id)
    .fetch_one(&pool)
    .await
    .expect("dsi");
    assert_eq!(rows, options);

    // Refusals are RFC 6749 error objects.
    let (status, _, body) = post_json(&app, path, &serde_json::json!({"scope": "openid user/Patient.rs", "redirect_uris": ["https://a.example"]})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "invalid_client_metadata");
    assert_eq!(
        body["error_description"],
        "system and user scopes are only allowed for confidential clients"
    );

    // An unsafe jwks_uri is refused and audited.
    let (status, _, body) = post_json(
        &app,
        path,
        &serde_json::json!({"application_type": "private", "client_name": "x", "scope": "system/Patient.rs", "redirect_uris": ["https://a.example"], "jwks_uri": "https://10.0.0.1/jwks"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error_description"],
        "jwks_uri is not an acceptable URL"
    );
    let comment: String = sqlx::query_scalar(
        "SELECT comments FROM log WHERE event = 'oauth-jwks-uri-rejected' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .expect("audited");
    assert_eq!(
        String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(comment)
                .expect("b64")
        )
        .expect("utf-8"),
        "jwks_uri rejected at client registration: url host is a private-network address"
    );

    // Without a name nothing could be stored (AC4.188).
    let (status, _, body) = post_json(
        &app,
        path,
        &serde_json::json!({"scope": "openid", "redirect_uris": ["https://a.example"]}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "invalid_client_metadata");
    assert_eq!(
        body["error_description"],
        "client_name must be a non-empty string"
    );

    for id in [&patient_id, &backend_id] {
        sqlx::query("DELETE FROM dsi_source_attributes WHERE client_id = $1")
            .bind(id)
            .execute(&pool)
            .await
            .expect("clean");
        sqlx::query("DELETE FROM oauth_clients WHERE client_id = $1")
            .bind(id)
            .execute(&pool)
            .await
            .expect("clean");
    }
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

async fn send(
    app: &axum::Router,
    request: Request<Body>,
) -> (StatusCode, axum::http::HeaderMap, serde_json::Value) {
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 22)
        .await
        .expect("body");
    (
        status,
        headers,
        serde_json::from_slice(&bytes).expect("json"),
    )
}

fn read_with(path: &str, token: &str) -> Request<Body> {
    Request::get(path)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .expect("request")
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_registration_is_read_and_its_token_rotated() {
    let live = Live::begin(&[("rest_api", "1")]).await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    let option: String = sqlx::query_scalar(
        "SELECT option_id FROM list_options WHERE list_id = 'dsi_evidence_source_attributes' ORDER BY seq LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .expect("an evidence attribute");

    let (status, _, registered) = post_json(
        &app,
        "/oauth2/default/registration",
        &serde_json::json!({
            "client_name": "AC4 read test",
            "redirect_uris": ["https://app.example/a", "https://app.example/b"],
            "scope": "openid patient/Patient.rs",
            "dsi_type": "evidence",
            "dsi_source_attributes": [{"name": option, "value": "Synthetic source"}],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{registered}");
    let client_id = registered["client_id"].as_str().expect("id").to_owned();
    let uri = registered["registration_client_uri"].as_str().expect("uri");
    let path = &uri[uri.find("/oauth2/").expect("path")..];
    let first = registered["registration_access_token"]
        .as_str()
        .expect("token");

    let (status, headers, body) = send(&app, read_with(path, first)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(body["client_id"], client_id);
    assert_eq!(body["client_secret"], "");
    assert_eq!(body["application_type"], "patient");
    assert_eq!(
        body["redirect_uris"],
        serde_json::json!(["https://app.example/a", "https://app.example/b"])
    );
    assert_eq!(body["contacts"], serde_json::json!([]));
    assert_eq!(body["dsi_type"], "evidence");
    assert_eq!(
        body["dsi_source_attributes"][0],
        serde_json::json!({"name": option, "value": "Synthetic source"})
    );
    let second = body["registration_access_token"]
        .as_str()
        .expect("new token")
        .to_owned();
    assert_ne!(second, first);

    let (status, _, body) = send(&app, read_with(path, first)).await;
    assert_eq!(
        (status, body["error_description"].as_str()),
        (StatusCode::FORBIDDEN, Some("Invalid registration token")),
        "the old token is spent"
    );
    let (status, _, _) = send(&app, read_with(path, &second)).await;
    assert_eq!(status, StatusCode::OK);

    refusals(&app, &pool, path, &client_id).await;

    sqlx::query("DELETE FROM dsi_source_attributes WHERE client_id = $1")
        .bind(&client_id)
        .execute(&pool)
        .await
        .expect("clean");
    sqlx::query("DELETE FROM oauth_clients WHERE client_id = $1")
        .bind(&client_id)
        .execute(&pool)
        .await
        .expect("clean");
    live.finish().await;
}

/// `AP6.132`: a write refused or failed part way changes nothing.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_failed_write_leaves_the_database_as_it_was() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const VISIT: &str = "9a0e0000-0000-4000-8000-0000000000c1";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(
        &live,
        "openid%20user%2FGoal.crus%20user%2FRelatedPerson.crus",
    )
    .await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    // The status is longer than its column, which only the insert finds,
    // after the goal's old rows are deleted.
    let goal = |status: &str| {
        serde_json::json!({
            "resourceType": "Goal",
            "lifecycleStatus": status,
            "description": { "text": "Zz walk" },
            "subject": { "reference": format!("Patient/{VERA}") },
            "startDate": "2025-03",
            "extension": [{
                "url": "http://hl7.org/fhir/StructureDefinition/encounter-associatedEncounter",
                "valueReference": { "reference": format!("Encounter/{VISIT}") },
            }],
        })
    };
    let (status, _, made) = write("POST", "/Goal".to_owned(), goal("active")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let form = made["form_id"].as_i64().expect("form id");
    let (status, _, body) = write("PUT", format!("/Goal/{id}"), goal(&"x".repeat(33))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "AP6.136: {body}");
    assert!(body.to_string().contains("A text is too long"), "{body}");
    let kept: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM form_care_plan WHERE id = $1 AND plan_status = 'active'",
    )
    .bind(form)
    .fetch_one(&pool)
    .await
    .expect("count");
    assert_eq!(kept, 1, "the goal is still there");

    // The postal code is longer than its column, found after the person
    // and the telephone are stored.
    let kin = serde_json::json!({
        "resourceType": "RelatedPerson",
        "patient": { "reference": format!("Patient/{VERA}") },
        "relationship": [{ "coding": [{ "system": "http://terminology.hl7.org/CodeSystem/v3-RoleCode", "code": "MTH" }] }],
        "name": [{ "family": "Zzhalf", "given": ["Ann"] }],
        "telecom": [{ "value": "555-0001" }],
        "address": [{ "line": ["1 Kin St"], "city": "Lakeside", "postalCode": "12345678901" }],
    });
    let (status, _, body) = write("POST", "/RelatedPerson".to_owned(), kin).await;
    assert!(
        status.is_client_error() || status.is_server_error(),
        "{body}"
    );
    let people: i64 = sqlx::query_scalar("SELECT count(*) FROM person WHERE last_name = 'Zzhalf'")
        .fetch_one(&pool)
        .await
        .expect("count");
    assert_eq!(people, 0, "no half-made person");

    for sql in [
        "DELETE FROM form_care_plan WHERE id = $1",
        "DELETE FROM forms WHERE form_id = $1 AND formdir = 'care_plan'",
    ] {
        sqlx::query(sql)
            .bind(form)
            .execute(&pool)
            .await
            .expect("cleaned");
    }
    live.finish().await;
}

/// `AP6.41`: a username is neither taken from another user nor changed.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_practitioner_write_cannot_take_a_username() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, token) = api_token(&live, "openid%20api%3Aoemr%20user%2Fpractitioner.write").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/api{path}"))
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let person = |username: &str| {
        serde_json::json!({
            "fname": "Zzname", "lname": "Test", "npi": "1234567893", "username": username,
        })
    };
    let (status, _, made) = write("POST", "/practitioner".to_owned(), person("zz_own")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let uuid = made["data"]["uuid"].as_str().expect("uuid").to_owned();
    for taken in ["ac4_oli", "AC4_OLI"] {
        let (status, _, body) = write("POST", "/practitioner".to_owned(), person(taken)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(body["validationErrors"]["username"].is_object(), "{body}");
    }
    for other in ["ac4_oli", "zz_other", "ZZ_OWN", ""] {
        let (status, _, body) = write("PUT", format!("/practitioner/{uuid}"), person(other)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{other}: {body}");
    }
    let (status, _, body) = write("PUT", format!("/practitioner/{uuid}"), person("zz_own")).await;
    assert_eq!(status, StatusCode::OK, "their own: {body}");
    let names: Vec<String> =
        sqlx::query_scalar("SELECT username FROM users WHERE fname = 'Zzname' ORDER BY id")
            .fetch_all(&pool)
            .await
            .expect("names");
    assert_eq!(names, ["zz_own"]);
    for sql in [
        "DELETE FROM uuid_registry WHERE uuid = $1::uuid",
        "DELETE FROM users WHERE uuid = $1::uuid",
    ] {
        sqlx::query(sql)
            .bind(&uuid)
            .execute(&pool)
            .await
            .expect("cleaned");
    }
    live.finish().await;
}

/// `AC4.61`: a registration that is refused, as the first use of a new
/// site, does not leave key files that no database key reads.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_refused_first_registration_leaves_the_site_usable() {
    let live = Live::begin(&[("rest_api", "1"), ("site_addr_oath", "https://emr.example")]).await;
    let register = |name: Option<&str>| {
        let mut body = serde_json::json!({
            "redirect_uris": ["https://app.example/cb"], "application_type": "private", "scope": "openid",
        });
        if let Some(name) = name {
            body["client_name"] = name.into();
        }
        body
    };
    let path = "/oauth2/default/registration";
    let (status, _, body) = post_json(&live.app, path, &register(None)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "AC4.188: {body}");
    let (status, _, body) = post_json(&live.app, path, &register(Some("AC4 first"))).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    forget_client(&live.pool, body["client_id"].as_str().expect("id")).await;
    live.finish().await;
}

/// `AC4.187`: a new request does not keep the user of the one before, and
/// `AC4.104`: signing in changes the session's id.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn each_authorization_request_has_its_own_sign_in() {
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    login_fixture(&live.pool).await;
    let (jar, token, id) = open_login(&live.app, "AC4 own sign-in").await;
    let body = format!(
        "csrf_token_form={}&username=ac4_oli&password=correct+horse&user_role=api",
        form_encode_test(&token)
    );
    let bound = live
        .app
        .clone()
        .oneshot(login_post(&jar, &body))
        .await
        .expect("response");
    assert_eq!(bound.status(), StatusCode::SEE_OTHER);
    let signed_in = merge_cookies(&jar, &bound);
    assert_ne!(signed_in, jar, "a new session id");
    let consent = |jar: String| {
        let request = Request::get("/oauth2/default/consent/state")
            .header("cookie", jar)
            .body(Body::empty())
            .expect("request");
        live.app.clone().oneshot(request)
    };
    let shown = consent(signed_in.clone()).await.expect("response");
    assert_eq!(shown.status(), StatusCode::OK);
    let again = Request::get(format!("/oauth2/default/authorize?response_type=code&client_id={id}&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256&state=st&scope=openid"))
        .header("cookie", &signed_in)
        .body(Body::empty())
        .expect("request");
    let again = live.app.clone().oneshot(again).await.expect("response");
    assert_eq!(again.status(), StatusCode::TEMPORARY_REDIRECT);
    let jar = merge_cookies(&signed_in, &again);
    let shown = consent(jar).await.expect("response");
    assert_ne!(shown.status(), StatusCode::OK, "no user to consent");
    forget_client(&live.pool, &id).await;
    live.finish().await;
}

/// `AC4.190`: consent is neither shown nor taken once the user who signed in
/// has another password or is no longer active.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn consent_ends_when_the_account_changes() {
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let mut ids = Vec::new();
    for change in [
        "UPDATE users_secure SET password = 'changed' WHERE username = 'ac4_oli'",
        "UPDATE users SET active = 0 WHERE username = 'ac4_oli'",
    ] {
        let (jar, token, id) = open_login(&app, "AC4 changed account").await;
        let body = format!(
            "csrf_token_form={}&username=ac4_oli&password=correct+horse&user_role=api",
            form_encode_test(&token)
        );
        let signed = app
            .clone()
            .oneshot(login_post(&jar, &body))
            .await
            .expect("response");
        assert_eq!(signed.status(), StatusCode::SEE_OTHER);
        let jar = merge_cookies(&jar, &signed);
        let shown = || {
            let request = Request::get("/oauth2/default/consent/state")
                .header("cookie", &jar)
                .body(Body::empty())
                .expect("request");
            app.clone().oneshot(request)
        };
        let before = shown().await.expect("response");
        assert_eq!(before.status(), StatusCode::OK, "shown before: {change}");
        sqlx::raw_sql(change).execute(&pool).await.expect("changed");
        let answer = format!(
            "csrf_token_form={}&proceed=1&scope%5Bopenid%5D=openid",
            form_encode_test(&token)
        );
        let refused = app
            .clone()
            .oneshot(consent_post(&jar, &answer))
            .await
            .expect("response");
        let location = refused.headers().get("location");
        assert!(
            !location.is_some_and(|l| l.to_str().is_ok_and(|l| l.contains("code="))),
            "{change}: {location:?}"
        );
        let codes: i64 =
            sqlx::query_scalar("SELECT count(*) FROM oauth_trusted_user WHERE client_id = $1")
                .bind(&id)
                .fetch_one(&pool)
                .await
                .expect("count");
        assert_eq!(codes, 0, "{change}");
        let after = shown().await.expect("response");
        assert_ne!(after.status(), StatusCode::OK, "shown after: {change}");
        ids.push(id);
        login_fixture(&pool).await;
    }
    for id in &ids {
        forget_client(&pool, id).await;
    }
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    live.finish().await;
}

/// A live router on a new site, with the OAuth 2 globals set; `finish`
/// puts the globals back and removes the keys the site made.
struct Live {
    pool: sqlx::PgPool,
    app: axum::Router,
    saved: Vec<(String, i32, String)>,
    before: Vec<String>,
    rows: Vec<Vec<String>>,
    site: tempfile::TempDir,
    _turn: tokio::sync::MutexGuard<'static, ()>,
}

/// The tables the tests write to, each with what names a row. Rows that
/// were not there when a test began are taken away when it ends.
const WRITTEN: [(&str, &str); 38] = [
    ("log_comment_encrypt", "id"),
    ("log", "id"),
    ("api_log", "id"),
    ("ip_tracking", "id"),
    ("sessions", "id"),
    ("session_tracker", "uuid"),
    ("jwt_grant_history", "id"),
    ("api_token", "id"),
    ("api_refresh_token", "id"),
    ("oauth_auth_code_revocations", "code_id"),
    ("oauth_trusted_user", "id"),
    ("oauth_clients", "client_id"),
    ("uuid_mapping", "id"),
    ("uuid_registry", "uuid"),
    ("users", "id"),
    ("groups", "id"),
    ("facility_user_ids", "id"),
    ("documents", "id"),
    ("immunizations", "id"),
    ("history_data", "id"),
    ("forms", "id"),
    ("form_care_plan", "id"),
    ("drugs", "drug_id"),
    ("procedure_type", "procedure_type_id"),
    ("procedure_order_code", "procedure_order_id"),
    ("procedure_order", "procedure_order_id"),
    ("contact_address", "id"),
    ("contact_telecom", "id"),
    ("contact_relation", "id"),
    ("contact", "id"),
    ("person", "id"),
    ("addresses", "id"),
    ("phone_numbers", "id"),
    ("task_input", "id"),
    ("task_output", "id"),
    ("task", "id"),
    ("care_team_member", "id"),
    ("care_teams", "id"),
];

/// What names each row of the `WRITTEN` tables now.
async fn rows_now(pool: &sqlx::PgPool) -> Vec<Vec<String>> {
    let mut all = Vec::new();
    for (table, key) in WRITTEN {
        let sql = format!("SELECT {key}::text FROM {table}");
        all.push(
            sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .fetch_all(pool)
                .await
                .expect(table),
        );
    }
    all
}

impl Live {
    async fn begin(values: &[(&str, &str)]) -> Self {
        use openemr_db::site_keys::SiteKeys;
        use openemr_server::auth::{session_options, store};

        let turn = SHARED_SITE.lock().await;
        let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
        let pool = sqlx::PgPool::connect(&url).await.expect("connect");
        openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
        let saved = sqlx::query_as(
            "SELECT gl_name, gl_index, gl_value FROM globals WHERE gl_name = ANY($1)",
        )
        .bind(NAMES.as_slice())
        .fetch_all(&pool)
        .await
        .expect("save");
        set(&pool, values).await;
        let before = sqlx::query_scalar("SELECT name FROM keys")
            .fetch_all(&pool)
            .await
            .expect("keys before");
        let rows = rows_now(&pool).await;
        let site = tempfile::tempdir().expect("site");
        let options = session_options(&|_| None, false, 7200).expect("options");
        let sessions = store(pool.clone(), options, SiteKeys::new(site.path()))
            .await
            .expect("store");
        let app = app_with_site(&pool, &sessions);
        Self {
            pool,
            app,
            saved,
            before,
            rows,
            site,
            _turn: turn,
        }
    }

    /// Undo what `begin` set, and take away the keys and the `WRITTEN` rows
    /// made since, so that the next run finds the database as this one did.
    async fn finish(self) {
        sqlx::raw_sql(LOGIN_CLEANUP)
            .execute(&self.pool)
            .await
            .expect("cleanup");
        for ((table, key), before) in WRITTEN.into_iter().zip(&self.rows) {
            let sql = format!("DELETE FROM {table} WHERE NOT ({key}::text = ANY($1))");
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(before.as_slice())
                .execute(&self.pool)
                .await
                .expect(table);
        }
        sqlx::query("DELETE FROM keys WHERE NOT (name = ANY($1))")
            .bind(self.before.as_slice())
            .execute(&self.pool)
            .await
            .expect("remove the keys made here");
        set(&self.pool, &[]).await;
        for (name, index, value) in self.saved {
            sqlx::query("INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ($1, $2, $3)")
                .bind(name)
                .bind(index)
                .bind(value)
                .execute(&self.pool)
                .await
                .expect("restore");
        }
    }
}

/// Reading a registration refuses a missing token, an unknown path, any
/// method but GET, and a disabled client (`AC4.175`, `AC4.176`).
async fn refusals(app: &axum::Router, pool: &sqlx::PgPool, path: &str, client_id: &str) {
    let app = app.clone();
    let (status, _, body) = send(
        &app,
        Request::get(path).body(Body::empty()).expect("request"),
    )
    .await;
    assert_eq!(
        (status, body["error_description"].as_str()),
        (StatusCode::FORBIDDEN, Some("No Access Code"))
    );
    let (status, _, body) = send(&app, read_with("/oauth2/default/client/nope", "x")).await;
    assert_eq!(
        (status, body["error_description"].as_str()),
        (StatusCode::FORBIDDEN, Some("Invalid client"))
    );
    let (status, headers, body) = send(
        &app,
        Request::delete(path).body(Body::empty()).expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(headers["allow"], "GET");
    assert_eq!(body["error"], "invalid_request");

    sqlx::query("UPDATE oauth_clients SET is_enabled = 0 WHERE client_id = $1")
        .bind(client_id)
        .execute(pool)
        .await
        .expect("disable");
    let current: String =
        sqlx::query_scalar("SELECT registration_token FROM oauth_clients WHERE client_id = $1")
            .bind(client_id)
            .fetch_one(pool)
            .await
            .expect("token");
    let (status, _, body) = send(&app, read_with(path, &current)).await;
    assert_eq!(
        (status, body["error_description"].as_str()),
        (StatusCode::FORBIDDEN, Some("Invalid client")),
        "disabled"
    );
}

async fn get_raw(app: &axum::Router, path: &str) -> axum::response::Response {
    app.clone()
        .oneshot(Request::get(path).body(Body::empty()).expect("request"))
        .await
        .expect("response")
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn the_authorization_request_is_checked_and_held() {
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    let (status, _, registered) = post_json(
        &app,
        "/oauth2/default/registration",
        &serde_json::json!({
            "client_name": "AC4 authorize test",
            "redirect_uris": ["https://app.example/cb"],
            "scope": "openid patient/Patient.rs",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{registered}");
    let id = registered["client_id"].as_str().expect("id").to_owned();
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let base = format!(
        "/oauth2/default/authorize?response_type=code&client_id={id}&code_challenge={challenge}&code_challenge_method=S256&state=s%201"
    );

    let ok = get_raw(&app, &format!("{base}&scope=openid%20patient%2FPatient.rs&aud=https%3A%2F%2Femr.example%2Fapis%2Fdefault%2Ffhir")).await;
    assert_eq!(ok.status(), StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(ok.headers()["location"], "/oauth2/default/provider/login");
    assert!(
        ok.headers().contains_key("set-cookie"),
        "the request is held in a session"
    );

    authorize_refusals(&app, &base, &id).await;

    let form = app
        .clone()
        .oneshot(
            Request::post("/oauth2/default/authorize")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(format!("response_type=code&client_id={id}&code_challenge={challenge}&code_challenge_method=S256&scope=openid")))
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(
        form.status(),
        StatusCode::TEMPORARY_REDIRECT,
        "parameters in a form body"
    );

    sqlx::query("DELETE FROM oauth_clients WHERE client_id = $1")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("clean");
    live.finish().await;
}

/// The authorization request's refusals (`AC4.94`, `AC4.95`, `AC4.97`,
/// `AC4.180`).
async fn authorize_refusals(app: &axum::Router, base: &str, id: &str) {
    let app = app.clone();
    let scope = get_raw(&app, &format!("{base}&scope=nothing%2FKnown.rs")).await;
    assert_eq!(scope.status(), StatusCode::FOUND);
    let location = scope.headers()["location"]
        .to_str()
        .expect("location")
        .to_owned();
    assert!(
        location.starts_with("https://app.example/cb?error=invalid_scope&"),
        "{location}"
    );
    assert!(location.ends_with("&state=s+1"), "{location}");

    let (status, _, body) = send(
        &app,
        Request::get(base.replace(id, "nobody"))
            .header("authorization", "Basic eDp5")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("invalid_client")),
        "{body}"
    );
    let www = app
        .clone()
        .oneshot(
            Request::get(base.replace(id, "nobody"))
                .header("authorization", "Basic eDp5")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(www.headers()["www-authenticate"], "Basic realm=\"OAuth\"");

    let (status, _, body) = send(
        &app,
        Request::get(format!("{base}&aud=https%3A%2F%2Fother.example"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(
        (status, body["hint"].as_str()),
        (
            StatusCode::BAD_REQUEST,
            Some("Aud parameter did not match authorized server")
        )
    );
    let (status, _, body) = send(
        &app,
        Request::get(format!(
            "{base}&aud=https%3A%2F%2Femr.example%2Fapis%2Fdefault%2Ffhir&launch=bm90LWEtdG9rZW4"
        ))
        .body(Body::empty())
        .expect("request"),
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_request")),
        "a launch token not made here"
    );
}

/// The cookies a response sets, merged over `jar`.
fn merge_cookies(jar: &str, response: &axum::response::Response) -> String {
    let mut all: Vec<(String, String)> = jar
        .split("; ")
        .filter(|c| !c.is_empty())
        .filter_map(|c| c.split_once('=').map(|(k, v)| (k.to_owned(), v.to_owned())))
        .collect();
    for set in response.headers().get_all("set-cookie") {
        let Some((name, value)) = set
            .to_str()
            .ok()
            .and_then(|s| s.split(';').next())
            .and_then(|c| c.split_once('='))
        else {
            continue;
        };
        all.retain(|(k, _)| k != name);
        all.push((name.to_owned(), value.to_owned()));
    }
    all.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ")
}

async fn text(response: axum::response::Response) -> String {
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 22)
        .await
        .expect("body");
    String::from_utf8(bytes.to_vec()).expect("utf-8")
}

const LOGIN_FIXTURE: &str = "
INSERT INTO users (id, username, active) VALUES (9450, 'ac4_oli', 1);
INSERT INTO groups (name, \"user\") VALUES ('Default', 'ac4_oli');
INSERT INTO users_secure (id, username, last_update_password) VALUES (9450, 'ac4_oli', LOCALTIMESTAMP(0));
INSERT INTO gacl_aro (id, section_value, value, name) VALUES (9450, 'users', 'ac4_oli', 'Oli');
INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (13, 9450);
";
const LOGIN_CLEANUP: &str = "
DELETE FROM login_mfa_registrations WHERE user_id = 9450;
DELETE FROM users_secure WHERE id = 9450;
DELETE FROM uuid_registry WHERE table_name = 'users' AND uuid IN (SELECT uuid FROM users WHERE id = 9450);
DELETE FROM users WHERE id = 9450;
DELETE FROM groups WHERE \"user\" = 'ac4_oli';
DELETE FROM ip_tracking WHERE ip_string = 'unknown';
DELETE FROM gacl_groups_aro_map WHERE aro_id = 9450;
DELETE FROM gacl_aro WHERE id = 9450;
DELETE FROM log_comment_encrypt WHERE log_id IN (SELECT id FROM log WHERE event = 'api'
    AND convert_from(decode(comments, 'base64'), 'UTF8') LIKE 'API failure: % user password incorrect');
DELETE FROM log WHERE event = 'api'
    AND convert_from(decode(comments, 'base64'), 'UTF8') LIKE 'API failure: % user password incorrect';
";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn staff_sign_in_to_an_app() {
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    assert_eq!(
        get_raw(&app, "/oauth2/default/provider/login")
            .await
            .status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "nothing held"
    );

    let (_, _, registered) = post_json(
        &app,
        "/oauth2/default/registration",
        &serde_json::json!({"client_name": "AC4 <login> test", "redirect_uris": ["https://app.example/cb"], "scope": "openid patient/Patient.rs"}),
    )
    .await;
    let id = registered["client_id"].as_str().expect("id").to_owned();
    let authorized = get_raw(
        &app,
        &format!("/oauth2/default/authorize?response_type=code&client_id={id}&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256&scope=openid"),
    )
    .await;
    assert_eq!(authorized.status(), StatusCode::TEMPORARY_REDIRECT);
    let mut jar = merge_cookies("", &authorized);

    let shown = app
        .clone()
        .oneshot(
            Request::get("/oauth2/default/provider/login")
                .header("cookie", &jar)
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(shown.status(), StatusCode::SEE_OTHER, "AC4.100");
    assert_eq!(shown.headers()["location"], "/oauth/sign-in");
    jar = merge_cookies(&jar, &shown);
    let (after, page) = sign_in_state(&app, &jar).await;
    jar = after;
    assert_eq!(page["client_name"], "AC4 <login> test", "AC4.183");
    assert_eq!(page["step"], "password");
    assert_eq!(page["patients"], true, "offered while the FHIR API is on");
    assert_eq!(page["ask_email"], false);
    assert_eq!(page["message"], serde_json::Value::Null);
    let token = page["csrf_token"].as_str().expect("csrf token").to_owned();

    login_refusals(&app, &jar, &token).await;

    let signed = app
        .clone()
        .oneshot(login_post(&jar, &format!("username=ac4_oli&password=correct+horse&user_role=api&persist_login=1&csrf_token_form={token}")))
        .await
        .expect("response");
    assert_eq!(signed.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        signed.headers()["location"],
        "https://emr.example/oauth2/default/scope-authorize-confirm"
    );

    sqlx::query("DELETE FROM oauth_clients WHERE client_id = $1")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("clean");
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    live.finish().await;
}

/// A staff user, `ac4_oli`, password "correct horse".
async fn login_fixture(pool: &sqlx::PgPool) {
    use openemr_auth::{Algorithm, Policy, hash};
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(pool)
        .await
        .expect("cleanup");
    sqlx::raw_sql(LOGIN_FIXTURE)
        .execute(pool)
        .await
        .expect("fixture");
    let policy = Policy {
        algorithm: Algorithm::Bcrypt,
        bcrypt_cost: None,
        argon2_memory: None,
        argon2_time: None,
        argon2_threads: None,
        sha512_rounds: 100_000,
    };
    sqlx::query("UPDATE users_secure SET password = $1 WHERE id = 9450")
        .bind(hash(&policy, "correct horse").expect("hash"))
        .execute(pool)
        .await
        .expect("password");
}

fn login_post(jar: &str, body: &str) -> Request<Body> {
    Request::post("/oauth2/default/login")
        .header("cookie", jar)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(body.to_owned()))
        .expect("request")
}

/// The login's refusals (`AC4.101`, `AC4.102`, `AC4.105`): each shows the
/// form again with its message.
async fn login_refusals(app: &axum::Router, jar: &str, token: &str) {
    let cases = [
        (
            "username=ac4_oli&password=correct+horse&user_role=api&csrf_token_form=nope".to_owned(),
            "Sorry. Invalid CSRF!",
        ),
        (
            format!("username=ac4_oli&password=wrong&user_role=api&csrf_token_form={token}"),
            "Sorry, verify the information you have entered is correct",
        ),
        (
            format!(
                "username=ac4_oli&password=correct+horse&user_role=admin&csrf_token_form={token}"
            ),
            "Sorry, verify the information",
        ),
        (
            format!(
                "username=ac4_oli&password=correct+horse&user_role=portal-api&csrf_token_form={token}"
            ),
            "Sorry, verify the information",
        ),
        (
            format!("username=ac4_oli&password=correct+horse&csrf_token_form={token}"),
            "Sorry, verify the information",
        ),
    ];
    for (body, message) in cases {
        let response = app
            .clone()
            .oneshot(login_post(jar, &body))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "AC4.184");
        let jar = merge_cookies(jar, &response);
        let (jar, page) = sign_in_state(app, &jar).await;
        assert!(
            page["message"]
                .as_str()
                .is_some_and(|m| m.contains(message)),
            "{body}: {message}"
        );
        let (_, again) = sign_in_state(app, &jar).await;
        assert_eq!(again["message"], serde_json::Value::Null, "given once");
    }
}

/// What the sign-in page reads (`AC4.183`), and the cookies after it.
async fn sign_in_state(app: &axum::Router, jar: &str) -> (String, serde_json::Value) {
    let response = app
        .clone()
        .oneshot(
            Request::get("/oauth2/default/login/state")
                .header("cookie", jar)
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let jar = merge_cookies(jar, &response);
    let page = serde_json::from_str(&text(response).await).expect("json");
    (jar, page)
}

/// Register a client, authorize, and open the login form: the session's
/// cookies, the form's CSRF token, and the client's id.
async fn open_login(app: &axum::Router, name: &str) -> (String, String, String) {
    open_login_for(app, name, "openid patient/Patient.rs", "openid").await
}

/// [`open_login`] for a client registered for `registered`, asking `scope`.
async fn open_login_for(
    app: &axum::Router,
    name: &str,
    registered: &str,
    scope: &str,
) -> (String, String, String) {
    let (jar, token, id, _) = open_login_with(app, name, registered, scope, false).await;
    (jar, token, id)
}

/// [`open_login_for`], with the client's secret when it has one.
async fn open_login_with(
    app: &axum::Router,
    name: &str,
    registered: &str,
    scope: &str,
    private: bool,
) -> (String, String, String, Option<String>) {
    let (_, _, registered) = post_json(
        app,
        "/oauth2/default/registration",
        &serde_json::json!({
            "client_name": name,
            "redirect_uris": ["https://app.example/cb"],
            "scope": registered,
            "application_type": if private { "private" } else { "public" },
            "grant_types": if private { vec!["authorization_code", "refresh_token"] } else { vec!["authorization_code"] },
        }),
    )
    .await;
    let id = registered["client_id"].as_str().expect("id").to_owned();
    // Anything after an `&` in `scope` is more of the query, as it is.
    let (scope, extra) = scope
        .split_once('&')
        .map_or((scope, String::new()), |(s, e)| (s, format!("&{e}")));
    let authorized = get_raw(
        app,
        &format!("/oauth2/default/authorize?response_type=code&client_id={id}&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256&state=st&scope={}{extra}", scope.replace(' ', "%20").replace('/', "%2F")),
    )
    .await;
    let jar = merge_cookies("", &authorized);
    let shown = app
        .clone()
        .oneshot(
            Request::get("/oauth2/default/provider/login")
                .header("cookie", &jar)
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    let jar = merge_cookies(&jar, &shown);
    let (jar, page) = sign_in_state(app, &jar).await;
    let token = page["csrf_token"].as_str().expect("csrf token").to_owned();
    let secret = registered["client_secret"].as_str().map(str::to_owned);
    (jar, token, id, secret)
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_second_factor_comes_before_the_binding() {
    use openemr_auth::totp::{PERIOD, base32_decode, code};
    use openemr_db::site_keys::SiteKeys;
    const SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
    let live = Live::begin(&[("rest_api", "1"), ("site_addr_oath", "https://emr.example")]).await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let mut conn = pool.acquire().await.expect("conn");
    let stored = SiteKeys::new(live.site.path())
        .encrypt_for_database(&mut conn, SECRET, true)
        .await
        .expect("encrypt");
    sqlx::query("INSERT INTO login_mfa_registrations (user_id, name, method, var1) VALUES (9450, 'phone', 'TOTP', $1)")
        .bind(stored)
        .execute(&pool)
        .await
        .expect("registration");

    let (jar, token, id) = open_login(&app, "AC4 mfa test").await;
    let asked = app
        .clone()
        .oneshot(login_post(
            &jar,
            &format!(
                "username=ac4_oli&password=correct+horse&user_role=api&csrf_token_form={token}"
            ),
        ))
        .await
        .expect("response");
    assert_eq!(asked.status(), StatusCode::SEE_OTHER);
    let jar = merge_cookies(&jar, &asked);
    let (jar, page) = sign_in_state(&app, &jar).await;
    assert_eq!(page["step"], "code", "the code step");

    let wrong = app
        .clone()
        .oneshot(login_post(
            &jar,
            &format!("mfa_type=TOTP&mfa_token=000000&user_role=api&csrf_token_form={token}"),
        ))
        .await
        .expect("response");
    let jar = merge_cookies(&jar, &wrong);
    let (jar, page) = sign_in_state(&app, &jar).await;
    assert_eq!(page["message"], "Sorry, Invalid code!");
    assert_eq!(page["step"], "code");
    let logged: String = sqlx::query_scalar(
        "SELECT convert_from(decode(comments, 'base64'), 'UTF8') FROM log WHERE event = 'mfa' AND \"user\" = 'ac4_oli' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .expect("audited");
    assert!(
        logged.ends_with("OAuth2 MFA (TOTP) code incorrect"),
        "{logged}"
    );

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("now")
        .as_secs();
    let right = code(&base32_decode(SECRET).expect("key"), now / PERIOD);
    let signed = app
        .clone()
        .oneshot(login_post(
            &jar,
            &format!("mfa_type=TOTP&mfa_token={right}&user_role=api&csrf_token_form={token}"),
        ))
        .await
        .expect("response");
    assert_eq!(signed.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        signed.headers()["location"],
        "https://emr.example/oauth2/default/scope-authorize-confirm"
    );
    let fails: Option<i64> =
        sqlx::query_scalar("SELECT mfa_fail_counter::int8 FROM users_secure WHERE id = 9450")
            .fetch_one(&pool)
            .await
            .expect("counter");
    assert_eq!(fails.unwrap_or(0), 0, "a passed code clears the counter");

    sqlx::query("DELETE FROM login_mfa_registrations WHERE user_id = 9450")
        .execute(&pool)
        .await
        .expect("clean");
    sqlx::query("DELETE FROM oauth_clients WHERE client_id = $1")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("clean");
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    drop(conn);
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn consent_issues_a_code_or_denies() {
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let registered = "openid fhirUser offline_access patient/Patient.rs patient/Observation.rs";
    let asked = "openid fhirUser offline_access patient/Patient.rs patient/Observation.rs";
    let (jar, token, id) = open_login_for(&app, "AC4 consent test", registered, asked).await;
    let signed = app
        .clone()
        .oneshot(login_post(&jar, &format!("username=ac4_oli&password=correct+horse&user_role=api&persist_login=1&csrf_token_form={token}")))
        .await
        .expect("response");
    assert_eq!(signed.status(), StatusCode::SEE_OTHER);
    let jar = merge_cookies(&jar, &signed);

    let page = app
        .clone()
        .oneshot(
            Request::get("/oauth2/default/scope-authorize-confirm")
                .header("cookie", &jar)
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(page.status(), StatusCode::SEE_OTHER, "AC4.107");
    assert_eq!(page.headers()["location"], "/oauth/authorize");
    let jar = merge_cookies(&jar, &page);
    let jar = consent_state(&app, &jar).await;

    let bad = app
        .clone()
        .oneshot(consent_post(&jar, "csrf_token_form=nope&proceed=1"))
        .await
        .expect("response");
    assert_eq!(
        bad.status(),
        StatusCode::BAD_REQUEST,
        "a wrong token ends the request"
    );
    let after = app
        .clone()
        .oneshot(consent_post(
            &jar,
            &format!("csrf_token_form={token}&proceed=1"),
        ))
        .await
        .expect("response");
    assert_eq!(
        after.status(),
        StatusCode::NO_CONTENT,
        "nothing held any more"
    );

    let (id2, code, secret) = consent_proceeds(&app, &pool, registered, asked).await;
    code_exchanged(&live, &id2, &code, secret.as_deref()).await;
    let id3 = consent_denied(&app, registered).await;

    for id in [&id, &id2, &id3] {
        for sql in [
            "DELETE FROM api_token WHERE client_id = $1",
            "DELETE FROM api_refresh_token WHERE client_id = $1",
            "DELETE FROM oauth_auth_code_revocations WHERE client_id = $1",
        ] {
            sqlx::query(sql)
                .bind(id)
                .execute(&pool)
                .await
                .expect("clean");
        }
        sqlx::query("DELETE FROM oauth_trusted_user WHERE client_id = $1")
            .bind(id)
            .execute(&pool)
            .await
            .expect("clean");
        sqlx::query("DELETE FROM oauth_clients WHERE client_id = $1")
            .bind(id)
            .execute(&pool)
            .await
            .expect("clean");
    }
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    live.finish().await;
}

/// What the consent page reads (`AC4.185`), checked; the cookies after it.
async fn consent_state(app: &axum::Router, jar: &str) -> String {
    let response = app
        .clone()
        .oneshot(
            Request::get("/oauth2/default/consent/state")
                .header("cookie", jar)
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let jar = merge_cookies(jar, &response);
    let page: serde_json::Value = serde_json::from_str(&text(response).await).expect("json");
    assert_eq!(page["client_name"], "AC4 consent test");
    assert_eq!(page["username"], "ac4_oli");
    assert_eq!(
        page["carried"],
        serde_json::json!(["openid"]),
        "carried as given"
    );
    assert_eq!(
        page["scopes"],
        serde_json::json!([{
            "value": "fhirUser",
            "label": "Identity Information - Permission to retrieve information about the current logged-in user",
        }])
    );
    assert!(
        page["offline_until"]
            .as_str()
            .is_some_and(|d| d.len() == 10)
    );
    let keys: Vec<&str> = page["cards"]
        .as_array()
        .expect("cards")
        .iter()
        .filter_map(|c| c["key"].as_str())
        .collect();
    assert_eq!(keys, ["patient-Observation", "patient-Patient"], "AC4.164");
    let observation = &page["cards"][0];
    assert!(
        observation["categories"]
            .as_array()
            .is_some_and(|c| c.len() == 6),
        "every ONC category: {observation}"
    );
    assert_eq!(
        observation["actions"],
        serde_json::json!([
            {"value": "r", "label": observation["actions"][0]["label"]},
            {"value": "s", "label": observation["actions"][1]["label"]},
        ])
    );
    jar
}

fn form_encode_test(value: &str) -> String {
    openemr_server::authorize::form_encode(value)
}

fn consent_post(jar: &str, body: &str) -> Request<Body> {
    Request::post("/oauth2/default/device/code")
        .header("cookie", jar)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(body.to_owned()))
        .expect("request")
}

/// `AC4.113`: a failure while the code is issued says nothing of itself,
/// sends no code, and ends the request.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_failure_at_consent_ends_the_request() {
    const GONE: &str = "DROP TRIGGER IF EXISTS zz_refuse_consent ON oauth_trusted_user; \
                        DROP FUNCTION IF EXISTS zz_refuse_consent();";
    const REFUSE: &str = "CREATE FUNCTION zz_refuse_consent() RETURNS trigger LANGUAGE plpgsql \
         AS $$ BEGIN RAISE EXCEPTION 'synthetic detail'; END $$; \
         CREATE TRIGGER zz_refuse_consent BEFORE INSERT ON oauth_trusted_user \
         FOR EACH ROW EXECUTE FUNCTION zz_refuse_consent();";
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let app = &live.app;
    login_fixture(&live.pool).await;
    let (jar, token, id) = open_login_for(app, "AC4 failure test", "openid", "openid").await;
    let signed = app
        .clone()
        .oneshot(login_post(
            &jar,
            &format!(
                "username=ac4_oli&password=correct+horse&user_role=api&csrf_token_form={token}"
            ),
        ))
        .await
        .expect("response");
    let jar = merge_cookies(&jar, &signed);
    for sql in [GONE, REFUSE] {
        sqlx::raw_sql(sql).execute(&live.pool).await.expect("late");
    }
    let answer = format!("csrf_token_form={token}&proceed=1&scope%5Bopenid%5D=openid");
    let failed = app
        .clone()
        .oneshot(consent_post(&jar, &answer))
        .await
        .expect("response");
    sqlx::raw_sql(GONE).execute(&live.pool).await.expect("gone");
    let status = failed.status();
    let to = failed.headers().get("location").cloned();
    let body = text(failed).await;
    let again = app
        .clone()
        .oneshot(consent_post(&jar, &answer))
        .await
        .expect("response");
    forget_client(&live.pool, &id).await;
    live.finish().await;
    assert_eq!((status, to), (StatusCode::INTERNAL_SERVER_ERROR, None));
    let problem: serde_json::Value = serde_json::from_str(&body).expect("a problem document");
    assert_eq!(problem["code"], "internal_server_error");
    assert!(!body.contains("synthetic"), "{body}");
    assert_eq!(again.status(), StatusCode::NO_CONTENT, "nothing held");
}

/// `deny` sends `access_denied` after the request's `state` (`AC4.109`);
/// the denied client's id.
async fn consent_denied(app: &axum::Router, registered: &str) -> String {
    // And deny.
    let (jar, token, id3) = open_login_for(app, "AC4 consent test 3", registered, "openid").await;
    let signed = app
        .clone()
        .oneshot(login_post(
            &jar,
            &format!(
                "username=ac4_oli&password=correct+horse&user_role=api&csrf_token_form={token}"
            ),
        ))
        .await
        .expect("response");
    let jar = merge_cookies(&jar, &signed);
    let denied = app
        .clone()
        .oneshot(consent_post(
            &jar,
            &format!("csrf_token_form={token}&deny=1&proceed=1"),
        ))
        .await
        .expect("response");
    assert_eq!(denied.status(), StatusCode::FOUND);
    assert_eq!(
        denied.headers()["location"],
        "https://app.example/cb?state=st&error=access_denied&error_description=The+resource+owner+or+authorization+server+denied+the+request.&hint=The+user+denied+the+request&message=The+resource+owner+or+authorization+server+denied+the+request."
    );

    id3
}

/// `proceed` with a narrowed answer issues a code bound to what was
/// granted (`AC4.110`–`AC4.112`); the client's id.
async fn consent_proceeds(
    app: &axum::Router,
    pool: &sqlx::PgPool,
    registered: &str,
    asked: &str,
) -> (String, String, Option<String>) {
    // Again, to proceed with a narrowed answer.
    let (jar, token, id2, secret) = open_login_with(
        app,
        "AC4 consent test 2",
        registered,
        &format!("{asked}&nonce=n-0S6"),
        true,
    )
    .await;
    let signed = app
        .clone()
        .oneshot(login_post(
            &jar,
            &format!(
                "username=ac4_oli&password=correct+horse&user_role=api&csrf_token_form={token}"
            ),
        ))
        .await
        .expect("response");
    let jar = merge_cookies(&jar, &signed);
    let lab =
        form_encode_test("http://terminology.hl7.org/CodeSystem/observation-category|laboratory");
    let answer = format!(
        "csrf_token_form={token}&proceed=1&scope%5Bopenid%5D=openid&scope%5BfhirUser%5D=fhirUser&scope%5Boffline_access%5D=offline_access\
         &grant%5Bpatient-Patient%5D%5Bactions%5D%5B%5D=r\
         &grant%5Bpatient-Observation%5D%5Bactions%5D%5B%5D=r&grant%5Bpatient-Observation%5D%5Bactions%5D%5B%5D=s\
         &grant%5Bpatient-Observation%5D%5Bcategories%5D%5B%5D={lab}"
    );
    let done = app
        .clone()
        .oneshot(consent_post(&jar, &answer))
        .await
        .expect("response");
    assert_eq!(done.status(), StatusCode::FOUND);
    let location = done.headers()["location"]
        .to_str()
        .expect("location")
        .to_owned();
    assert!(
        location.starts_with("https://app.example/cb?code="),
        "{location}"
    );
    assert!(location.ends_with("&state=st"), "{location}");
    let code = location["https://app.example/cb?code=".len()..location.len() - "&state=st".len()]
        .to_owned();
    let (stored, cache, persist): (String, String, i16) = sqlx::query_as(
        "SELECT code, session_cache, persist_login FROM oauth_trusted_user WHERE client_id = $1",
    )
    .bind(&id2)
    .fetch_one(pool)
    .await
    .expect("trusted user");
    assert_ne!(stored, code, "only the code's digest is kept");
    assert_eq!(stored, openemr_server::oauth_consent::code_digest(&code));
    assert_eq!(persist, 0);
    let issued: openemr_server::oauth_consent::Issued =
        serde_json::from_str(&cache).expect("cache");
    assert_eq!(
        issued.scopes,
        [
            "openid",
            "fhirUser",
            "offline_access",
            "patient/Patient.r",
            "patient/Observation.rs?category=http://terminology.hl7.org/CodeSystem/observation-category|laboratory"
        ]
    );
    assert!(issued.refresh);
    assert_eq!(
        issued.code_challenge.as_deref(),
        Some("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM")
    );

    (id2, code, secret)
}

fn token_post(body: &str) -> Request<Body> {
    Request::post("/oauth2/default/token")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(body.to_owned()))
        .expect("request")
}

async fn token_answer(app: &axum::Router, body: &str) -> (StatusCode, serde_json::Value) {
    let response = app
        .clone()
        .oneshot(token_post(body))
        .await
        .expect("response");
    let status = response.status();
    let body = text(response).await;
    (
        status,
        serde_json::from_str(&body).unwrap_or(serde_json::Value::Null),
    )
}

fn jwt_part(jwt: &str, index: usize) -> serde_json::Value {
    use base64::Engine as _;
    let part = jwt.split('.').nth(index).expect("part");
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(part)
        .expect("base64");
    serde_json::from_slice(&bytes).expect("json")
}

/// The code is exchanged once for tokens (`AC4.114`–`AC4.121`,
/// `AC4.129`–`AC4.135`).
async fn code_exchanged(live: &Live, id: &str, code: &str, secret: Option<&str>) {
    use base64::Engine as _;
    let app = &live.app;
    let secret = token_refusals(app, id, code, secret).await;
    a_code_lives_a_minute(live, id, code, &secret).await;
    let exchange = format!(
        "grant_type=authorization_code&code={code}&client_id={id}&client_secret={}&code_verifier=dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
        openemr_server::authorize::form_encode(&secret)
    );
    let response = app
        .clone()
        .oneshot(token_post(&exchange))
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["pragma"], "no-cache");
    let body: serde_json::Value = serde_json::from_str(&text(response).await).expect("json");
    assert_eq!(body["token_type"], "Bearer");
    assert_eq!(body["expires_in"], 3600);
    assert_eq!(
        body["scope"],
        "openid fhirUser offline_access patient/Patient.r patient/Observation.rs?category=http://terminology.hl7.org/CodeSystem/observation-category|laboratory nonce",
        "with the nonce AC4.159 adds"
    );
    let access = body["access_token"].as_str().expect("access token");
    let claims = jwt_part(access, 1);
    assert_eq!(
        jwt_part(access, 0),
        serde_json::json!({"typ": "JWT", "alg": "RS256"})
    );
    assert_eq!(claims["aud"], id);
    assert_eq!(claims["iss"], "https://emr.example/oauth2/default");
    assert_eq!(claims["scopes"][0], "openid");
    let keys = {
        let mut conn = live.pool.acquire().await.expect("conn");
        openemr_db::oauth_keys::ensure(
            &mut conn,
            &openemr_db::site_keys::SiteKeys::new(live.site.path()),
        )
        .await
        .expect("keys")
    };
    let (input, signature) = access.rsplit_once('.').expect("signed");
    let signature = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(signature)
        .expect("signature");
    assert!(
        keys.verifier.verify_rs256(input.as_bytes(), &signature),
        "signed with the server's key"
    );
    let (scope, user): (String, String) =
        sqlx::query_as("SELECT scope, user_id FROM api_token WHERE token = $1")
            .bind(claims["jti"].as_str().expect("jti"))
            .fetch_one(&live.pool)
            .await
            .expect("stored by its id");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&scope).expect("scope json"),
        claims["scopes"]
    );
    assert_eq!(claims["sub"], user);
    let refresh = body["refresh_token"].as_str().expect("refresh token");
    let kept: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM api_refresh_token WHERE token = $1 AND client_id = $2",
    )
    .bind(openemr_server::oauth_consent::code_digest(refresh))
    .bind(id)
    .fetch_one(&live.pool)
    .await
    .expect("refresh");
    assert_eq!(kept, 1, "the refresh token is kept as its digest");
    let identity = jwt_part(body["id_token"].as_str().expect("id token"), 1);
    assert_eq!(identity["sub"], user);
    assert_eq!(identity["aud"], id);
    assert_eq!(
        identity["fhirUser"],
        format!("https://emr.example/apis/default/fhir/Person/{user}")
    );
    assert!(identity.get("email_verified").is_none());
    assert_eq!(identity["nonce"], "n-0S6", "AC4.98");

    let old_jti = claims["jti"].as_str().expect("jti").to_owned();
    refreshed(live, id, &secret, refresh, &old_jti).await;
    let (status, body) = token_answer(app, &exchange).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["hint"], "Authorization code has been revoked",
        "a code is redeemed once"
    );
}

/// `AC4.77`: a code is good for 60 seconds, and refused after.
async fn a_code_lives_a_minute(live: &Live, id: &str, code: &str, secret: &str) {
    let find = "SELECT session_cache FROM oauth_trusted_user WHERE client_id = $1";
    let kept: String = sqlx::query_scalar(find)
        .bind(id)
        .fetch_one(&live.pool)
        .await
        .expect("trusted user");
    let mut cache: serde_json::Value = serde_json::from_str(&kept).expect("json");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("now")
        .as_secs();
    let until = cache["expires_at"].as_u64().expect("expiry");
    assert!((now..=now + 60).contains(&until), "{until} from {now}");
    cache["expires_at"] = (now - 1).into();
    let put = async |cache: &str| {
        sqlx::query("UPDATE oauth_trusted_user SET session_cache = $1 WHERE client_id = $2")
            .bind(cache)
            .bind(id)
            .execute(&live.pool)
            .await
            .expect("cache");
    };
    put(&cache.to_string()).await;
    let (status, body) = token_answer(
        &live.app,
        &format!(
            "grant_type=authorization_code&code={code}&client_id={id}&client_secret={}&code_verifier=dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
            openemr_server::authorize::form_encode(secret)
        ),
    )
    .await;
    assert_eq!(
        (status, body["hint"].as_str()),
        (
            StatusCode::BAD_REQUEST,
            Some("Authorization code has expired")
        )
    );
    put(&kept).await;
}

/// The token request's refusals before the code is spent; the secret.
async fn token_refusals(app: &axum::Router, id: &str, code: &str, secret: Option<&str>) -> String {
    let (status, body) = token_answer(app, "code=x").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error_description"],
        "The grant_type parameter is required"
    );
    let (_, body) = token_answer(app, "grant_type=nothing").await;
    assert_eq!(body["error"], "unsupported_grant_type");
    let (status, body) = token_answer(
        app,
        &format!("grant_type=authorization_code&code=nope&client_id={id}"),
    )
    .await;
    assert_eq!(
        (status, body["error_description"].as_str()),
        (StatusCode::BAD_REQUEST, Some("Bad request"))
    );
    let secret = secret.expect("a confidential client");
    let (status, body) = token_answer(
        app,
        &format!("grant_type=authorization_code&code={code}&client_id={id}&client_secret=wrong"),
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("invalid_client")),
        "{body}"
    );

    secret.to_owned()
}

/// A signed assertion from the test client's key.
fn assertion_for(
    signer: &openemr_auth::oauth_keys::Signer,
    kid: &str,
    claims: &serde_json::Value,
) -> String {
    use base64::Engine as _;
    let encode = |v: &serde_json::Value| {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string())
    };
    let input = format!(
        "{}.{}",
        encode(&serde_json::json!({"alg": "RS384", "typ": "JWT", "kid": kid})),
        encode(claims)
    );
    let signature = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(signer.sign_rs384(input.as_bytes()));
    format!("{input}.{signature}")
}

/// A code for `id`, through sign-in and consent.
async fn code_for(app: &axum::Router, jar: &str, token: &str) -> String {
    let signed = app
        .clone()
        .oneshot(login_post(
            jar,
            &format!(
                "username=ac4_oli&password=correct+horse&user_role=api&csrf_token_form={token}"
            ),
        ))
        .await
        .expect("response");
    let jar = merge_cookies(jar, &signed);
    let done = app
        .clone()
        .oneshot(consent_post(
            &jar,
            &format!("csrf_token_form={token}&proceed=1&scope%5Bopenid%5D=openid&grant%5Bpatient-Patient%5D%5Bactions%5D%5B%5D=r"),
        ))
        .await
        .expect("response");
    let location = done.headers()["location"].to_str().expect("location");
    location["https://app.example/cb?code=".len()..]
        .split('&')
        .next()
        .expect("code")
        .to_owned()
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_client_authenticates_by_assertion() {
    use openemr_auth::oauth_keys::{Signer, Verifier, new_key_pair};
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let (private, public) = new_key_pair("client pass").expect("key");
    let signer = Signer::from_encrypted_pem(&private, "client pass").expect("signer");
    let mut jwk = Verifier::from_pem(&public).expect("verifier").jwk();
    jwk["kid"] = "k1".into();
    let (other_private, _) = new_key_pair("other").expect("key");
    let other = Signer::from_encrypted_pem(&other_private, "other").expect("signer");

    let (jar, token, id, _) = open_login_with(
        &app,
        "AC4 assertion test",
        "openid patient/Patient.rs",
        "openid patient/Patient.rs",
        true,
    )
    .await;
    sqlx::query("UPDATE oauth_clients SET jwks = $1 WHERE client_id = $2")
        .bind(serde_json::json!({"keys": [jwk]}).to_string())
        .bind(&id)
        .execute(&pool)
        .await
        .expect("jwks");
    let code = code_for(&app, &jar, &token).await;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("now")
        .as_secs();
    let claims = |jti: &str| serde_json::json!({"iss": id, "sub": id, "aud": "https://emr.example/oauth2/default/token", "jti": jti, "iat": now, "exp": now + 300});
    let request = |assertion: &str| {
        format!(
            "grant_type=authorization_code&code={code}&code_verifier=dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk\
             &client_assertion_type=urn%3Aietf%3Aparams%3Aoauth%3Aclient-assertion-type%3Ajwt-bearer&client_assertion={assertion}"
        )
    };
    let mut wrong_issuer = claims("j0");
    wrong_issuer["iss"] = "someone".into();
    let (status, body) =
        token_answer(&app, &request(&assertion_for(&signer, "k1", &wrong_issuer))).await;
    assert_eq!(
        (status, body["hint"].as_str()),
        (StatusCode::BAD_REQUEST, Some("Invalid issuer claim"))
    );
    let mut no_jti = claims("x");
    no_jti.as_object_mut().expect("claims").remove("jti");
    let (_, body) = token_answer(&app, &request(&assertion_for(&signer, "k1", &no_jti))).await;
    assert_eq!(body["hint"], "Missing jti claim");
    let mut elsewhere = claims("j1");
    elsewhere["aud"] = "https://elsewhere.example/token".into();
    for refused in [
        assertion_for(&signer, "k1", &elsewhere),
        assertion_for(&other, "k1", &claims("j2")),
    ] {
        let (status, body) = token_answer(&app, &request(&refused)).await;
        assert_eq!(
            (status, body["error"].as_str()),
            (StatusCode::BAD_REQUEST, Some("invalid_client")),
            "{body}"
        );
    }
    let (status, _) = token_answer(
        &app,
        &request(&assertion_for(&signer, "unknown", &claims("j3"))),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "no key with that kid");

    unread_assertions(&app, &request).await;

    let accepted = assertion_for(&signer, "k1", &claims("j4"));
    let (status, body) = token_answer(&app, &request(&accepted)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let access = body["access_token"].as_str().expect("access").to_owned();
    let recorded: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM jwt_grant_history WHERE client_id = $1 AND jti = 'j4'",
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .expect("history");
    assert_eq!(recorded, 1);
    let (status, body) = token_answer(&app, &request(&accepted)).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_client")),
        "a jti is used once"
    );
    let sign = |jti: &str| assertion_for(&signer, "k1", &claims(jti));
    let forged = assertion_for(&other, "k1", &claims("i0"));
    introspected_by_assertion(&live, &id, &access, &sign, &forged).await;
    key_set_address_checked_again(&live, &id, &request(&sign("j5"))).await;

    forget_client(&pool, &id).await;
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    live.finish().await;
}

/// An assertion that is no JWT, or names no client, is no client's (`AC4.115`).
async fn unread_assertions(app: &axum::Router, request: &dyn Fn(&str) -> String) {
    for unread in ["nonsense", "e30.e30.c2ln"] {
        let (status, body) = token_answer(app, &request(unread)).await;
        assert_eq!(
            (status, body["error"].as_str()),
            (StatusCode::UNAUTHORIZED, Some("invalid_client")),
            "{unread}"
        );
    }
}

/// The form fields that carry a client's assertion.
fn asserted(assertion: &str) -> String {
    format!(
        "client_assertion_type=urn%3Aietf%3Aparams%3Aoauth%3Aclient-assertion-type%3Ajwt-bearer&client_assertion={assertion}"
    )
}

/// `AC4.117`: a key set's address is checked again before each fetch, so one
/// that has become unsafe since the client registered is not fetched.
async fn key_set_address_checked_again(live: &Live, id: &str, request: &str) {
    exec(
        &live.pool,
        "UPDATE oauth_clients SET jwks = NULL, jwks_uri = 'https://127.0.0.1/jwks' WHERE client_id = $1",
        id,
    )
    .await;
    let (status, body) = token_answer(&live.app, request).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("invalid_client")),
        "{body}"
    );
    let logged: String = sqlx::query_scalar(
        "SELECT convert_from(decode(comments, 'base64'), 'UTF8') FROM log WHERE event = 'oauth-jwks-uri-rejected' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&live.pool)
    .await
    .expect("audited");
    let begins = format!("jwks_uri rejected at read path for client_id={id}: ");
    assert!(logged.starts_with(&begins), "{logged}");
}

/// `AC4.137`: introspection takes an assertion as the token endpoint does,
/// and says nothing but "not active" to a caller it does not know.
async fn introspected_by_assertion(
    live: &Live,
    id: &str,
    token: &str,
    sign: &dyn Fn(&str) -> String,
    forged: &str,
) {
    let ask = async |form: String| {
        let request = Request::post("/oauth2/default/introspect")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from(format!("token={token}&{form}")))
            .expect("request");
        let response = live.app.clone().oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_str::<serde_json::Value>(&text(response).await).expect("json")
    };
    let once = asserted(&sign("i1"));
    assert_eq!(ask(once.clone()).await["active"], true);
    let named = format!("{}&client_id={id}", asserted(&sign("i2")));
    assert_eq!(ask(named).await["active"], true);
    let inactive = serde_json::json!({"active": false});
    for (why, form) in [
        ("used once", once),
        (
            "another client's id",
            format!("{}&client_id=another", asserted(&sign("i3"))),
        ),
        ("another key", asserted(forged)),
        ("not a JWT", asserted("nonsense")),
        ("no subject", asserted("e30.e30.c2ln")),
        (
            "another type",
            format!("client_assertion_type=x&client_assertion={}", sign("i4")),
        ),
        ("no secret", format!("client_id={id}")),
    ] {
        assert_eq!(ask(form).await, inactive, "{why}");
    }
    let enable = async |on: i32| {
        sqlx::query("UPDATE oauth_clients SET is_enabled = $1 WHERE client_id = $2")
            .bind(on)
            .bind(id)
            .execute(&live.pool)
            .await
            .expect("enabled or not");
    };
    enable(0).await;
    assert_eq!(ask(asserted(&sign("i5"))).await, inactive, "disabled");
    enable(1).await;
    assert_eq!(ask(asserted(&sign("i6"))).await["active"], true);
}

/// `AC4.120`, `AC4.121`: a code is for the client and the address it was
/// issued for, and an attempt with it that fails those checks spends it.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_code_is_only_for_its_client_and_address() {
    const VERIFIER: &str = "code_verifier=dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    const HERE: &str = "&redirect_uri=https%3A%2F%2Fapp.example%2Fcb";
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let app = live.app.clone();
    login_fixture(&live.pool).await;
    let scopes = "openid patient/Patient.rs";
    let open = async |name: &str, extra: &str| {
        let asked = format!("{scopes}{extra}");
        let (jar, token, id, secret) = open_login_with(&app, name, scopes, &asked, true).await;
        let secret = form_encode_test(&secret.expect("a secret"));
        (jar, token, format!("client_id={id}&client_secret={secret}"))
    };
    let (_, _, thief) = open("AC4 other client", "").await;
    // What the authorization request sent, who then asks and with what
    // address, and the refusal; none when it is the right one.
    for (sent, stolen, address, refusal) in [
        (
            HERE,
            true,
            HERE,
            Some("Authorization code was not issued to this client"),
        ),
        (HERE, false, "", Some("Check the `redirect_uri` parameter")),
        ("", false, HERE, Some("Invalid redirect URI")),
        (HERE, false, HERE, None),
    ] {
        let (jar, token, own) = open("AC4 code owner", sent).await;
        let code = code_for(&app, &jar, &token).await;
        let ask = |client: &str, address: &str| {
            format!("grant_type=authorization_code&code={code}&{VERIFIER}&{client}{address}")
        };
        // An address the client never registered is refused before the code is read.
        let away = "&redirect_uri=https%3A%2F%2Fevil.example%2Fcb";
        let (status, body) = token_answer(&app, &ask(&own, away)).await;
        assert_eq!(
            (status, body["error"].as_str()),
            (StatusCode::UNAUTHORIZED, Some("invalid_client")),
            "{body}"
        );
        let client = if stolen { &thief } else { &own };
        let (status, body) = token_answer(&app, &ask(client, address)).await;
        if refusal.is_none() {
            assert_eq!(status, StatusCode::OK, "{body}");
            continue;
        }
        assert_eq!(
            (status, body["error"].as_str(), body["hint"].as_str()),
            (StatusCode::BAD_REQUEST, Some("invalid_request"), refusal),
            "{body}"
        );
        assert!(body.get("access_token").is_none());
        let (_, body) = token_answer(&app, &ask(&own, sent)).await;
        assert_eq!(
            body["hint"], "Authorization code has been revoked",
            "{refusal:?}"
        );
    }
    live.finish().await;
}

/// Post `body` to the sign-in; the cookies after it, and what the page then shows.
async fn sign_in_step(
    app: &axum::Router,
    jar: &str,
    body: &str,
) -> (Option<String>, String, serde_json::Value) {
    let answered = app
        .clone()
        .oneshot(login_post(jar, body))
        .await
        .expect("response");
    let next = answered.headers()["location"]
        .to_str()
        .expect("location")
        .to_owned();
    let jar = merge_cookies(jar, &answered);
    if next.ends_with("/scope-authorize-confirm") {
        return (Some(next), jar, serde_json::Value::Null);
    }
    let (jar, page) = sign_in_state(app, &jar).await;
    (None, jar, page)
}

/// `AC4.103`, `AC4.104`: a code is taken only from a login whose password
/// passed, with the form's token, and while the account is as it was then.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_second_factor_is_for_the_login_that_waits() {
    use openemr_auth::totp::{PERIOD, base32_decode, code};
    use openemr_db::site_keys::SiteKeys;
    const SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
    const REFUSED: &str = "Sorry, verify the information you have entered is correct";
    let live = Live::begin(&[("rest_api", "1"), ("site_addr_oath", "https://emr.example")]).await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    let right = || {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("now")
            .as_secs();
        code(&base32_decode(SECRET).expect("key"), now / PERIOD)
    };
    for change in [
        "UPDATE users_secure SET password = 'changed' WHERE id = 9450",
        "UPDATE users SET active = 0 WHERE id = 9450",
    ] {
        login_fixture(&pool).await;
        let mut conn = pool.acquire().await.expect("conn");
        let stored = SiteKeys::new(live.site.path())
            .encrypt_for_database(&mut conn, SECRET, true)
            .await
            .expect("encrypt");
        drop(conn);
        sqlx::query("INSERT INTO login_mfa_registrations (user_id, name, method, var1) VALUES (9450, 'phone', 'TOTP', $1)")
            .bind(stored)
            .execute(&pool)
            .await
            .expect("registration");
        let (jar, token, _) = open_login(&app, "AC4 waiting login").await;
        let step = |kind: &str, code: &str, token: &str| {
            format!("mfa_type={kind}&mfa_token={code}&user_role=api&csrf_token_form={token}")
        };
        // The right code, before any password.
        let (next, jar, page) = sign_in_step(&app, &jar, &step("TOTP", &right(), &token)).await;
        assert_eq!(next, None);
        assert_eq!(
            (&page["step"], &page["message"]),
            (&"password".into(), &REFUSED.into()),
            "{page}"
        );
        let (_, jar, page) = sign_in_step(
            &app,
            &jar,
            &format!(
                "username=ac4_oli&password=correct+horse&user_role=api&csrf_token_form={token}"
            ),
        )
        .await;
        assert_eq!(page["step"], "code");
        let (next, jar, page) = sign_in_step(&app, &jar, &step("TOTP", &right(), "forged")).await;
        assert_eq!((next, &page["step"]), (None, &"code".into()), "{page}");
        let (next, jar, page) = sign_in_step(&app, &jar, &step("SMS", &right(), &token)).await;
        assert_eq!(
            (next, &page["message"]),
            (None, &"Sorry, Invalid code!".into()),
            "{page}"
        );
        // The account changes; the right code no longer signs in, nor later.
        sqlx::raw_sql(change).execute(&pool).await.expect("changed");
        let (next, jar, page) = sign_in_step(&app, &jar, &step("TOTP", &right(), &token)).await;
        assert_eq!(next, None, "{change}");
        assert_eq!(
            (&page["step"], &page["message"]),
            (&"password".into(), &REFUSED.into()),
            "{change}: {page}"
        );
        let consent = Request::get("/oauth2/default/consent/state")
            .header("cookie", &jar)
            .body(Body::empty())
            .expect("request");
        let consent = app.clone().oneshot(consent).await.expect("response");
        assert_ne!(consent.status(), StatusCode::OK, "{change}");
        sqlx::query("DELETE FROM login_mfa_registrations WHERE user_id = 9450")
            .execute(&pool)
            .await
            .expect("clean");
    }
    live.finish().await;
}

/// `AC4.172`, `AC4.190`: who may not see patients, or is no longer who signed
/// in, neither searches nor chooses one: the app is told, and the request ends.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_patient_is_chosen_only_by_who_may_see_them() {
    const NO_GROUP: &str = "DELETE FROM gacl_groups_aro_map WHERE aro_id = 9450";
    const NEW_PASSWORD: &str = "UPDATE users_secure SET password = 'changed' WHERE id = 9450";
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    let scopes = "openid launch/patient patient/Patient.rs";
    for (change, choosing) in [
        (NO_GROUP, false),
        (NO_GROUP, true),
        (NEW_PASSWORD, false),
        (NEW_PASSWORD, true),
    ] {
        login_fixture(&pool).await;
        let (jar, token, _) = open_login_for(&app, "AC4 no patients", scopes, scopes).await;
        let body = format!(
            "username=ac4_oli&password=correct+horse&user_role=api&csrf_token_form={token}"
        );
        let signed = app
            .clone()
            .oneshot(login_post(&jar, &body))
            .await
            .expect("response");
        let jar = merge_cookies(&jar, &signed);
        let read = |path: &str| {
            Request::get(format!("/oauth2/default/smart/{path}"))
                .header("cookie", &jar)
                .body(Body::empty())
                .expect("request")
        };
        let state = async || {
            let request = read("patient-select/state?search%5Blname%5D=a");
            app.clone()
                .oneshot(request)
                .await
                .expect("response")
                .status()
        };
        assert_eq!(state().await, StatusCode::OK, "before");
        sqlx::raw_sql(change).execute(&pool).await.expect("changed");
        assert_eq!(state().await, StatusCode::FORBIDDEN, "{change}");
        let request = if choosing {
            Request::post("/oauth2/default/smart/patient-select-confirm")
                .header("cookie", &jar)
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "csrf_token={token}&patient_id=9a0e0000-0000-4000-8000-0000000000aa"
                )))
                .expect("request")
        } else {
            read("patient-select")
        };
        let ended = app.clone().oneshot(request).await.expect("response");
        let location = ended.headers()["location"].to_str().expect("location");
        assert!(
            location.starts_with("https://app.example/cb?")
                && location.contains("error=access_denied")
                && location.contains("No+access+to+patient+data+for+this+user"),
            "{change}: {location}"
        );
        assert_eq!(state().await, StatusCode::NOT_FOUND, "ended: {change}");
    }
    live.finish().await;
}

/// Remove a test client and what was issued to it.
async fn forget_client(pool: &sqlx::PgPool, id: &str) {
    for sql in [
        "DELETE FROM jwt_grant_history WHERE client_id = $1",
        "DELETE FROM api_token WHERE client_id = $1",
        "DELETE FROM api_refresh_token WHERE client_id = $1",
        "DELETE FROM oauth_auth_code_revocations WHERE client_id = $1",
        "DELETE FROM oauth_trusted_user WHERE client_id = $1",
        "DELETE FROM oauth_clients WHERE client_id = $1",
    ] {
        sqlx::query(sql)
            .bind(id)
            .execute(pool)
            .await
            .expect("clean");
    }
}

/// The refresh token rotates: the old access and refresh tokens are
/// revoked, scopes may narrow but not widen (`AC4.127`, `AC4.128`).
async fn refreshed(live: &Live, id: &str, secret: &str, refresh: &str, old_jti: &str) {
    let app = &live.app;
    let ask = |token: &str, scope: Option<&str>| {
        let mut body = format!(
            "grant_type=refresh_token&client_id={id}&client_secret={}&refresh_token={}",
            openemr_server::authorize::form_encode(secret),
            openemr_server::authorize::form_encode(token)
        );
        if let Some(scope) = scope {
            body = format!(
                "{body}&scope={}",
                openemr_server::authorize::form_encode(scope)
            );
        }
        body
    };
    let (status, body) = token_answer(app, &ask("", None).replace("&refresh_token=", "")).await;
    assert_eq!(
        (status, body["hint"].as_str()),
        (
            StatusCode::BAD_REQUEST,
            Some("Check the `refresh_token` parameter")
        )
    );
    let (status, body) = token_answer(app, &ask("def50200c0ffee", None)).await;
    assert_eq!(
        (status, body["hint"].as_str()),
        (
            StatusCode::BAD_REQUEST,
            Some("Cannot decrypt the refresh token")
        )
    );
    let (_, body) = token_answer(app, &ask(refresh, Some("openid patient/Patient.rs"))).await;
    assert_eq!(body["error"], "invalid_scope", "no wider than before");
    // It lives three months (AC4.77), and not a moment longer.
    let digest = openemr_server::oauth_consent::code_digest(refresh);
    let three_months: bool = sqlx::query_scalar(
        "SELECT expiry BETWEEN LOCALTIMESTAMP + INTERVAL '3 months' - INTERVAL '10 minutes' \
         AND LOCALTIMESTAMP + INTERVAL '3 months' FROM api_refresh_token WHERE token = $1",
    )
    .bind(&digest)
    .fetch_one(&live.pool)
    .await
    .expect("expiry");
    assert!(three_months);
    for (change, hint) in [
        (
            "UPDATE api_refresh_token SET expiry = expiry - INTERVAL '4 months' WHERE token = $1",
            "Token has expired",
        ),
        (
            "UPDATE api_refresh_token SET expiry = expiry + INTERVAL '4 months', client_id = 'another' WHERE token = $1",
            "Token is not linked to client",
        ),
    ] {
        exec(&live.pool, change, &digest).await;
        let (status, body) = token_answer(app, &ask(refresh, None)).await;
        assert_eq!(
            (status, body["hint"].as_str()),
            (StatusCode::BAD_REQUEST, Some(hint))
        );
    }
    sqlx::query("UPDATE api_refresh_token SET client_id = $1 WHERE token = $2")
        .bind(id)
        .bind(&digest)
        .execute(&live.pool)
        .await
        .expect("restore");
    let (status, body) = token_answer(
        app,
        &ask(refresh, Some("openid offline_access patient/Patient.r")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"], "openid offline_access patient/Patient.r");
    assert_eq!(body["expires_in"], 3600, "AC4.77");
    let renewed = body["refresh_token"].as_str().expect("a new refresh token");
    assert_ne!(renewed, refresh);
    let identity = jwt_part(body["id_token"].as_str().expect("id token"), 1);
    assert!(identity.get("nonce").is_none(), "AC4.128: {identity}");
    let revoked: i16 = sqlx::query_scalar("SELECT revoked FROM api_token WHERE token = $1")
        .bind(old_jti)
        .fetch_one(&live.pool)
        .await
        .expect("old access token");
    assert_eq!(revoked, 1);
    let (_, body) = token_answer(app, &ask(refresh, None)).await;
    assert_eq!(body["hint"], "Token has been revoked");
    let (status, body) = token_answer(app, &ask(renewed, None)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["scope"], "openid offline_access patient/Patient.r",
        "the scopes kept"
    );
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn staff_use_the_password_grant() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let (_, _, registered) = post_json(
        &app,
        "/oauth2/default/registration",
        &serde_json::json!({"client_name": "AC4 password test", "redirect_uris": ["https://app.example/cb"], "application_type": "private", "scope": "openid offline_access api:oemr"}),
    )
    .await;
    let id = registered["client_id"].as_str().expect("id").to_owned();
    let secret = openemr_server::authorize::form_encode(
        registered["client_secret"].as_str().expect("secret"),
    );
    let ask = |rest: &str| {
        format!(
            "grant_type=password&client_id={id}&client_secret={secret}&scope=openid%20offline_access%20api%3Aoemr{rest}"
        )
    };
    let (_, body) = token_answer(
        &app,
        &ask("&username=ac4_oli&password=correct+horse&user_role=users"),
    )
    .await;
    assert_eq!(
        body["error"], "unauthorized_client",
        "password is granted by an administrator"
    );
    grant_password(&pool, &id).await;

    let (status, body) = token_answer(&app, &ask("&password=correct+horse&user_role=users")).await;
    assert_eq!(
        (status, body["hint"].as_str()),
        (
            StatusCode::BAD_REQUEST,
            Some("Check the `username` parameter")
        )
    );
    let (_, body) = token_answer(
        &app,
        &ask("&username=ac4_oli&password=wrong&user_role=users"),
    )
    .await;
    assert_eq!(
        (body["error"].as_str(), body["hint"].as_str()),
        (Some("invalid_grant"), Some("Failed Authentication"))
    );
    let (_, body) = token_answer(
        &app,
        &ask("&username=ac4_oli&password=correct+horse&user_role=patient&email=a%40b.example"),
    )
    .await;
    assert_eq!(
        body["error"], "invalid_grant",
        "patients wait for the portal"
    );
    let (status, body) = token_answer(
        &app,
        &ask("&username=ac4_oli&password=correct+horse&user_role=users&mfa_token=123456"),
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::FORBIDDEN, Some("mfa_not_supported"))
    );

    let (status, body) = token_answer(
        &app,
        &ask("&username=ac4_oli&password=correct+horse&user_role=users"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["scope"], "openid offline_access",
        "api: scopes are not shown"
    );
    assert!(body["refresh_token"].is_string());
    let (code, grant): (String, String) =
        sqlx::query_as("SELECT code, grant_type FROM oauth_trusted_user WHERE client_id = $1")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .expect("trusted user");
    assert_eq!(
        (code.as_str(), grant.as_str()),
        (body["id_token"].as_str().expect("id token"), "password")
    );

    assert_eq!(body["expires_in"], 3600, "AC4.77");
    password_requirements(&live, &id, &ask).await;
    password_mfa(&live, &ask).await;
    no_password_grant_while_it_is_off(&live, &ask).await;
    forget_client(&pool, &id).await;
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    live.finish().await;
}

/// What the password grant asks for (`AC4.122`, `AC4.123`), and its answer
/// without `offline_access` and `openid` (`AC4.126`).
async fn password_requirements(live: &Live, id: &str, ask: &dyn Fn(&str) -> String) {
    let app = &live.app;
    secret_is_proved(live, id, ask).await;
    for (sent, missing) in [
        ("&username=ac4_oli&user_role=users", "password"),
        ("&username=ac4_oli&password=correct+horse", "user_role"),
        (
            "&username=ac4_oli&password=correct+horse&user_role=patient",
            "email",
        ),
    ] {
        let (status, body) = token_answer(app, &ask(sent)).await;
        assert_eq!(
            (status, body["error"].as_str(), body["hint"].as_str()),
            (
                StatusCode::BAD_REQUEST,
                Some("invalid_request"),
                Some(format!("Check the `{missing}` parameter").as_str())
            )
        );
    }
    let staff = "&username=ac4_oli&password=correct+horse&user_role=users";
    let setting = "UPDATE globals SET gl_value = $1 WHERE gl_name = 'oauth_password_grant'";
    let refused = (Some("invalid_grant"), Some("Failed Authentication"));
    for (allowed, role, granted) in [
        ("2", "users", false),
        ("3", "users", true),
        ("1", "admin", false),
        ("1", "users", true),
    ] {
        exec(&live.pool, setting, allowed).await;
        let asked = ask(&staff.replace("user_role=users", &format!("user_role={role}")));
        let (status, body) = token_answer(app, &asked).await;
        if granted {
            assert_eq!(status, StatusCode::OK, "{allowed} {role}: {body}");
        } else {
            let answer = (body["error"].as_str(), body["hint"].as_str());
            assert_eq!(answer, refused, "{allowed} {role}");
        }
    }

    let bare = ask(staff).replace("openid%20offline_access%20", "");
    let (status, body) = token_answer(app, &bare).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.get("refresh_token").is_none() && body.get("id_token").is_none());
    let claims = jwt_part(body["access_token"].as_str().expect("access token"), 1);
    let (code, scope, persist): (String, String, i16) = sqlx::query_as(
        "SELECT code, scope, persist_login FROM oauth_trusted_user WHERE client_id = $1",
    )
    .bind(id)
    .fetch_one(&live.pool)
    .await
    .expect("trusted user");
    assert_eq!(
        (code.as_str(), scope.as_str(), persist),
        (claims["jti"].as_str().expect("jti"), "api:oemr", 0)
    );
}

/// `AC4.116`: a confidential client's secret is sent, stored, and readable,
/// or the client is refused; then its scopes are known ones.
async fn secret_is_proved(live: &Live, id: &str, ask: &dyn Fn(&str) -> String) {
    let staff = "&username=ac4_oli&password=correct+horse&user_role=users";
    let whole = ask(staff);
    let refused = async |why: &str, form: &str| {
        let (status, body) = token_answer(&live.app, form).await;
        assert_eq!(
            (status, body["error"].as_str()),
            (StatusCode::UNAUTHORIZED, Some("invalid_client")),
            "{why}: {body}"
        );
    };
    let (before, after) = whole.split_once("&client_secret=").expect("a secret");
    let (_, after) = after.split_once('&').expect("more");
    refused("none sent", &format!("{before}&{after}")).await;
    let kept: String =
        sqlx::query_scalar("SELECT client_secret FROM oauth_clients WHERE client_id = $1")
            .bind(id)
            .fetch_one(&live.pool)
            .await
            .expect("secret");
    let store = async |secret: Option<&str>| {
        sqlx::query("UPDATE oauth_clients SET client_secret = $1 WHERE client_id = $2")
            .bind(secret)
            .bind(id)
            .execute(&live.pool)
            .await
            .expect("secret");
    };
    store(None).await;
    refused("none stored", &whole).await;
    store(Some("007not-a-secret-of-this-site")).await;
    refused("not decrypted", &whole).await;
    store(Some(&kept)).await;
    let (status, body) =
        token_answer(&live.app, &whole.replace("api%3Aoemr", "no-such-scope")).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_scope")),
        "{body}"
    );
}

/// While the setting is off there is no such grant (`AC4.76`).
async fn no_password_grant_while_it_is_off(live: &Live, ask: &dyn Fn(&str) -> String) {
    for off in ["0", ""] {
        exec(
            &live.pool,
            "UPDATE globals SET gl_value = $1 WHERE gl_name = 'oauth_password_grant'",
            off,
        )
        .await;
        let (_, body) = token_answer(
            &live.app,
            &ask("&username=ac4_oli&password=correct+horse&user_role=users"),
        )
        .await;
        assert_eq!(body["error"], "unsupported_grant_type", "{off:?}");
    }
}

/// A user with TOTP sends the code with the password (`AC4.124`).
async fn password_mfa(live: &Live, ask: &dyn Fn(&str) -> String) {
    use openemr_auth::totp::{PERIOD, base32_decode, code};
    use openemr_db::site_keys::SiteKeys;
    const SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
    let (pool, app) = (&live.pool, &live.app);
    let mut conn = pool.acquire().await.expect("conn");
    let stored = SiteKeys::new(live.site.path())
        .encrypt_for_database(&mut conn, SECRET, true)
        .await
        .expect("encrypt");
    sqlx::query("INSERT INTO login_mfa_registrations (user_id, name, method, var1) VALUES (9450, 'phone', 'TOTP', $1)")
        .bind(stored)
        .execute(pool)
        .await
        .expect("registration");
    let base = "&username=ac4_oli&password=correct+horse&user_role=users";
    let (status, body) = token_answer(app, &ask(base)).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("mfa_token_required"))
    );
    let (_, body) = token_answer(app, &ask(&format!("{base}&mfa_token=12ab56"))).await;
    assert_eq!(body["error"], "mfa_token_required", "a malformed code");
    let fails: Option<i64> =
        sqlx::query_scalar("SELECT mfa_fail_counter::int8 FROM users_secure WHERE id = 9450")
            .fetch_one(pool)
            .await
            .expect("counter");
    assert_eq!(fails, Some(1), "a malformed code counts");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("now")
        .as_secs();
    let right = code(&base32_decode(SECRET).expect("key"), now / PERIOD);
    let (status, body) = token_answer(app, &ask(&format!("{base}&mfa_token={right}"))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = token_answer(app, &ask(&format!("{base}&mfa_token={right}"))).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("mfa_token_invalid")),
        "a code is used once"
    );
    // A security key alone has no answer here (`AC4.124`).
    sqlx::query("UPDATE login_mfa_registrations SET method = 'U2F' WHERE user_id = 9450")
        .execute(pool)
        .await
        .expect("a key");
    let (status, body) = token_answer(app, &ask(&format!("{base}&mfa_token={right}"))).await;
    assert_eq!(
        (
            status,
            body["error"].as_str(),
            body["error_description"].as_str()
        ),
        (
            StatusCode::FORBIDDEN,
            Some("mfa_not_supported"),
            Some("MFA required but not supported for this user via password grant.")
        )
    );
    sqlx::query("DELETE FROM login_mfa_registrations WHERE user_id = 9450")
        .execute(pool)
        .await
        .expect("clean");
}

/// An administrator grants the password grant (`ADMIN_ONLY`).
async fn grant_password(pool: &sqlx::PgPool, id: &str) {
    sqlx::query(
        "UPDATE oauth_clients SET grant_types = 'authorization_code|password' WHERE client_id = $1",
    )
    .bind(id)
    .execute(pool)
    .await
    .expect("grant");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_backend_service_uses_client_credentials() {
    use openemr_auth::oauth_keys::{Signer, Verifier, new_key_pair};
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("rest_system_scopes_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    let (private, public) = new_key_pair("client pass").expect("key");
    let signer = Signer::from_encrypted_pem(&private, "client pass").expect("signer");
    let mut jwk = Verifier::from_pem(&public).expect("verifier").jwk();
    jwk["kid"] = "k1".into();
    let (_, _, registered) = post_json(
        &app,
        "/oauth2/default/registration",
        &serde_json::json!({"client_name": "AC4 system test", "redirect_uris": ["https://app.example/cb"], "application_type": "private", "token_endpoint_auth_method": "private_key_jwt", "jwks": {"keys": [jwk]}, "scope": "system/Patient.rs user/Patient.rs", "grant_types": ["client_credentials"]}),
    )
    .await;
    let id = registered["client_id"]
        .as_str()
        .expect("client id")
        .to_owned();
    sqlx::query("UPDATE oauth_clients SET is_enabled = 1 WHERE client_id = $1")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("enable");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("now")
        .as_secs();
    let assertion = |jti: &str| {
        assertion_for(
            &signer,
            "k1",
            &serde_json::json!({"iss": id, "sub": id, "aud": "https://emr.example/oauth2/default/token", "jti": jti, "iat": now, "exp": now + 300}),
        )
    };
    let request = |assertion: &str| {
        format!(
            "grant_type=client_credentials&scope=system%2FPatient.rs%20user%2FPatient.rs\
             &client_assertion_type=urn%3Aietf%3Aparams%3Aoauth%3Aclient-assertion-type%3Ajwt-bearer&client_assertion={assertion}"
        )
    };
    let (status, body) = token_answer(
        &app,
        &format!("grant_type=client_credentials&client_id={id}&client_secret=x"),
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str(), body["hint"].as_str()),
        (
            StatusCode::BAD_REQUEST,
            Some("invalid_request"),
            Some("assertion type is not supported")
        )
    );

    let had_system = system_user_present(&live, &request(&assertion("s0"))).await;
    let for_sub = |sub: &str| {
        let claims = serde_json::json!({"iss": sub, "sub": sub, "aud": "https://emr.example/oauth2/default/token", "jti": "r0", "iat": now, "exp": now + 300});
        request(&assertion_for(&signer, "k1", &claims))
    };
    services_refused(&live, &id, &request, &for_sub).await;
    let (status, body) = token_answer(&app, &request(&assertion("s1"))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (body["expires_in"].as_u64(), body["scope"].as_str()),
        (Some(300), Some("system/Patient.rs")),
        "user/ scopes are dropped"
    );
    assert!(body.get("refresh_token").is_none() && body.get("id_token").is_none());
    let (status, body) = token_answer(&app, &request(&assertion("s1"))).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_client")),
        "an assertion is used once"
    );
    let (code, grant): (Option<String>, String) =
        sqlx::query_as("SELECT code, grant_type FROM oauth_trusted_user WHERE client_id = $1")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .expect("trusted user");
    assert_eq!((code, grant.as_str()), (None, "client_credentials"));

    forget_client(&pool, &id).await;
    if !had_system {
        sqlx::raw_sql("DELETE FROM uuid_registry WHERE table_name = 'users' AND uuid IN (SELECT uuid FROM users WHERE id = 9451); DELETE FROM users WHERE id = 9451;")
            .execute(&pool)
            .await
            .expect("cleanup");
    }
    live.finish().await;
}

/// `AC4.119`: a system token is only for an enabled, confidential client
/// that proves itself, at one of its own addresses if it names one.
async fn services_refused(
    live: &Live,
    id: &str,
    request: &dyn Fn(&str) -> String,
    for_sub: &dyn Fn(&str) -> String,
) {
    let refused = async |why: &str, form: String| {
        let (status, body) = token_answer(&live.app, &form).await;
        assert_eq!(
            (status, body["error"].as_str()),
            (StatusCode::UNAUTHORIZED, Some("invalid_client")),
            "{why}: {body}"
        );
        assert!(body.get("access_token").is_none(), "{why}");
    };
    refused("not a JWT", request("nonsense")).await;
    refused("no subject", request("e30.e30.c2ln")).await;
    refused("unknown", for_sub("nobody")).await;
    for (why, change, restore) in [
        (
            "disabled",
            "UPDATE oauth_clients SET is_enabled = 0 WHERE client_id = $1",
            "UPDATE oauth_clients SET is_enabled = 1 WHERE client_id = $1",
        ),
        (
            "public",
            "UPDATE oauth_clients SET is_confidential = 0 WHERE client_id = $1",
            "UPDATE oauth_clients SET is_confidential = 1 WHERE client_id = $1",
        ),
    ] {
        exec(&live.pool, change, id).await;
        refused(why, for_sub(id)).await;
        exec(&live.pool, restore, id).await;
    }
    refused(
        "another's address",
        format!(
            "{}&redirect_uri=https%3A%2F%2Fevil.example%2Fcb",
            for_sub(id)
        ),
    )
    .await;
}

/// Whether OpenEMR's system user was there; when not, the grant cannot
/// issue (`AC4.130`), and a stand-in (id 9451) is added.
async fn system_user_present(live: &Live, request: &str) -> bool {
    let (pool, app) = (&live.pool, &live.app);
    let had_system: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE username = 'oe-system')")
            .fetch_one(pool)
            .await
            .expect("system user");
    if !had_system {
        let (status, body) = token_answer(app, request).await;
        assert_eq!(
            (status, body["hint"].as_str()),
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Some("Server was not properly setup")
            )
        );
        sqlx::query("INSERT INTO users (id, username, password, lname, authorized, active) VALUES (9451, 'oe-system', 'NoLogin', 'System Operation User', 0, 0)")
            .execute(pool)
            .await
            .expect("system user");
    }
    had_system
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_ehr_launch_carries_its_context() {
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let launch = launch_token(&live, r#"{"p":"9a0e0000-0000-4000-8000-000000000001","e":"9a0e0000-0000-4000-8000-000000000002","i":"main.tab","apt":"9a0e0000-0000-4000-8000-000000000003","ctx":"tab=2"}"#).await;
    let (jar, token, id, secret) = open_login_with(
        &app,
        "AC4 launch test",
        "openid launch offline_access patient/Patient.rs",
        &format!("openid launch offline_access patient/Patient.rs&aud=https%3A%2F%2Femr.example%2Fapis%2Fdefault%2Ffhir&launch={launch}"),
        true,
    )
    .await;
    let signed = app
        .clone()
        .oneshot(login_post(
            &jar,
            &format!(
                "username=ac4_oli&password=correct+horse&user_role=api&csrf_token_form={token}"
            ),
        ))
        .await
        .expect("response");
    let jar = merge_cookies(&jar, &signed);
    let done = app
        .clone()
        .oneshot(consent_post(
            &jar,
            &format!("csrf_token_form={token}&proceed=1&scope%5Bopenid%5D=openid&scope%5Blaunch%5D=launch&scope%5Boffline_access%5D=offline_access&grant%5Bpatient-Patient%5D%5Bactions%5D%5B%5D=r"),
        ))
        .await
        .expect("response");
    let location = done.headers()["location"]
        .to_str()
        .expect("location")
        .to_owned();
    let code = location
        .split("code=")
        .nth(1)
        .and_then(|c| c.split('&').next())
        .expect("code")
        .to_owned();
    let secret = openemr_server::authorize::form_encode(&secret.expect("secret"));
    let (status, body) = token_answer(
        &app,
        &format!("grant_type=authorization_code&code={code}&client_id={id}&client_secret={secret}&code_verifier=dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        serde_json::json!([
            body["patient"],
            body["need_patient_banner"],
            body["encounter"],
            body["intent"],
            body["appContext"],
            body["smart_style_url"],
            body["fhirContext"]
        ]),
        serde_json::json!([
            "9a0e0000-0000-4000-8000-000000000001",
            false,
            "9a0e0000-0000-4000-8000-000000000002",
            "main.tab",
            "tab=2",
            "https://emr.example/oauth2/default/smart/smart-style",
            ["Appointment/9a0e0000-0000-4000-8000-000000000003"]
        ])
    );
    let refresh = form_encode_test(body["refresh_token"].as_str().expect("refresh"));
    let (status, again) = token_answer(
        &app,
        &format!(
            "grant_type=refresh_token&refresh_token={refresh}&client_id={id}&client_secret={secret}"
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    for key in [
        "patient",
        "encounter",
        "intent",
        "fhirContext",
        "appContext",
        "need_patient_banner",
        "smart_style_url",
    ] {
        assert_eq!(again[key], body[key], "{key} is kept");
    }
    introspection(&app, &id, &secret, &body, &again).await;
    signed_out(&live, &id, &again).await;
    forget_client(&pool, &id).await;
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    live.finish().await;
}

/// A launch token as OpenEMR makes one (`AC4.168`), form-encoded.
async fn launch_token(live: &Live, json: &str) -> String {
    use base64::Engine as _;
    use openemr_db::site_keys::SiteKeys;
    let mut conn = live.pool.acquire().await.expect("conn");
    let sealed = SiteKeys::new(live.site.path())
        .encrypt_for_database(&mut conn, json, true)
        .await
        .expect("encrypt");
    openemr_server::authorize::form_encode(
        &base64::engine::general_purpose::STANDARD.encode(sealed),
    )
}

/// Introspection (`AC4.136`–`AC4.141`): `first` was refreshed into `second`.
async fn introspection(
    app: &axum::Router,
    id: &str,
    secret: &str,
    first: &serde_json::Value,
    second: &serde_json::Value,
) {
    let ask = |form: String| async move {
        let response = app
            .clone()
            .oneshot(
                Request::post("/oauth2/default/introspect")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(form))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        serde_json::from_str::<serde_json::Value>(&text(response).await).expect("json")
    };
    let access = second["access_token"].as_str().expect("access");
    let refresh = form_encode_test(second["refresh_token"].as_str().expect("refresh"));
    let active = ask(format!(
        "token={access}&client_id={id}&client_secret={secret}"
    ))
    .await;
    assert_eq!(
        (&active["active"], &active["status"], &active["client_id"]),
        (
            &serde_json::json!(true),
            &serde_json::json!("active"),
            &serde_json::json!(id)
        )
    );
    assert_eq!(
        active["patient"], second["patient"],
        "the launch context rides along"
    );
    assert!(
        active["fhirUser"]
            .as_str()
            .is_some_and(|u| u.starts_with("https://emr.example/apis/default/fhir/"))
    );
    assert_eq!(
        active["scope"],
        "openid launch offline_access patient/Patient.r"
    );
    let refreshed = ask(format!(
        "token={refresh}&client_id={id}&client_secret={secret}"
    ))
    .await;
    assert_eq!(
        (&refreshed["active"], &refreshed["scope"]),
        (&serde_json::json!(true), &active["scope"])
    );
    assert!(refreshed["exp"].is_i64());
    let first_access = first["access_token"].as_str().expect("access");
    for form in [
        format!("token={first_access}&client_id={id}&client_secret={secret}"),
        format!("token={access}&client_id={id}&client_secret=wrong"),
        format!("token={access}&client_id={id}&client_secret={secret}&token_type_hint=id_token"),
        format!(
            "token={access}&client_id={id}&client_secret={secret}&token_type_hint=refresh_token"
        ),
        format!("token={access}"),
    ] {
        assert_eq!(ask(form).await, serde_json::json!({"active": false}));
    }
}

/// Logout (`AC4.142`–`AC4.145`) ends the trusted-user record, and with it
/// the client's tokens.
async fn signed_out(live: &Live, id: &str, tokens: &serde_json::Value) {
    let app = &live.app;
    let get = |query: String| async move {
        let response = get_raw(app, &format!("/oauth2/default/logout?{query}")).await;
        let status = response.status();
        let location = response
            .headers()
            .get("location")
            .map(|l| l.to_str().expect("location").to_owned());
        (status, location, text(response).await)
    };
    let (status, _, body) = get(String::new()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("Id token missing from request"), "{body}");
    let (status, _, body) = get("id_token_hint=nonsense".into()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("Id token hint could not be parsed"), "{body}");
    let hint = tokens["id_token"].as_str().expect("id token");
    let (status, location, body) = get(format!(
        "id_token_hint={hint}&post_logout_redirect_uri=https%3A%2F%2Fapp.example%2Fbye&state=s1"
    ))
    .await;
    assert_eq!(
        (status, location, body.as_str()),
        (StatusCode::OK, None, "You have been signed out. Thank you."),
        "an unregistered URI is not followed"
    );
    let trusted: i64 =
        sqlx::query_scalar("SELECT count(*) FROM oauth_trusted_user WHERE client_id = $1")
            .bind(id)
            .fetch_one(&live.pool)
            .await
            .expect("count");
    assert_eq!(trusted, 0);
    let (status, _, _) = get(format!("id_token_hint={hint}")).await;
    // The text is the framework's problem document until `W-06` decides
    // whether `/oauth2/` answers are exempt from `W0.18`.
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    sqlx::query("UPDATE oauth_clients SET logout_redirect_uris = 'https://app.example/bye' WHERE client_id = $1")
        .bind(id)
        .execute(&live.pool)
        .await
        .expect("uris");
    let (status, location, _) = get(format!(
        "id_token_hint={hint}&post_logout_redirect_uri=https%3A%2F%2Fapp.example%2Fbye&state=s1"
    ))
    .await;
    assert_eq!(
        (status, location.as_deref()),
        (
            StatusCode::TEMPORARY_REDIRECT,
            Some("https://app.example/bye?state=s1")
        )
    );
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_standalone_launch_chooses_its_patient() {
    const PATIENT: &str = "9a0e0000-0000-4000-8000-0000000000aa";
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::query("INSERT INTO patient_data (id, pid, uuid, fname, mname, lname, sex, dob) VALUES (9460, 9460, $1::uuid, 'Quinn', '', 'Zzyzx', 'Female', '1990-04-01')")
        .bind(PATIENT)
        .execute(&pool)
        .await
        .expect("patient");
    let (jar, token, id, secret) = open_login_with(
        &app,
        "AC4 standalone test",
        "openid launch/patient patient/Patient.rs",
        "openid launch/patient patient/Patient.rs",
        true,
    )
    .await;
    let unsigned = get_raw(&app, "/oauth2/default/smart/patient-select").await;
    assert_eq!(unsigned.status(), StatusCode::UNAUTHORIZED);
    let signed = app
        .clone()
        .oneshot(login_post(
            &jar,
            &format!(
                "username=ac4_oli&password=correct+horse&user_role=api&csrf_token_form={token}"
            ),
        ))
        .await
        .expect("response");
    assert_eq!(
        signed.headers()["location"],
        "https://emr.example/oauth2/default/smart/patient-select"
    );
    let jar = merge_cookies(&jar, &signed);
    select_page(&app, &jar, PATIENT).await;
    let choose = |body: String| {
        Request::post("/oauth2/default/smart/patient-select-confirm")
            .header("cookie", &jar)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from(body))
            .expect("request")
    };
    let forged = app
        .clone()
        .oneshot(choose(format!("csrf_token=nope&patient_id={PATIENT}")))
        .await
        .expect("response");
    assert_eq!(forged.status(), StatusCode::UNAUTHORIZED);
    let unknown = app
        .clone()
        .oneshot(choose(format!(
            "csrf_token={token}&patient_id=9a0e0000-0000-4000-8000-0000000000ab"
        )))
        .await
        .expect("response");
    unknown_patient_is_refused(&app, &jar, &unknown).await;
    let chosen = app
        .clone()
        .oneshot(choose(format!("csrf_token={token}&patient_id={PATIENT}")))
        .await
        .expect("response");
    assert_eq!(
        (
            chosen.status(),
            chosen.headers()["location"].to_str().expect("location")
        ),
        (
            StatusCode::SEE_OTHER,
            "https://emr.example/oauth2/default/scope-authorize-confirm"
        )
    );
    let jar = merge_cookies(&jar, &chosen);
    let body = consented_tokens(&app, &jar, &token, &id, secret, "").await;
    assert_eq!(
        (body["patient"].as_str(), &body["need_patient_banner"]),
        (Some(PATIENT), &serde_json::json!(true))
    );

    forget_client(&pool, &id).await;
    sqlx::query("DELETE FROM patient_data WHERE id = 9460")
        .execute(&pool)
        .await
        .expect("cleanup");
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    live.finish().await;
}

/// Consent to `launch/patient` and `patient/Patient.r`, then exchange the
/// code: the token response.
async fn consented_tokens(
    app: &axum::Router,
    jar: &str,
    token: &str,
    id: &str,
    secret: Option<String>,
    more: &str,
) -> serde_json::Value {
    let done = app
        .clone()
        .oneshot(consent_post(
            jar,
            &format!("csrf_token_form={token}&proceed=1&scope%5Bopenid%5D=openid&scope%5Blaunch%2Fpatient%5D=launch%2Fpatient&grant%5Bpatient-Patient%5D%5Bactions%5D%5B%5D=r{more}"),
        ))
        .await
        .expect("response");
    let location = done.headers()["location"]
        .to_str()
        .expect("location")
        .to_owned();
    let code = location
        .split("code=")
        .nth(1)
        .and_then(|c| c.split('&').next())
        .expect("code")
        .to_owned();
    let secret = openemr_server::authorize::form_encode(&secret.expect("secret"));
    let (status, body) = token_answer(
        app,
        &format!("grant_type=authorization_code&code={code}&client_id={id}&client_secret={secret}&code_verifier=dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

/// A patient that does not exist sends the user back, told why (`AC4.173`).
async fn unknown_patient_is_refused(
    app: &axum::Router,
    jar: &str,
    unknown: &axum::response::Response,
) {
    assert_eq!(
        unknown.headers()["location"],
        "https://emr.example/oauth2/default/smart/patient-select"
    );
    let failed = patient_state(app, &merge_cookies(jar, unknown), "").await;
    assert!(
        failed["message"]
            .as_str()
            .is_some_and(|m| m.starts_with("There was a server error")),
        "AC4.186: {failed}"
    );
}

/// What the selection page reads (`AC4.186`).
async fn patient_state(app: &axum::Router, jar: &str, query: &str) -> serde_json::Value {
    let response = app
        .clone()
        .oneshot(
            Request::get(format!("/oauth2/default/smart/patient-select/state{query}"))
                .header("cookie", jar)
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    serde_json::from_str(&text(response).await).expect("json")
}

/// The selection page finds the patient (`AC4.171`).
async fn select_page(app: &axum::Router, jar: &str, patient: &str) {
    let shown = app
        .clone()
        .oneshot(
            Request::get("/oauth2/default/smart/patient-select?error=chosen+by+a+link")
                .header("cookie", jar)
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(shown.status(), StatusCode::SEE_OTHER, "AC4.171");
    assert_eq!(shown.headers()["location"], "/oauth/patient");
    let page = patient_state(app, jar, "?search%5Blname%5D=zyz").await;
    assert_eq!(page["message"], serde_json::Value::Null, "AC4.186");
    assert_eq!(page["more"], false);
    let found = &page["patients"][0];
    assert_eq!(
        (
            found["uuid"].as_str(),
            found["fname"].as_str(),
            found["dob"].as_str()
        ),
        (Some(patient), Some("Quinn"), Some("1990-04-01")),
        "{page}"
    );
    let none = patient_state(app, jar, "?search%5Blname%5D=nobody-by-this-name").await;
    assert_eq!(none["patients"], serde_json::json!([]));
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn the_smart_style_is_an_object() {
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let response = get_raw(&live.app, "/oauth2/default/smart/smart-style").await;
    assert_eq!(response.status(), StatusCode::OK);
    let style: serde_json::Value = serde_json::from_str(&text(response).await).expect("json");
    assert_eq!(style["color_highlight"], "#69b5ce");
    assert!(
        style["logo_primary"]
            .as_str()
            .is_some_and(|l| l.starts_with("https://emr.example/")
                && l.contains("/images/logos/core/login/primary/logo.")),
        "{style}"
    );
    live.finish().await;
}

/// A staff token for the standard API (`AP6.12`): the client's id and the
/// access token, by the password grant.
/// What [`api_token`]'s client registers; each token asks for some.
const STAFF_SCOPES: &str = "openid offline_access api:oemr user/patient.read user/background_service.rs \
     user/Questionnaire.write user/insurance.$reopen-charges patient/patient.read user/list.read user/facility.read user/facility.write user/practitioner.read \
     user/practitioner.write user/user.read user/patient.read user/patient.write \
     user/encounter.read user/encounter.write user/soap_note.read user/soap_note.write \
     user/vital.read user/vital.write user/medical_problem.read user/medical_problem.write \
     user/allergy.read user/allergy.write user/medication.read user/medication.write \
     user/surgery.read user/surgery.write user/dental_issue.read user/dental_issue.write \
     user/appointment.read user/appointment.write user/immunization.read \
     user/drug.read user/prescription.read user/prescription.write \
     user/procedure.read \
     user/insurance_company.read user/insurance_company.write user/insurance_type.read \
     user/document.read user/document.write user/employer.read user/insurance.read user/insurance.write user/insurance.$swap-insurance user/insurance.$reopen-charges user/message.write user/transaction.read user/transaction.write user/background_service.read user/background_service.$run user/Group.cruds user/Observation.crus user/Patient.crus user/Coverage.crus user/Appointment.crus user/Provenance.crus user/Medication.crus user/MedicationDispense.crus user/PractitionerRole.crus user/Person.crus user/Group.rs user/Task.crus user/Media.rs user/Questionnaire.rs user/QuestionnaireResponse.rs user/ValueSet.rs user/Encounter.crus user/Condition.crus user/AllergyIntolerance.crs user/Immunization.crus user/MedicationRequest.crus user/Practitioner.crus user/Organization.crus user/Location.crus user/Procedure.crus user/DiagnosticReport.crus user/Goal.crus user/CarePlan.crus user/CareTeam.crus user/RelatedPerson.crus user/Device.crus user/Specimen.rs user/ServiceRequest.crus user/DocumentReference.crus user/Binary.read";

/// The scope the golden cases' staff token asks for (`golden/token.sh`).
const GOLDEN_STAFF_SCOPE: &str = "openid%20api%3Aoemr%20user%2Flist.read%20user%2Ffacility.read%20user%2Ffacility.write%20user%2Fpractitioner.read%20user%2Fpractitioner.write%20user%2Fuser.read%20user%2Fpatient.read%20user%2Fpatient.write%20user%2Fencounter.read%20user%2Fencounter.write%20user%2Fsoap_note.read%20user%2Fsoap_note.write%20user%2Fvital.read%20user%2Fvital.write%20user%2Fmedical_problem.read%20user%2Fmedical_problem.write%20user%2Fallergy.read%20user%2Fallergy.write%20user%2Fmedication.read%20user%2Fmedication.write%20user%2Fsurgery.read%20user%2Fsurgery.write%20user%2Fdental_issue.read%20user%2Fdental_issue.write%20user%2Fappointment.read%20user%2Fappointment.write%20user%2Fimmunization.read%20user%2Fdrug.read%20user%2Fprescription.read%20user%2Fprescription.write%20user%2Fprocedure.read%20user%2Finsurance_company.read%20user%2Finsurance_company.write%20user%2Finsurance_type.read%20user%2Fdocument.read%20user%2Fdocument.write%20user%2Femployer.read%20user%2Finsurance.read%20user%2Finsurance.write%20user%2Finsurance.%24swap-insurance%20user%2Finsurance.%24reopen-charges%20user%2Fmessage.write%20user%2Ftransaction.read%20user%2Ftransaction.write%20user%2Fbackground_service.read%20user%2Fbackground_service.%24run%20user%2FGroup.cruds%20user%2FObservation.crus%20user%2FPatient.crus%20user%2FEncounter.crus%20user%2FCondition.crus%20user%2FAllergyIntolerance.crs%20user%2FImmunization.crus%20user%2FMedicationRequest.crus%20user%2FPractitioner.crus%20user%2FOrganization.crus%20user%2FLocation.crus%20user%2FProcedure.crus%20user%2FDiagnosticReport.crus%20user%2FGoal.crus%20user%2FCarePlan.crus%20user%2FCareTeam.crus%20user%2FRelatedPerson.crus%20user%2FDevice.crus%20user%2FSpecimen.rs%20user%2FServiceRequest.crus%20user%2FDocumentReference.crus%20user%2FBinary.read%20user%2FCoverage.crus%20user%2FAppointment.crus%20user%2FProvenance.crus%20user%2FMedication.crus%20user%2FMedicationDispense.crus%20user%2FPractitionerRole.crus%20user%2FPerson.crus%20user%2FGroup.rs%20user%2FTask.crus%20user%2FMedia.rs%20user%2FQuestionnaire.rs%20user%2FQuestionnaireResponse.rs%20user%2FValueSet.rs";

async fn api_token(live: &Live, scope: &str) -> (String, String) {
    let (_, _, registered) = post_json(
        &live.app,
        "/oauth2/default/registration",
        &serde_json::json!({"client_name": "AP6 test", "redirect_uris": ["https://app.example/cb"], "application_type": "private", "scope": STAFF_SCOPES}),
    )
    .await;
    let id = registered["client_id"].as_str().expect("id").to_owned();
    grant_password(&live.pool, &id).await;
    // user/ scopes wait for an administrator to enable the client (AC4.89).
    exec(
        &live.pool,
        "UPDATE oauth_clients SET is_enabled = 1 WHERE client_id = $1",
        &id,
    )
    .await;
    let secret = openemr_server::authorize::form_encode(
        registered["client_secret"].as_str().expect("secret"),
    );
    let (status, body) = token_answer(
        &live.app,
        &format!("grant_type=password&client_id={id}&client_secret={secret}&scope={scope}&username=ac4_oli&password=correct+horse&user_role=users"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (id, body["access_token"].as_str().expect("token").to_owned())
}

async fn api_call(
    app: &axum::Router,
    token: Option<&str>,
    method: &str,
    path: &str,
) -> (StatusCode, axum::http::HeaderMap, serde_json::Value) {
    let mut request = Request::builder().method(method).uri(path);
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    send(app, request.body(Body::empty()).expect("request")).await
}

/// The refusal `(status, message, code)` of a call to `GET /api/version`.
async fn api_refusal(app: &axum::Router, token: &str) -> (StatusCode, String, i64) {
    let (status, _, body) = api_call(app, Some(token), "GET", "/apis/default/api/version").await;
    assert_eq!(body["error"], "An error occurred", "{body}");
    (
        status,
        body["message"].as_str().expect("message").to_owned(),
        body["code"].as_i64().expect("code"),
    )
}

async fn exec(pool: &sqlx::PgPool, sql: &'static str, id: &str) {
    sqlx::query(sql).bind(id).execute(pool).await.expect("sql");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn staff_call_the_standard_api() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let (id, token) = api_token(&live, "openid%20offline_access%20api%3Aoemr").await;

    let (status, _, body) = api_call(&app, Some(&token), "GET", "/apis/default/api/version").await;
    let row: (i32, i32, String, i32) =
        sqlx::query_as("SELECT v_major, v_minor, v_tag, v_database FROM version")
            .fetch_one(&pool)
            .await
            .expect("version");
    assert_eq!(status, StatusCode::OK, "AP6.22");
    assert_eq!(
        (
            &body["v_major"],
            &body["v_minor"],
            &body["v_tag"],
            &body["v_database"]
        ),
        (
            &serde_json::json!(row.0),
            &serde_json::json!(row.1),
            &serde_json::json!(row.2),
            &serde_json::json!(row.3)
        )
    );
    let (status, _, body) = api_call(&app, Some(&token), "GET", "/apis/default/api/product").await;
    assert_eq!(
        (status, body),
        (
            StatusCode::OK,
            serde_json::json!({"status": "UNREGISTERED"})
        ),
        "AP6.23"
    );
    let (status, _, body) = api_call(&app, Some(&token), "GET", "/apis/default/api/nothing").await;
    assert_eq!(
        (status, body["message"].as_str()),
        (StatusCode::NOT_FOUND, Some("Route not found")),
        "AP6.21"
    );
    let (status, _, _) = api_call(&app, Some(&token), "POST", "/apis/default/api/version").await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "AP6.21: a method the route does not take"
    );
    let (status, _, body) = api_call(&app, Some(&token), "GET", "/apis/default/api/patient").await;
    assert_eq!(
        (status, body["message"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("Unauthorized")),
        "AP6.26: the token holds no user/patient scope"
    );
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM log WHERE event = 'api' AND success = 1 \
         AND convert_from(decode(comments, 'base64'), 'UTF8') LIKE $1",
    )
    .bind(format!(
        "API success: %. Token successfully used for client[{id}] and user %."
    ))
    .fetch_one(&pool)
    .await
    .expect("audit");
    assert!(audited >= 5, "AP6.17: each use is audited");

    api_refusals(&live, &id, &token).await;
    let user: uuid::Uuid = sqlx::query_scalar("SELECT uuid FROM users WHERE username = 'ac4_oli'")
        .fetch_one(&pool)
        .await
        .expect("user");
    let pattern = format!("% and user {user}.");
    exec(
        &pool,
        "DELETE FROM log_comment_encrypt WHERE log_id IN (SELECT id FROM log WHERE event = 'api' \
         AND convert_from(decode(comments, 'base64'), 'UTF8') LIKE $1)",
        &pattern,
    )
    .await;
    exec(
        &pool,
        "DELETE FROM log WHERE event = 'api' AND convert_from(decode(comments, 'base64'), 'UTF8') LIKE $1",
        &pattern,
    )
    .await;
    forget_client(&pool, &id).await;
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    live.finish().await;
}

/// A `GET` under the FHIR base with `token`: the status and the body.
async fn fhir_get(app: &axum::Router, token: &str, path: &str) -> (StatusCode, serde_json::Value) {
    let path = format!("/apis/default/fhir{path}");
    let (status, _, body) = api_call(app, Some(token), "GET", &path).await;
    (status, body)
}

/// The ids of a `Bundle`'s entries.
fn bundled(body: &serde_json::Value) -> Vec<&str> {
    let entries = body["entry"].as_array();
    entries
        .into_iter()
        .flatten()
        .filter_map(|e| e["resource"]["id"].as_str())
        .collect()
}

/// The tokens of an application launched for `patient`, with `scope`, the
/// consent form's `grants` added; and the client's id.
async fn launched_for(
    app: &axum::Router,
    patient: &str,
    scope: &str,
    grants: &str,
) -> (String, serde_json::Value) {
    let (jar, token, id, secret) =
        open_login_with(app, "FH7 patient test", scope, scope, true).await;
    let signed = app
        .clone()
        .oneshot(login_post(
            &jar,
            &format!(
                "username=ac4_oli&password=correct+horse&user_role=api&csrf_token_form={token}"
            ),
        ))
        .await
        .expect("response");
    let jar = merge_cookies(&jar, &signed);
    let chosen = app
        .clone()
        .oneshot(
            Request::post("/oauth2/default/smart/patient-select-confirm")
                .header("cookie", &jar)
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "csrf_token={token}&patient_id={patient}"
                )))
                .expect("request"),
        )
        .await
        .expect("response");
    let jar = merge_cookies(&jar, &chosen);
    let tokens = consented_tokens(app, &jar, &token, &id, secret, grants).await;
    (id, tokens)
}

const VISITS: &str = "
INSERT INTO patient_data (id, pid, uuid, fname, lname) VALUES
  (9470, 9470, '9a0e0000-0000-4000-8000-0000000000ba', 'Vera', 'Synthetic'),
  (9471, 9471, '9a0e0000-0000-4000-8000-0000000000bb', 'Walt', 'Synthetic');
INSERT INTO facility (id, uuid, name) VALUES
  (9470, '9a0e0000-0000-4000-8000-0000000000f0', 'Synthetic Clinic');
INSERT INTO uuid_mapping (uuid, resource, \"table\", target_uuid) VALUES
  ('9a0e0000-0000-4000-8000-0000000000f1', 'Location', 'facility', '9a0e0000-0000-4000-8000-0000000000f0');
INSERT INTO form_encounter (id, pid, encounter, uuid, date, facility_id, sensitivity) VALUES
  (9470, 9470, 94701, '9a0e0000-0000-4000-8000-0000000000c1', '2025-01-02 10:00:00', 9470, 'normal'),
  (9471, 9470, 94702, '9a0e0000-0000-4000-8000-0000000000c2', '2025-01-03 10:00:00', 9470, 'synthetic_secret'),
  (9472, 9470, 94703, '9a0e0000-0000-4000-8000-0000000000c3', '2025-01-04 10:00:00', 9470, ''),
  (9473, 9471, 94711, '9a0e0000-0000-4000-8000-0000000000c4', '2025-01-05 10:00:00', 9470, 'normal');";

const VISITS_GONE: &str = "
DELETE FROM form_encounter WHERE id BETWEEN 9470 AND 9479;
DELETE FROM uuid_mapping WHERE target_uuid = '9a0e0000-0000-4000-8000-0000000000f0';
DELETE FROM facility WHERE id = 9470;
DELETE FROM patient_data WHERE id IN (9470, 9471);";

/// The ids of an encounter search, as the last two characters of each.
async fn visits(app: &axum::Router, token: &str, query: &str) -> Vec<String> {
    let (status, body) = fhir_get(app, token, &format!("/Encounter{query}")).await;
    assert_eq!(status, StatusCode::OK, "{query}: {body}");
    bundled(&body)
        .iter()
        .map(|id| id[34..].to_owned())
        .collect()
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_encounters_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::raw_sql(VISITS_GONE)
        .execute(&pool)
        .await
        .expect("clean");
    sqlx::raw_sql(VISITS).execute(&pool).await.expect("visits");
    let (id, staff) = api_token(&live, "openid%20user%2FEncounter.crus").await;

    // A sensitivity the user does not hold hides the encounter (FH7.33).
    // Reading one encounter needs admin/super, so the list is asked by id.
    let all = format!("?patient={VERA}");
    assert_eq!(visits(&app, &staff, &all).await, ["c3", "c1"]);
    let hidden = "?_id=9a0e0000-0000-4000-8000-0000000000c2";
    assert_eq!(visits(&app, &staff, hidden).await, Vec::<String>::new());
    // Pages are of what is seen, with no hole (FH7.34).
    let second = format!("{all}&_count=1&_offset=1");
    assert_eq!(visits(&app, &staff, &second).await, ["c1"]);
    // Nor when more are hidden, newer than these, than are read at once.
    let many = "
        INSERT INTO form_encounter (id, pid, encounter, uuid, date, sensitivity)
        SELECT 947000 + n, 9470, 947000 + n, gen_random_uuid(), '2025-02-01', 'synthetic_secret'
          FROM generate_series(1, 150) n;";
    sqlx::raw_sql(many).execute(&pool).await.expect("many");
    assert_eq!(visits(&app, &staff, &second).await, ["c1"]);
    let past = format!("{all}&_count=5&_offset=1");
    assert_eq!(visits(&app, &staff, &past).await, ["c1"]);
    sqlx::raw_sql("DELETE FROM form_encounter WHERE id BETWEEN 947001 AND 947150")
        .execute(&pool)
        .await
        .expect("fewer");
    let (_, body) = fhir_get(&app, &staff, &format!("/Encounter{all}")).await;
    assert_eq!(
        body["entry"][0]["resource"]["location"][0]["location"]["reference"],
        "Location/9a0e0000-0000-4000-8000-0000000000f1",
        "{body}"
    );

    // A patient's token finds only that patient's, sensitive ones too.
    let grants = "&grant%5Bpatient-Encounter%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Encounter%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Encounter.rs";
    let (patient_client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    assert_eq!(visits(&app, vera, "").await, ["c3", "c2", "c1"]);
    let other = "?patient=9a0e0000-0000-4000-8000-0000000000bb";
    assert_eq!(visits(&app, vera, other).await, Vec::<String>::new());
    let (status, _) = fhir_get(
        &app,
        vera,
        "/Encounter/9a0e0000-0000-4000-8000-0000000000c4",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's (FH7.32)");
    let (status, _) = fhir_get(
        &app,
        vera,
        "/Encounter/9a0e0000-0000-4000-8000-0000000000c1",
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    forget_client(&pool, &id).await;
    forget_client(&pool, &patient_client).await;
    sqlx::raw_sql(VISITS_GONE)
        .execute(&pool)
        .await
        .expect("clean");
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    live.finish().await;
}

const PROBLEMS: &str = "
INSERT INTO lists (id, uuid, pid, type, title, activity) VALUES
  (9470, '9a0e0000-0000-4000-8000-0000000000d1', 9470, 'medical_problem', 'Synthetic open', 1),
  (9471, '9a0e0000-0000-4000-8000-0000000000d2', 9470, 'medical_problem', 'Synthetic secret', 1),
  (9472, '9a0e0000-0000-4000-8000-0000000000d3', 9471, 'medical_problem', 'Synthetic other', 1);
INSERT INTO issue_encounter (id, pid, list_id, encounter, resolved) VALUES
  (9470, 9470, 9471, 94702, 0);";

const PROBLEMS_GONE: &str = "
DELETE FROM issue_encounter WHERE id BETWEEN 9470 AND 9479;
DELETE FROM lists WHERE id BETWEEN 9470 AND 9479;";

/// The titles a condition search finds.
async fn problems(app: &axum::Router, token: &str, query: &str) -> Vec<String> {
    let (status, body) = fhir_get(app, token, &format!("/Condition{query}")).await;
    assert_eq!(status, StatusCode::OK, "{query}: {body}");
    let entries = body["entry"].as_array().cloned().unwrap_or_default();
    entries
        .iter()
        .map(|e| {
            e["resource"]["code"]["text"]
                .as_str()
                .unwrap_or("")
                .to_owned()
        })
        .collect()
}

/// `POST` and `PUT /fhir/Patient` (FH7.203, FH7.204): what the golden
/// cases cannot see, the fields stored.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_patients_are_written() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (_, staff) = api_token(
        &live,
        "openid%20user%2FPatient.crus%20user%2FPractitioner.crus",
    )
    .await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let (status, _, created) = write(
        "POST",
        "/Patient".to_owned(),
        serde_json::json!({
            "resourceType": "Patient",
            "name": [{"use": "official", "family": "Zzfhirwrite", "given": ["Golden", "M"], "prefix": ["Dr."]}],
            "gender": "Female",
            "birthDate": "1980-02-03",
            "active": false,
            "deceasedDateTime": "2020-05-06T07:08:09+02:00",
            "address": [{"line": ["1 Main St", "Apt 2"], "city": "Springfield", "state": "IL", "postalCode": "62701"}],
            "telecom": [{"system": "phone", "value": "555-0102", "use": "mobile"}, {"system": "email", "value": "d@direct.example", "use": "mobile"}],
            "identifier": [{"type": {"coding": [{"code": "SS"}]}, "value": "123-45-6789"}, {"type": {"coding": [{"code": "PT"}]}, "value": "ZZ-1"}]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let uuid = created["uuid"].as_str().expect("uuid").to_owned();
    let row: (String, String, String, String, String, String, String, String, String, String, i16, bool) = sqlx::query_as(
        "SELECT fname, mname, lname, title, street, city, phone_cell, email_direct, ss, pubpid, active::int2,
                deceased_date = to_char('2020-05-06T07:08:09+02:00'::timestamptz, 'YYYY-MM-DD HH24:MI:SS')::timestamp
           FROM patient_data WHERE uuid = $1::uuid",
    )
    .bind(&uuid)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(
        row,
        (
            "Golden".into(),
            "M".into(),
            "Zzfhirwrite".into(),
            "Dr.".into(),
            "1 Main St\nApt 2".into(),
            "Springfield".into(),
            "555-0102".into(),
            "d@direct.example".into(),
            "123-45-6789".into(),
            "ZZ-1".into(),
            0,
            true
        )
    );

    // The update answers the patient as it is read.
    let (status, _, updated) = write(
        "PUT",
        format!("/Patient/{uuid}"),
        serde_json::json!({
            "resourceType": "Patient",
            "name": [{"use": "official", "family": "Zzfhirwritten", "given": ["Golden"]}],
            "gender": "Female",
            "birthDate": "1980-02-04",
            "deceasedBoolean": false
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    let (_, read) = fhir_get(&app, &staff, &format!("/Patient/{uuid}")).await;
    assert_eq!(updated, read);
    assert_eq!(read["name"][0]["family"], "Zzfhirwritten");
    assert_eq!(read["birthDate"], "1980-02-04");
    assert_eq!(read["deceasedBoolean"], false);
    sqlx::query("DELETE FROM patient_data WHERE uuid = $1::uuid")
        .bind(&uuid)
        .execute(&pool)
        .await
        .expect("cleaned");
    live.finish().await;
}

/// `POST /fhir/Practitioner` (FH7.209, FH7.211): the fields stored and the
/// user name OpenEMR makes.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_practitioners_are_written() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let (_, staff) = api_token(&live, "openid%20user%2FPractitioner.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    // An administrator.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (status, _, made) = write(
        "POST",
        "/Practitioner".to_owned(),
        serde_json::json!({
            "resourceType": "Practitioner",
            "name": [{"use": "official", "family": "Zzfhirdoc", "given": ["Golden"]}],
            "identifier": [{"system": "http://hl7.org/fhir/sid/us-npi", "value": "1234567893"}],
            "telecom": [{"system": "phone", "value": "555-0103", "use": "work"}],
            "address": [{"line": ["1 A"], "city": "C"}, {"line": ["2 B"], "city": "D"}]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let (username, phonew1, city): (String, String, String) =
        sqlx::query_as("SELECT username, phonew1, city FROM users WHERE uuid = $1::uuid")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .expect("stored");
    assert!(
        username.starts_with("ZzfhirdocGolden") && username.len() == 15 + 13,
        "{username}"
    );
    assert_eq!((phonew1.as_str(), city.as_str()), ("555-0103", "D"));
    sqlx::query("DELETE FROM users WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_conditions_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    // A physician writes medical records.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (_, staff) = api_token(&live, "openid%20user%2FCondition.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let subject = serde_json::json!({ "reference": format!("https://emr.example/apis/default/fhir/Patient/{VERA}") });
    let (status, _, made) = write(
        "POST",
        "/Condition".to_owned(),
        serde_json::json!({
            "resourceType": "Condition",
            "subject": subject,
            "code": { "coding": [{ "system": "http://snomed.info/sct", "code": "44054006" }], "text": "Zz written" },
            "clinicalStatus": { "coding": [{ "code": "resolved" }] },
            "onsetDateTime": "2020-01-02T23:30:00-05:00",
            "note": [{ "text": "One" }, { "text": "Two" }],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let stored: (String, String, String, i32, String, String) = sqlx::query_as(
        "SELECT type, title, diagnosis, outcome, comments, \
           (begdate::date = ('2020-01-02T23:30:00-05:00'::timestamptz)::date)::text \
         FROM lists WHERE uuid = $1::uuid",
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(
        stored,
        (
            "medical_problem".to_owned(),
            "Zz written".to_owned(),
            "SNOMED-CT:44054006".to_owned(),
            1,
            "One\n\nTwo".to_owned(),
            "true".to_owned()
        )
    );
    // A change that sets no column is refused, naming only an incident.
    let bare = serde_json::json!({ "resourceType": "Condition", "subject": subject });
    let (status, _, refused) = write("PUT", format!("/Condition/{id}"), bare).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{refused}");
    let text = refused["issue"][0]["details"]["text"]
        .as_str()
        .expect("text");
    assert!(
        text.starts_with(
            "The resource could not be updated: see server logs for details (incident "
        ),
        "{text}"
    );
    let changed = serde_json::json!({
        "resourceType": "Condition",
        "id": id,
        "subject": subject,
        "code": { "text": "Zz changed" },
    });
    let (status, _, answered) = write("PUT", format!("/Condition/{id}"), changed).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    assert_eq!(answered["code"]["text"], "Zz changed");
    // What the change leaves out stays as it was.
    assert_eq!(answered["clinicalStatus"]["coding"][0]["code"], "resolved");
    assert!(answered["recordedDate"].is_string(), "{answered}");
    sqlx::query("DELETE FROM lists WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_allergies_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    // A physician, who may name only themself as the recorder.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (me, username): (String, String) = sqlx::query_as(
        "UPDATE users SET uuid = coalesce(uuid, gen_random_uuid()) WHERE id = 9450 \
         RETURNING uuid::text, username",
    )
    .fetch_one(&pool)
    .await
    .expect("own uuid");
    let other = "9a0e0000-0000-4000-8000-0000000000f1";
    sqlx::raw_sql(
        "DELETE FROM users WHERE id = 9451; \
         INSERT INTO users (id, username, uuid) \
         VALUES (9451, 'zz_other', '9a0e0000-0000-4000-8000-0000000000f1')",
    )
    .execute(&pool)
    .await
    .expect("another practitioner");
    let (_, staff) = api_token(&live, "openid%20user%2FAllergyIntolerance.crs").await;
    let post = |body: serde_json::Value| {
        let request = Request::builder()
            .method("POST")
            .uri("/apis/default/fhir/AllergyIntolerance")
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let allergy = |recorder: &str| {
        serde_json::json!({
            "resourceType": "AllergyIntolerance",
            "patient": { "reference": format!("Patient/{VERA}") },
            "code": { "text": "Zz latex" },
            "clinicalStatus": { "coding": [{ "code": "inactive" }] },
            "criticality": "low",
            "reaction": [{ "manifestation": [{ "coding": [{ "system": "http://snomed.info/sct", "code": "247472004" }] }] }],
            "recorder": { "reference": format!("Practitioner/{recorder}") },
        })
    };
    let (status, _, refused) = post(allergy(other)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    let (status, _, made) = post(allergy(&me)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let stored: (String, String, String, String, String, bool) = sqlx::query_as(
        "SELECT type, title, severity_al, reaction, \"user\", enddate::date = CURRENT_DATE \
         FROM lists WHERE uuid = $1::uuid",
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(
        stored,
        (
            "allergy".to_owned(),
            "Zz latex".to_owned(),
            "mild".to_owned(),
            "SNOMED-CT:247472004".to_owned(),
            username,
            true
        )
    );
    sqlx::query("DELETE FROM lists WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
    sqlx::raw_sql("DELETE FROM users WHERE id = 9451")
        .execute(&pool)
        .await
        .expect("cleaned");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_immunizations_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let me: String = sqlx::query_scalar(
        "UPDATE users SET uuid = coalesce(uuid, gen_random_uuid()) WHERE id = 9450 \
         RETURNING uuid::text",
    )
    .fetch_one(&pool)
    .await
    .expect("own uuid");
    let (_, staff) = api_token(&live, "openid%20user%2FImmunization.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let patient = serde_json::json!({ "reference": format!("Patient/{VERA}") });
    let (status, _, made) = write(
        "POST",
        "/Immunization".to_owned(),
        serde_json::json!({
            "resourceType": "Immunization",
            "status": "completed",
            "patient": patient,
            "vaccineCode": { "coding": [{ "code": "207" }] },
            "occurrenceDateTime": "2025-05-01",
            "doseQuantity": { "value": 0.5, "code": "mL" },
            "performer": [{ "actor": { "reference": format!("Practitioner/{me}") } }],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let changed = serde_json::json!({
        "resourceType": "Immunization",
        "patient": patient,
        "note": [{ "text": "Zz left arm" }],
    });
    let (status, _, answered) = write("PUT", format!("/Immunization/{id}"), changed).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    let stored: (String, String, Option<i64>, String) = sqlx::query_as(
        "SELECT cvx_code, amount_administered_unit, administered_by_id, note \
         FROM immunizations WHERE uuid = $1::uuid",
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .expect("stored");
    let unit: String = sqlx::query_scalar(
        "SELECT option_id FROM list_options WHERE list_id = 'drug_units' AND title = 'mL'",
    )
    .fetch_one(&pool)
    .await
    .expect("unit");
    assert_eq!(
        stored,
        ("207".to_owned(), unit, Some(9450), "Zz left arm".to_owned())
    );
    sqlx::query("DELETE FROM immunizations WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_goals_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const VISIT: &str = "9a0e0000-0000-4000-8000-0000000000c1";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    // An administrator: goals are written with `admin/super`.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(&live, "openid%20user%2FGoal.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let goal = |text: &str| {
        serde_json::json!({
            "resourceType": "Goal",
            "lifecycleStatus": "active",
            "description": { "text": text },
            "subject": { "reference": format!("Patient/{VERA}") },
            "startDate": "2025-03",
            "extension": [{
                "url": "http://hl7.org/fhir/StructureDefinition/encounter-associatedEncounter",
                "valueReference": { "reference": format!("Encounter/{VISIT}") },
            }],
        })
    };
    let (status, _, made) = write("POST", "/Goal".to_owned(), goal("Zz walk")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    assert_eq!(id, format!("{VISIT}-SK-{}", made["form_id"]));
    let (status, _, changed) = write("PUT", format!("/Goal/{id}"), goal("Zz run")).await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT description, plan_status, to_char(date, 'YYYY-MM-DD') FROM form_care_plan \
         WHERE id = $1 AND care_plan_type = 'goal'",
    )
    .bind(made["form_id"].as_i64().expect("form id"))
    .fetch_all(&pool)
    .await
    .expect("stored");
    assert_eq!(
        rows,
        vec![(
            "Zz run".to_owned(),
            "active".to_owned(),
            "2025-03-01".to_owned()
        )]
    );
    sqlx::query("DELETE FROM form_care_plan WHERE id = $1")
        .bind(made["form_id"].as_i64().expect("form id"))
        .execute(&pool)
        .await
        .expect("cleaned");
    sqlx::query("DELETE FROM forms WHERE form_id = $1 AND formdir = 'care_plan'")
        .bind(made["form_id"].as_i64().expect("form id"))
        .execute(&pool)
        .await
        .expect("cleaned");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_care_plans_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const VISIT: &str = "9a0e0000-0000-4000-8000-0000000000c1";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (_, staff) = api_token(&live, "openid%20user%2FCarePlan.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let plan = |when: &str| {
        serde_json::json!({
            "resourceType": "CarePlan",
            "status": "active",
            "intent": "plan",
            "subject": { "reference": format!("Patient/{VERA}") },
            "encounter": { "reference": format!("Encounter/{VISIT}") },
            "period": { "start": "2025-07" },
            "activity": [
                { "detail": { "code": { "text": "Zz walk" }, "scheduledString": when } },
                { "detail": { "description": "Zz rest", "status": "scheduled" } },
            ],
        })
    };
    let (status, _, made) = write("POST", "/CarePlan".to_owned(), plan("daily")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let form = made["form_id"].as_i64().expect("form id");
    let (status, _, changed) = write("PUT", format!("/CarePlan/{id}"), plan("2025-08-15")).await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    let rows: Vec<(String, String, Option<String>, String)> = sqlx::query_as(
        "SELECT codetext || description, plan_status, to_char(proposed_date, 'YYYY-MM-DD'), \
           to_char(date, 'YYYY-MM-DD') \
         FROM form_care_plan WHERE id = $1 AND care_plan_type = 'plan_of_care' ORDER BY codetext DESC",
    )
    .bind(form)
    .fetch_all(&pool)
    .await
    .expect("stored");
    assert_eq!(
        rows,
        vec![
            (
                "Zz walk".to_owned(),
                "active".to_owned(),
                Some("2025-08-15".to_owned()),
                "2025-07-01".to_owned()
            ),
            (
                "Zz rest".to_owned(),
                "scheduled".to_owned(),
                None,
                "2025-07-01".to_owned()
            ),
        ]
    );
    for sql in [
        "DELETE FROM form_care_plan WHERE id = $1",
        "DELETE FROM forms WHERE form_id = $1 AND formdir = 'care_plan'",
    ] {
        sqlx::query(sql)
            .bind(form)
            .execute(&pool)
            .await
            .expect("cleaned");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_care_teams_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let me: String = sqlx::query_scalar(
        "UPDATE users SET uuid = coalesce(uuid, gen_random_uuid()) WHERE id = 9450 \
         RETURNING uuid::text",
    )
    .fetch_one(&pool)
    .await
    .expect("own uuid");
    let (_, staff) = api_token(&live, "openid%20user%2FCareTeam.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let team = |members: serde_json::Value| {
        serde_json::json!({
            "resourceType": "CareTeam",
            "name": "Zz team",
            "subject": { "reference": format!("Patient/{VERA}") },
            "participant": members,
        })
    };
    let member = serde_json::json!([{
        "member": { "reference": format!("Practitioner/{me}") },
        "role": [{ "coding": [{ "code": "nurse" }] }],
    }]);
    let (status, _, made) = write("POST", "/CareTeam".to_owned(), team(member)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["providers"][0]["role"], "nurse");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let team_id = made["id"].as_i64().expect("id");
    let (status, _, changed) = write(
        "PUT",
        format!("/CareTeam/{id}"),
        team(serde_json::json!([])),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    let members: Vec<(String, Option<i64>)> = sqlx::query_as(
        "SELECT status, created_by::bigint FROM care_team_member WHERE care_team_id = $1",
    )
    .bind(team_id)
    .fetch_all(&pool)
    .await
    .expect("members");
    assert_eq!(members, vec![("inactive".to_owned(), Some(9450))]);
    for sql in [
        "DELETE FROM care_team_member WHERE care_team_id = $1",
        "DELETE FROM care_teams WHERE id = $1",
    ] {
        sqlx::query(sql)
            .bind(team_id)
            .execute(&pool)
            .await
            .expect("cleaned");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_practitioner_roles_are_written() {
    const CLINIC: &str = "9a0e0000-0000-4000-8000-0000000000f0";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let me: String = sqlx::query_scalar(
        "UPDATE users SET uuid = coalesce(uuid, gen_random_uuid()) WHERE id = 9450 \
         RETURNING uuid::text",
    )
    .fetch_one(&pool)
    .await
    .expect("own uuid");
    let (_, staff) = api_token(&live, "openid%20user%2FPractitionerRole.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let role = |code: &str| {
        serde_json::json!({
            "resourceType": "PractitionerRole",
            "practitioner": { "reference": format!("Practitioner/{me}") },
            "organization": { "reference": format!("Organization/{CLINIC}") },
            "code": [{ "coding": [{ "code": code }] }],
        })
    };
    let (status, _, made) = write("POST", "/PractitionerRole".to_owned(), role("225800000X")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let (status, _, again) =
        write("POST", "/PractitionerRole".to_owned(), role("225800000X")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{again}");
    // A role code is matched without regard to case, as MySQL compares, and
    // stored as its list writes it, so that it is read back (FH7.252).
    let (status, _, changed) =
        write("PUT", format!("/PractitionerRole/{id}"), role("102l00000x")).await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT field_id, field_value FROM facility_user_ids WHERE uid = 9450 \
         AND facility_id = 9470 ORDER BY field_id",
    )
    .fetch_all(&pool)
    .await
    .expect("stored");
    assert_eq!(
        rows,
        vec![
            ("provider_id".to_owned(), "9450".to_owned()),
            ("role_code".to_owned(), "102L00000X".to_owned()),
        ]
    );
    sqlx::query("DELETE FROM facility_user_ids WHERE uid = 9450 AND facility_id = 9470")
        .execute(&pool)
        .await
        .expect("cleaned");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_persons_are_written() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(&live, "openid%20user%2FPerson.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let person = serde_json::json!({
        "resourceType": "Person",
        "identifier": [{ "system": "http://hl7.org/fhir/sid/us-npi", "value": "1234567893" }],
        "name": [{ "family": "Zzperson", "given": ["Golden"], "prefix": "Dr." }],
        "address": [{ "line": ["1 Main", "Apt 2"], "city": "Lakeside" }],
    });
    let (status, _, made) = write("POST", "/Person".to_owned(), person).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let changed = serde_json::json!({
        "resourceType": "Person",
        "telecom": [{ "system": "email", "value": "zz@example.org" }],
    });
    let (status, _, answered) = write("PUT", format!("/Person/{id}"), changed).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    let stored: (String, String, String, String, String) =
        sqlx::query_as("SELECT npi, lname, title, street, email FROM users WHERE uuid = $1::uuid")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .expect("stored");
    // A prefix given as text is read as PHP indexes a string: its first letter.
    assert_eq!(
        stored,
        (
            "1234567893".to_owned(),
            "Zzperson".to_owned(),
            "D".to_owned(),
            "1 Main".to_owned(),
            "zz@example.org".to_owned()
        )
    );
    sqlx::query("DELETE FROM users WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_medications_are_written() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(&live, "openid%20user%2FMedication.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let drug = serde_json::json!({
        "resourceType": "Medication",
        "status": "active",
        "code": { "text": "Zz salve" },
    });
    let (status, _, made) = write("POST", "/Medication".to_owned(), drug).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let changed = serde_json::json!({
        "resourceType": "Medication",
        "status": "inactive",
        "code": { "coding": [{ "system": "http://www.nlm.nih.gov/research/umls/rxnorm", "code": "197361" }] },
        "form": { "coding": [{ "code": "C28944" }] },
    });
    let (status, _, answered) = write("PUT", format!("/Medication/{id}"), changed).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    let stored: (String, i32, Option<String>, String) = sqlx::query_as(
        "SELECT name, active::int, drug_code, form FROM drugs WHERE uuid = $1::uuid",
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(
        stored,
        (
            "Zz salve".to_owned(),
            0,
            Some("RXCUI:197361".to_owned()),
            "10".to_owned()
        )
    );
    sqlx::query("DELETE FROM drugs WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_devices_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(&live, "openid%20user%2FDevice.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let device = serde_json::json!({
        "resourceType": "Device",
        "patient": { "reference": format!("Patient/{VERA}") },
        "type": { "text": "Zz implant" },
        "manufacturer": "Acme/Médical",
    });
    let (status, _, made) = write("POST", "/Device".to_owned(), device).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let changed = serde_json::json!({ "resourceType": "Device", "lotNumber": "L1" });
    let (status, _, answered) = write("PUT", format!("/Device/{id}"), changed).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    assert_eq!(answered["lotNumber"], "L1");
    let stored: (String, String) =
        sqlx::query_as("SELECT title, udi_data FROM lists WHERE uuid = $1::uuid")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .expect("stored");
    // The change replaces the stored elements, as OpenEMR's does.
    assert_eq!(
        stored,
        (
            "Zz implant".to_owned(),
            r#"{"standard_elements":{"lotNumber":"L1"}}"#.to_owned()
        )
    );
    sqlx::query("DELETE FROM lists WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_tasks_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(&live, "openid%20user%2FTask.crus").await;
    let write =
        |method: &'static str, path: String, version: Option<&str>, body: serde_json::Value| {
            let mut request = Request::builder()
                .method(method)
                .uri(format!("/apis/default/fhir{path}"))
                .header("authorization", format!("Bearer {staff}"))
                .header("content-type", "application/json");
            if let Some(version) = version {
                request = request.header("if-match", version);
            }
            send(
                &app,
                request.body(Body::from(body.to_string())).expect("request"),
            )
        };
    let task = |status: &str| {
        serde_json::json!({
            "resourceType": "Task",
            "status": status,
            "intent": "order",
            "for": { "reference": format!("Patient/{VERA}") },
            "input": [{ "type": { "text": "Note" }, "valueString": "Call back" }],
        })
    };
    let (status, headers, made) = write("POST", "/Task".to_owned(), None, task("requested")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(
        headers.get("etag").map(|v| v.to_str().unwrap_or_default()),
        Some("W/\"1\"")
    );
    let id = made["id"].as_str().expect("id").to_owned();
    let (status, _, changed) = write(
        "PUT",
        format!("/Task/{id}"),
        Some("W/\"1\""),
        task("in-progress"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    assert_eq!(changed["meta"]["versionId"], "2");
    // The version read before the change is now stale.
    let (status, _, stale) = write(
        "PUT",
        format!("/Task/{id}"),
        Some("W/\"1\""),
        task("completed"),
    )
    .await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED, "{stale}");
    sqlx::raw_sql(
        "DELETE FROM task_input WHERE task_id IN (SELECT id FROM task WHERE patient_id = 9470); \
         DELETE FROM task WHERE patient_id = 9470;",
    )
    .execute(&pool)
    .await
    .expect("cleaned");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_medication_requests_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(&live, "openid%20user%2FMedicationRequest.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let order = |status: &str| {
        serde_json::json!({
            "resourceType": "MedicationRequest",
            "status": status,
            "intent": "order",
            "subject": { "reference": format!("Patient/{VERA}") },
            "medicationCodeableConcept": { "text": "Synthetic tablets" },
            "dosageInstruction": [{ "text": "One daily" }],
        })
    };
    let (status, _, made) = write("POST", "/MedicationRequest".to_owned(), order("active")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let (status, _, answered) =
        write("PUT", format!("/MedicationRequest/{id}"), order("stopped")).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    let stored: (Option<i32>, Option<String>) = sqlx::query_as(
        "SELECT active, drug_dosage_instructions FROM prescriptions WHERE uuid = $1::uuid",
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(stored, (Some(0), Some("One daily".to_owned())));
    sqlx::query("DELETE FROM prescriptions WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_vital_signs_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const VISIT: &str = "9a0e0000-0000-4000-8000-0000000000c1";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(&live, "openid%20user%2FObservation.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let weight = |kilograms: f64| {
        serde_json::json!({
            "resourceType": "Observation",
            "status": "final",
            "category": [{ "coding": [{ "system": "http://terminology.hl7.org/CodeSystem/observation-category", "code": "vital-signs" }] }],
            "code": { "coding": [{ "system": "http://loinc.org", "code": "29463-7" }] },
            "subject": { "reference": format!("Patient/{VERA}") },
            "encounter": { "reference": format!("Encounter/{VISIT}") },
            "effectiveDateTime": "2026-04-01T09:00:00Z",
            "valueQuantity": { "value": kilograms, "unit": "kg" },
        })
    };
    let (status, _, made) = write("POST", "/Observation".to_owned(), weight(70.0)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    // A second reading of the same vital sign at the same time is refused.
    let (status, _, again) = write("POST", "/Observation".to_owned(), weight(71.0)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{again}");
    let (status, _, answered) = write("PUT", format!("/Observation/{id}"), weight(72.0)).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    let stored: String = sqlx::query_scalar(
        "SELECT weight::text FROM form_vitals WHERE pid = 9470 ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .expect("stored");
    // Stored in pounds, as OpenEMR stores weight.
    assert_eq!(stored, "158.732829");
    sqlx::raw_sql(
        "DELETE FROM forms WHERE formdir = 'vitals' AND pid = 9470; \
         DELETE FROM form_vitals WHERE pid = 9470;",
    )
    .execute(&pool)
    .await
    .expect("cleaned");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_encounters_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(&live, "openid%20user%2FEncounter.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let visit = |reason: &str| {
        serde_json::json!({
            "resourceType": "Encounter",
            "status": "finished",
            "class": { "code": "AMB" },
            "subject": { "reference": format!("Patient/{VERA}") },
            "period": { "start": "2026-03-01T10:00:00Z" },
            "reasonCode": [{ "text": reason }],
        })
    };
    let (status, _, made) = write("POST", "/Encounter".to_owned(), visit("First visit")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["reason"], "First visit");
    let id = made["euuid"].as_str().expect("euuid").to_owned();
    let (status, _, answered) = write("PUT", format!("/Encounter/{id}"), visit("Changed")).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    assert_eq!(answered["resourceType"], "Encounter");
    let reason: String =
        sqlx::query_scalar("SELECT reason FROM form_encounter WHERE uuid = $1::uuid")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .expect("stored");
    assert_eq!(reason, "Changed");
    for sql in [
        "DELETE FROM forms WHERE formdir = 'newpatient' AND encounter = \
         (SELECT encounter FROM form_encounter WHERE uuid = $1::uuid)",
        "DELETE FROM form_encounter WHERE uuid = $1::uuid",
    ] {
        sqlx::query(sql)
            .bind(&id)
            .execute(&pool)
            .await
            .expect("cleaned");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_service_requests_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (_, staff) = api_token(&live, "openid%20user%2FServiceRequest.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let order = |codes: serde_json::Value| {
        serde_json::json!({
            "resourceType": "ServiceRequest",
            "status": "active",
            "intent": "order",
            "subject": { "reference": format!("Patient/{VERA}") },
            "code": { "coding": codes },
        })
    };
    let glucose = serde_json::json!([{ "system": "http://loinc.org", "code": "2345-7", "display": "Glucose" }]);
    let (status, _, made) = write("POST", "/ServiceRequest".to_owned(), order(glucose)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let two = serde_json::json!([
        { "system": "http://loinc.org", "code": "718-7", "display": "Hemoglobin" },
        { "system": "http://loinc.org", "code": "4548-4" },
    ]);
    let (status, _, answered) = write("PUT", format!("/ServiceRequest/{id}"), order(two)).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    assert_eq!(answered["resourceType"], "ServiceRequest");
    // The change replaces the order's codes.
    let codes: Vec<String> = sqlx::query_scalar(
        "SELECT c.procedure_code FROM procedure_order_code c \
         JOIN procedure_order o ON o.procedure_order_id = c.procedure_order_id \
         WHERE o.uuid = $1::uuid ORDER BY c.procedure_order_seq",
    )
    .bind(&id)
    .fetch_all(&pool)
    .await
    .expect("stored");
    assert_eq!(codes, ["718-7", "4548-4"]);
    for sql in [
        "DELETE FROM procedure_order_code WHERE procedure_order_id = \
         (SELECT procedure_order_id FROM procedure_order WHERE uuid = $1::uuid)",
        "DELETE FROM procedure_order WHERE uuid = $1::uuid",
    ] {
        sqlx::query(sql)
            .bind(&id)
            .execute(&pool)
            .await
            .expect("cleaned");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_coverages_are_written() {
    const ZED: &str = "9a0e0000-0000-4000-8000-0000000099c1";
    const PAYER: &str = "9a0e0000-0000-4000-8000-0000000099c2";
    const SETUP: &str = "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450); \
         DELETE FROM insurance_data WHERE pid = 9971; \
         DELETE FROM patient_data WHERE pid = 9971; \
         DELETE FROM insurance_companies WHERE id = 9971; \
         INSERT INTO patient_data (id, pid, uuid, fname, lname, dob, sex, street, postal_code, city, state) \
         VALUES (9971, 9971, '9a0e0000-0000-4000-8000-0000000099c1', 'Zed', 'Zzcover', '1970-01-02', \
           'Male', '1 Cover St', '90210', 'Lakeside', 'CA'); \
         INSERT INTO insurance_companies (id, uuid, name) \
         VALUES (9971, '9a0e0000-0000-4000-8000-0000000099c2', 'Zz Payer');";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::raw_sql(SETUP)
        .execute(&pool)
        .await
        .expect("patient and payer");
    let (_, staff) = api_token(&live, "openid%20user%2FCoverage.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let policy = |plan: &str| {
        serde_json::json!({
            "resourceType": "Coverage",
            "beneficiary": { "reference": format!("Patient/{ZED}") },
            "payor": [{ "reference": format!("Organization/{PAYER}") }],
            "subscriberId": "ZC-1",
            "relationship": { "coding": [{ "code": "self" }] },
            "order": 1,
            "period": { "start": "2024-01-01" },
            "class": [{ "type": { "coding": [{ "code": "plan" }] }, "value": plan }],
        })
    };
    let (status, _, made) = write("POST", "/Coverage".to_owned(), policy("First Plan")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    // The subscriber, the patient, is filled from the patient.
    assert_eq!(made["subscriber_street"], "1 Cover St");
    assert_eq!(made["accept_assignment"], "TRUE");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let (status, _, answered) =
        write("PUT", format!("/Coverage/{id}"), policy("Second Plan")).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    assert_eq!(answered["resourceType"], "Coverage");
    let plan: String =
        sqlx::query_scalar("SELECT plan_name FROM insurance_data WHERE uuid = $1::uuid")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .expect("stored");
    assert_eq!(plan, "Second Plan");
    sqlx::raw_sql(
        "DELETE FROM insurance_data WHERE pid = 9971; \
         DELETE FROM patient_data WHERE pid = 9971; \
         DELETE FROM insurance_companies WHERE id = 9971;",
    )
    .execute(&pool)
    .await
    .expect("cleaned");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_appointments_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const CLINIC: &str = "9a0e0000-0000-4000-8000-0000000097a1";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql(
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450); \
         DELETE FROM facility WHERE id = 9971; \
         INSERT INTO facility (id, uuid, name) \
         VALUES (9971, '9a0e0000-0000-4000-8000-0000000097a1', 'Zz Appointment Clinic');",
    )
    .execute(&pool)
    .await
    .expect("physician and clinic");
    let (_, staff) = api_token(&live, "openid%20user%2FAppointment.crus").await;
    let body = serde_json::json!({
        "resourceType": "Appointment",
        "status": "booked",
        "start": "2027-03-04T09:30:00Z",
        "end": "2027-03-04T10:15:00Z",
        "comment": "<i>Fasting</i>",
        "participant": [
            { "actor": { "reference": format!("Patient/{VERA}") } },
            { "actor": { "reference": format!("Location/{CLINIC}") } },
        ],
    });
    let request = Request::builder()
        .method("POST")
        .uri("/apis/default/fhir/Appointment")
        .header("authorization", format!("Bearer {staff}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("request");
    let (status, _, made) = send(&app, request).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["pc_apptstatus"], "*");
    assert_eq!(made["pc_duration"], 2700);
    assert_eq!(made["pc_hometext"], "Fasting");
    assert_eq!(made["pc_facility"], 9971);
    let eid = made["pc_eid"].as_i64().expect("pc_eid");
    let stored: (String, i32, String) = sqlx::query_as(
        "SELECT pc_title, pc_billing_location::int, pc_endtime::text \
         FROM openemr_postcalendar_events WHERE pc_eid = $1",
    )
    .bind(eid)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(
        stored,
        ("Office Visit".to_owned(), 9971, "10:15:00".to_owned())
    );
    for sql in [
        "DELETE FROM openemr_postcalendar_events WHERE pc_eid = $1",
        "DELETE FROM facility WHERE id = 9971 AND $1 > 0",
    ] {
        sqlx::query(sql)
            .bind(eid)
            .execute(&pool)
            .await
            .expect("cleaned");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_related_persons_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (_, staff) = api_token(&live, "openid%20user%2FRelatedPerson.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let kin = |phone: &str| {
        serde_json::json!({
            "resourceType": "RelatedPerson",
            "patient": { "reference": format!("Patient/{VERA}") },
            "relationship": [{ "coding": [{ "system": "http://terminology.hl7.org/CodeSystem/v3-RoleCode", "code": "MTH" }] }],
            "name": [{ "family": "Zzkin", "given": ["Ann"] }],
            "telecom": [{ "value": phone }],
            "address": [{ "line": ["1 Kin St"], "city": "Lakeside" }],
        })
    };
    let (status, _, made) = write("POST", "/RelatedPerson".to_owned(), kin("555-0001")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let (status, _, answered) = write("PUT", format!("/RelatedPerson/{id}"), kin("555-0002")).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    // The change replaces the person's telephones and addresses.
    let points: (Vec<String>, i64) = sqlx::query_as(
        "SELECT array(SELECT t.value FROM contact_telecom t WHERE t.contact_id = c.id), \
           (SELECT count(*) FROM contact_address a WHERE a.contact_id = c.id) \
         FROM contact c JOIN person p ON c.foreign_table_name = 'person' AND c.foreign_id = p.id \
         WHERE p.uuid = $1::uuid",
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(points, (vec!["555-0002".to_owned()], 1));
    for sql in [
        "DELETE FROM contact_relation WHERE target_table = 'person' \
         AND target_id = (SELECT id FROM person WHERE uuid = $1::uuid)",
        "DELETE FROM person WHERE uuid = $1::uuid",
    ] {
        sqlx::query(sql)
            .bind(&id)
            .execute(&pool)
            .await
            .expect("cleaned");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_conditions_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    // A physician reads medical records, but holds no such sensitivity.
    // (An administrator would: a superuser holds every ACL.)
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FCondition.rs").await;

    // A diagnosis of a sensitive encounter is hidden, and a link without a
    // uuid is given one (FH7.39, FH7.41).
    let all = format!("?patient={VERA}");
    assert_eq!(problems(&app, &staff, &all).await, ["Synthetic open"]);
    let hidden = "?_id=9a0e0000-0000-4000-8000-0000000000d2";
    assert_eq!(problems(&app, &staff, hidden).await, Vec::<String>::new());
    assert_eq!(
        problems(&app, &staff, "?_count=1&_offset=1").await.len(),
        1,
        "paged"
    );

    // A patient's token finds only that patient's, sensitive ones too.
    let actions = "&grant%5Bpatient-Condition%5D%5Bactions%5D%5B%5D=r\
                   &grant%5Bpatient-Condition%5D%5Bactions%5D%5B%5D=s";
    let category = |system: &str, code: &str| {
        let value = format!("http://{system}/CodeSystem/condition-category|{code}");
        format!(
            "&grant%5Bpatient-Condition%5D%5Bcategories%5D%5B%5D={}",
            openemr_server::authorize::form_encode(&value)
        )
    };
    let scope = "openid launch/patient patient/Patient.rs patient/Condition.rs";

    // Granted health concerns only, no problem or diagnosis is found, not
    // even by id (FH7.43).
    let concerns = category("hl7.org/fhir/us/core", "health-concern");
    let (narrow_client, tokens) =
        launched_for(&app, VERA, scope, &format!("{actions}{concerns}")).await;
    let narrow = tokens["access_token"].as_str().expect("token");
    assert!(
        tokens["scope"]
            .as_str()
            .expect("scope")
            .contains("Condition.rs?category="),
        "{tokens}"
    );
    assert_eq!(problems(&app, narrow, "").await, Vec::<String>::new());
    let (status, _) = fhir_get(
        &app,
        narrow,
        "/Condition/9a0e0000-0000-4000-8000-0000000000d1",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "outside the category");
    forget_client(&pool, &narrow_client).await;

    // A patient's token finds only that patient's, sensitive ones too.
    let grants = format!(
        "{actions}{}{}",
        category("terminology.hl7.org", "problem-list-item"),
        category("terminology.hl7.org", "encounter-diagnosis")
    );
    let (patient_client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    assert_eq!(
        problems(&app, vera, "").await,
        ["Synthetic secret", "Synthetic open"]
    );
    let other = "?patient=9a0e0000-0000-4000-8000-0000000000bb";
    assert_eq!(problems(&app, vera, other).await, Vec::<String>::new());
    let (status, _) = fhir_get(
        &app,
        vera,
        "/Condition/9a0e0000-0000-4000-8000-0000000000d3",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's (FH7.39)");

    forget_client(&pool, &id).await;
    forget_client(&pool, &patient_client).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const DOSES_GONE: &str = "
DELETE FROM immunizations WHERE id BETWEEN 9470 AND 9479;
DELETE FROM prescriptions WHERE id BETWEEN 9470 AND 9479;";

const ALLERGIES: &str = "
INSERT INTO lists (id, uuid, pid, type, title, activity) VALUES
  (9474, '9a0e0000-0000-4000-8000-0000000000e1', 9470, 'allergy', 'Synthetic own', 1),
  (9475, '9a0e0000-0000-4000-8000-0000000000e2', 9471, 'allergy', 'Synthetic other', 1);
DELETE FROM immunizations WHERE id BETWEEN 9470 AND 9479;
INSERT INTO immunizations (id, uuid, patient_id, update_date) VALUES
  (9474, '9a0e0000-0000-4000-8000-0000000000a1', 9470, LOCALTIMESTAMP(0)),
  (9475, '9a0e0000-0000-4000-8000-0000000000a2', 9471, LOCALTIMESTAMP(0));
DELETE FROM prescriptions WHERE id BETWEEN 9470 AND 9479;
INSERT INTO prescriptions (id, uuid, patient_id, drug, refills, size, txdate, usage_category_title, request_intent_title) VALUES
  (9474, '9a0e0000-0000-4000-8000-0000000000f4', 9470, 'Synthetic own', 3, '0.5', CURRENT_DATE, 'x', 'x'),
  (9475, '9a0e0000-0000-4000-8000-0000000000f5', 9471, 'Synthetic other', 0, '1', CURRENT_DATE, 'x', 'x');";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_allergies_and_immunizations_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, ALLERGIES] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let actions = |resource: &str| {
        format!(
            "&grant%5Bpatient-{resource}%5D%5Bactions%5D%5B%5D=r\
             &grant%5Bpatient-{resource}%5D%5Bactions%5D%5B%5D=s"
        )
    };
    let grants = ["AllergyIntolerance", "Immunization", "MedicationRequest"]
        .map(actions)
        .concat();
    let scope = "openid launch/patient patient/Patient.rs patient/AllergyIntolerance.rs \
                 patient/Immunization.rs patient/MedicationRequest.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's, whether searched or read (FH7.44, FH7.50).
    for (resource, own, other) in [
        ("AllergyIntolerance", "e1", "e2"),
        ("Immunization", "a1", "a2"),
    ] {
        let full = |end: &str| format!("9a0e0000-0000-4000-8000-0000000000{end}");
        let (status, body) = fhir_get(&app, vera, &format!("/{resource}")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(bundled(&body), [full(own)]);
        let by_id = format!("/{resource}?_id={}", full(other));
        let (_, body) = fhir_get(&app, vera, &by_id).await;
        assert_eq!(body["total"], 0, "{body}");
        let (status, _) = fhir_get(&app, vera, &format!("/{resource}/{}", full(other))).await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "another patient's {resource}"
        );
    }

    // Prescriptions the same, and with their refills and part doses (FH7.57).
    let (_, body) = fhir_get(&app, vera, "/MedicationRequest").await;
    assert_eq!(
        bundled(&body),
        ["9a0e0000-0000-4000-8000-0000000000f4"],
        "{body}"
    );
    let sent = &body["entry"][0]["resource"];
    assert_eq!(sent["dispenseRequest"]["numberOfRepeatsAllowed"], 3);
    assert_eq!(
        sent["dosageInstruction"][0]["doseAndRate"][0]["doseQuantity"]["value"],
        0.5
    );
    let theirs = "9a0e0000-0000-4000-8000-0000000000f5";
    for query in [
        format!("?_id={theirs}"),
        "?patient=9a0e0000-0000-4000-8000-0000000000bb".to_owned(),
    ] {
        let (_, body) = fhir_get(&app, vera, &format!("/MedicationRequest{query}")).await;
        assert_eq!(body["total"], 0, "{query}: {body}");
    }
    let (status, _) = fhir_get(&app, vera, &format!("/MedicationRequest/{theirs}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    forget_client(&pool, &client).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, DOSES_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const READINGS: &str = "
INSERT INTO form_vitals (id, uuid, pid, date, pulse) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000071', 9470, '2025-01-02 10:00:00', 61),
  (9471, '9a0e0000-0000-4000-8000-000000000072', 9470, '2025-01-03 10:00:00', 62),
  (9472, '9a0e0000-0000-4000-8000-000000000073', 9471, '2025-01-05 10:00:00', 63);
INSERT INTO forms (id, pid, encounter, form_id, formdir, deleted) VALUES
  (9470, 9470, 94701, 9470, 'vitals', 0),
  (9471, 9470, 94702, 9471, 'vitals', 0),
  (9472, 9471, 94711, 9472, 'vitals', 0);
INSERT INTO procedure_order (procedure_order_id, patient_id, encounter_id, activity) VALUES
  (9470, 9470, 94701, 1), (9471, 9470, 94702, 1), (9472, 9471, 94711, 1);
INSERT INTO procedure_order_code (procedure_order_id, procedure_order_seq) VALUES
  (9470, 1), (9471, 1), (9472, 1);
INSERT INTO procedure_report (procedure_report_id, procedure_order_id, procedure_order_seq) VALUES
  (9470, 9470, 1), (9471, 9471, 1), (9472, 9472, 1);
INSERT INTO procedure_result (procedure_result_id, procedure_report_id, result_code, result, result_status) VALUES
  (9470, 9470, '2345-7', '91', 'final'), (9471, 9471, '2345-7', '92', 'final'),
  (9472, 9472, '2345-7', '93', 'final');
INSERT INTO history_data (id, uuid, pid, tobacco) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000081', 9470, '|currenttobacco|||7'),
  (9471, '9a0e0000-0000-4000-8000-000000000082', 9471, '|currenttobacco|||8');";

const READINGS_GONE: &str = "
DELETE FROM uuid_mapping WHERE target_uuid::text LIKE '9a0e0000-0000-4000-8000-00000000008%';
DELETE FROM history_data WHERE id BETWEEN 9470 AND 9479;
DELETE FROM uuid_mapping WHERE target_uuid::text LIKE '9a0e0000-0000-4000-8000-00000000007%';
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;
DELETE FROM form_vitals WHERE id BETWEEN 9470 AND 9479;
DELETE FROM procedure_result WHERE procedure_result_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_report WHERE procedure_report_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order_code WHERE procedure_order_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order WHERE procedure_order_id BETWEEN 9470 AND 9479;";

/// The values an observation search finds, in order.
async fn values(app: &axum::Router, token: &str, query: &str) -> Vec<i64> {
    let (status, body) = fhir_get(app, token, &format!("/Observation?{query}")).await;
    assert_eq!(status, StatusCode::OK, "{query}: {body}");
    let entries = body["entry"].as_array().cloned().unwrap_or_default();
    let mut found: Vec<i64> = entries
        .iter()
        .filter_map(|e| e["resource"]["valueQuantity"]["value"].as_i64())
        .collect();
    found.sort_unstable();
    found
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_vital_signs_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [READINGS_GONE, VISITS_GONE, VISITS, READINGS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FObservation.crus").await;
    let pulse = "code=8867-4";
    let lab = "category=laboratory";
    let all = format!("&patient={VERA}");
    // Those of a sensitive encounter are hidden (FH7.62), and forms with no
    // observation uuids are given them (FH7.63).
    assert_eq!(values(&app, &staff, &format!("{pulse}{all}")).await, [61]);
    assert_eq!(values(&app, &staff, &format!("{lab}{all}")).await, [91]);
    // Smoking belongs to no encounter.
    let packs = "code=401201003";
    assert_eq!(values(&app, &staff, &format!("{packs}{all}")).await, [7]);

    let actions = "&grant%5Bpatient-Observation%5D%5Bactions%5D%5B%5D=r\
                   &grant%5Bpatient-Observation%5D%5Bactions%5D%5B%5D=s";
    let category = |code: &str| {
        let value = format!("http://terminology.hl7.org/CodeSystem/observation-category|{code}");
        format!(
            "&grant%5Bpatient-Observation%5D%5Bcategories%5D%5B%5D={}",
            openemr_server::authorize::form_encode(&value)
        )
    };
    let scope = "openid launch/patient patient/Patient.rs patient/Observation.rs";
    let other = "&patient=9a0e0000-0000-4000-8000-0000000000bb";
    // Granted laboratory results only: those, and no vital sign.
    let grants = format!("{actions}{}", category("laboratory"));
    let (labs_client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let labs = tokens["access_token"].as_str().expect("token");
    assert!(
        tokens["scope"]
            .as_str()
            .expect("scope")
            .contains("Observation.rs?category="),
        "{tokens}"
    );
    assert_eq!(values(&app, labs, pulse).await, Vec::<i64>::new());
    assert_eq!(values(&app, labs, packs).await, Vec::<i64>::new());
    assert_eq!(values(&app, labs, lab).await, [91, 92]);
    assert_eq!(
        values(&app, labs, &format!("{lab}{other}")).await,
        Vec::<i64>::new()
    );
    forget_client(&pool, &labs_client).await;

    // Granted vital signs: the token's patient's only, sensitive ones too.
    let grants = format!("{actions}{}", category("vital-signs"));
    let (client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    assert_eq!(values(&app, vera, pulse).await, [61, 62]);
    assert_eq!(values(&app, vera, lab).await, Vec::<i64>::new());
    assert_eq!(values(&app, vera, packs).await, Vec::<i64>::new());
    // Granted social history, the token's patient's smoking and no other.
    let grants = format!("{actions}{}", category("social-history"));
    let (social_client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let social = tokens["access_token"].as_str().expect("token");
    assert_eq!(values(&app, social, packs).await, [7]);
    assert_eq!(
        values(&app, social, &format!("{packs}{other}")).await,
        Vec::<i64>::new()
    );
    forget_client(&pool, &social_client).await;
    assert_eq!(
        values(&app, vera, &format!("{pulse}{other}")).await,
        Vec::<i64>::new()
    );
    let theirs: uuid::Uuid = sqlx::query_scalar(
        "SELECT uuid FROM uuid_mapping WHERE target_uuid = '9a0e0000-0000-4000-8000-000000000071' \
           AND resource_path = 'category=vital-signs&code=8867-4'",
    )
    .fetch_one(&pool)
    .await
    .expect("mapped");
    let (status, body) = fhir_get(&app, vera, &format!("/Observation/{theirs}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    forget_client(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [READINGS_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const CLINICIANS: &str = "
DELETE FROM users WHERE id = 9476;
INSERT INTO users (id, uuid, username, active, npi, fname, lname, street, city, phone, phonew1, phonecell, email)
VALUES (9476, '9a0e0000-0000-4000-8000-000000000091', 'fh7_prac', 1, '9999999991', 'Pat', 'Synthetic',
  '1 Home Street', 'Synthetic City', '555-0101', '555-0102', '555-0103', 'home@example.org');";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_practitioners_show_patients_a_directory() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const PRACTITIONER: &str = "9a0e0000-0000-4000-8000-000000000091";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, CLINICIANS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Practitioner%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Practitioner%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Practitioner.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Name, NPI and work telephone; no home address, number or e-mail,
    // whether read or searched (FH7.75).
    let read = format!("/Practitioner/{PRACTITIONER}");
    let (status, body) = fhir_get(&app, vera, &read).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, searched) = fhir_get(&app, vera, "/Practitioner?family=synthetic&email=nobody").await;
    for seen in [&body, &searched["entry"][0]["resource"]] {
        assert_eq!(seen["name"][0]["family"], "Synthetic", "{seen}");
        assert_eq!(seen["identifier"][0]["value"], "9999999991");
        assert_eq!(
            seen["telecom"],
            serde_json::json!([{"system": "phone", "value": "555-0102", "use": "work"}])
        );
        assert!(seen.get("address").is_none(), "{seen}");
        let whole = seen.to_string();
        for private in [
            "Home Street",
            "Synthetic City",
            "555-0101",
            "555-0103",
            "home@",
        ] {
            assert!(!whole.contains(private), "{private}: {whole}");
        }
    }

    forget_client(&pool, &client).await;
    for sql in [
        VISITS_GONE,
        "DELETE FROM users WHERE id = 9476;",
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const HOMES: &str = "
UPDATE patient_data SET street = 'Own Home Street' WHERE id = 9470;
UPDATE patient_data SET street = 'Other Home Street' WHERE id = 9471;
DELETE FROM users WHERE id = 9476;
INSERT INTO users (id, uuid, username, active, street, phone)
VALUES (9476, '9a0e0000-0000-4000-8000-000000000091', 'fh7_home', 1, 'Staff Home Street', '555-0109');";

/// Every location a token is answered, as one text.
async fn places(app: &axum::Router, token: &str) -> String {
    let (status, body) = fhir_get(app, token, "/Location").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body.to_string()
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_locations_keep_homes_private() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, HOMES] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    // The staff user may see patients' demographics, not users' records.
    let (id, staff) = api_token(&live, "openid%20user%2FLocation.crus").await;
    let seen = places(&app, &staff).await;
    assert!(
        seen.contains("Own Home Street") && seen.contains("Other Home Street"),
        "{seen}"
    );
    assert!(
        !seen.contains("Staff Home Street") && !seen.contains("555-0109"),
        "{seen}"
    );

    // A patient's token has its own home and the facilities (FH7.84).
    let grants = "&grant%5Bpatient-Location%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Location%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Location.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    let seen = places(&app, vera).await;
    assert!(
        seen.contains("Own Home Street") && seen.contains("Synthetic Clinic"),
        "{seen}"
    );
    assert!(
        !seen.contains("Other Home Street") && !seen.contains("Staff Home"),
        "{seen}"
    );
    // Nor can it read one by its id.
    for (target, expected) in [
        (
            "9a0e0000-0000-4000-8000-0000000000bb",
            StatusCode::NOT_FOUND,
        ),
        (
            "9a0e0000-0000-4000-8000-000000000091",
            StatusCode::NOT_FOUND,
        ),
        ("9a0e0000-0000-4000-8000-0000000000ba", StatusCode::OK),
    ] {
        let location: uuid::Uuid = sqlx::query_scalar(
            "SELECT uuid FROM uuid_mapping WHERE target_uuid = $1::uuid AND resource = 'Location'",
        )
        .bind(target)
        .fetch_one(&pool)
        .await
        .expect("mapped");
        let (status, _) = fhir_get(&app, vera, &format!("/Location/{location}")).await;
        assert_eq!(status, expected, "{target}");
    }

    forget_client(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [
        VISITS_GONE,
        "DELETE FROM users WHERE id = 9476;",
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const OPERATIONS: &str = "
INSERT INTO lists (id, uuid, pid, type, title, activity) VALUES
  (9476, '9a0e0000-0000-4000-8000-000000000061', 9470, 'surgery', 'Synthetic open', 1),
  (9477, '9a0e0000-0000-4000-8000-000000000062', 9470, 'surgery', 'Synthetic secret', 1),
  (9478, '9a0e0000-0000-4000-8000-000000000063', 9471, 'surgery', 'Synthetic other', 1);
INSERT INTO issue_encounter (id, pid, list_id, encounter, resolved) VALUES
  (9477, 9470, 9477, 94702, 0);
INSERT INTO procedure_order (procedure_order_id, patient_id, encounter_id, activity) VALUES
  (9473, 9470, 94701, 1), (9474, 9470, 94702, 1), (9475, 9471, 94711, 1);
INSERT INTO procedure_order_code (procedure_order_id, procedure_order_seq, procedure_name, procedure_order_title) VALUES
  (9473, 1, 'Synthetic open', 'laboratory_test'), (9474, 1, 'Synthetic secret', 'laboratory_test'),
  (9475, 1, 'Synthetic other', 'laboratory_test');
INSERT INTO procedure_report (procedure_report_id, procedure_order_id, procedure_order_seq) VALUES
  (9473, 9473, 1), (9474, 9474, 1), (9475, 9475, 1);";

const REPORTS_GONE: &str = "
DELETE FROM procedure_report WHERE procedure_report_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order_code WHERE procedure_order_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order WHERE procedure_order_id BETWEEN 9470 AND 9479;";

/// The names of the procedures or reports a search finds.
async fn operations(app: &axum::Router, token: &str, search: &str) -> Vec<String> {
    let query = match search.strip_prefix("report") {
        Some(rest) => format!("/DiagnosticReport?category=LAB{rest}"),
        None => format!("/Procedure{search}"),
    };
    let (status, body) = fhir_get(app, token, &query).await;
    assert_eq!(status, StatusCode::OK, "{query}: {body}");
    let entries = body["entry"].as_array().cloned().unwrap_or_default();
    entries
        .iter()
        .map(|e| {
            e["resource"]["code"]["text"]
                .as_str()
                .unwrap_or("")
                .to_owned()
        })
        .collect()
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_procedures_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, REPORTS_GONE, VISITS, OPERATIONS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(
        &live,
        "openid%20user%2FProcedure.crus%20user%2FDiagnosticReport.crus",
    )
    .await;
    // A surgery of a sensitive encounter is hidden (FH7.87).
    let all = format!("?patient={VERA}");
    assert_eq!(operations(&app, &staff, &all).await, ["Synthetic open"]);
    let reports = format!("report&patient={VERA}");
    assert_eq!(operations(&app, &staff, &reports).await, ["Synthetic open"]);

    let grants = ["Procedure", "DiagnosticReport"]
        .map(|r| {
            format!(
                "&grant%5Bpatient-{r}%5D%5Bactions%5D%5B%5D=r\
                 &grant%5Bpatient-{r}%5D%5Bactions%5D%5B%5D=s"
            )
        })
        .concat();
    let scope = "openid launch/patient patient/Patient.rs patient/Procedure.rs \
                 patient/DiagnosticReport.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    assert_eq!(
        operations(&app, vera, "").await,
        ["Synthetic open", "Synthetic secret"]
    );
    let other = "?patient=9a0e0000-0000-4000-8000-0000000000bb";
    assert_eq!(operations(&app, vera, other).await, Vec::<String>::new());
    assert_eq!(
        operations(&app, vera, "report").await,
        ["Synthetic open", "Synthetic secret"]
    );
    let theirs = "report&patient=9a0e0000-0000-4000-8000-0000000000bb";
    assert_eq!(operations(&app, vera, theirs).await, Vec::<String>::new());
    let (status, _) = fhir_get(
        &app,
        vera,
        "/Procedure/9a0e0000-0000-4000-8000-000000000063",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's");

    forget_client(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, REPORTS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const CHART: &str = "
UPDATE form_encounter SET reason = 'Synthetic open' WHERE id = 9470;
UPDATE form_encounter SET reason = 'Synthetic secret' WHERE id = 9471;
INSERT INTO lists (id, uuid, pid, type, title, activity) VALUES
  (9473, '9a0e0000-0000-4000-8000-0000000000d4', 9470, 'dental', 'Synthetic open', 1),
  (9474, '9a0e0000-0000-4000-8000-0000000000d5', 9470, 'dental', 'Synthetic secret', 1),
  (9475, '9a0e0000-0000-4000-8000-0000000000d6', 9470, 'medication', 'Synthetic medicine', 1);
INSERT INTO issue_encounter (id, pid, list_id, encounter, resolved) VALUES
  (9474, 9470, 9474, 94702, 0), (9475, 9470, 9475, 94702, 0);
UPDATE procedure_order SET uuid = '9a0e0000-0000-4000-8000-0000000000e1' WHERE procedure_order_id = 9473;
UPDATE procedure_order SET uuid = '9a0e0000-0000-4000-8000-0000000000e2' WHERE procedure_order_id = 9474;
INSERT INTO form_soap (id, pid, activity, subjective) VALUES
  (9470, 9470, 1, 'Synthetic open'), (9471, 9470, 1, 'Synthetic secret');
INSERT INTO form_vitals (id, pid, activity, date, note) VALUES
  (9470, 9470, 1, '2025-01-02', 'Synthetic open'), (9471, 9470, 1, '2025-01-03', 'Synthetic secret');
INSERT INTO forms (id, date, pid, encounter, form_id, formdir, deleted) VALUES
  (9470, '2025-01-02', 9470, 94701, 9470, 'soap', 0),
  (9471, '2025-01-03', 9470, 94702, 9471, 'soap', 0),
  (9472, '2025-01-02', 9470, 94701, 9470, 'vitals', 0),
  (9473, '2025-01-03', 9470, 94702, 9471, 'vitals', 0);
INSERT INTO documents (id, foreign_id, encounter_id, name, url, deleted, revision) VALUES
  (9470, 9470, 94701, 'Synthetic open', 'file:///none/9470/a', 0, now()),
  (9471, 9470, 94702, 'Synthetic secret', 'file:///none/9470/b', 0, now());
INSERT INTO categories_to_documents (category_id, document_id)
  SELECT id, d FROM categories, (VALUES (9470), (9471)) v (d) WHERE name = 'Medical Record';";

const CHART_GONE: &str = "
DELETE FROM categories_to_documents WHERE document_id IN (9470, 9471);
DELETE FROM documents WHERE id IN (9470, 9471);
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;
DELETE FROM form_vitals WHERE id IN (9470, 9471);
DELETE FROM form_soap WHERE id IN (9470, 9471);";

/// The standard API's reads of a patient's chart, each with whether it
/// reads the open visit alone, the sensitive one alone, or both.
const CHART_READS: [(&str, &str); 20] = [
    ("both", "patient/{p}/encounter"),
    (
        "open",
        "patient/{p}/encounter/9a0e0000-0000-4000-8000-0000000000c1",
    ),
    (
        "secret",
        "patient/{p}/encounter/9a0e0000-0000-4000-8000-0000000000c2",
    ),
    ("open", "patient/9470/encounter/94701/soap_note"),
    ("secret", "patient/9470/encounter/94702/soap_note"),
    ("secret", "patient/9470/encounter/94702/soap_note/9471"),
    ("open", "patient/9470/encounter/94701/vital"),
    ("secret", "patient/9470/encounter/94702/vital"),
    // Compared as numbers, as PHP does.
    ("secret", "patient/9470/encounter/094702/vital/9471"),
    ("both", "medical_problem"),
    ("both", "patient/{p}/medical_problem"),
    (
        "secret",
        "medical_problem/9a0e0000-0000-4000-8000-0000000000d2",
    ),
    (
        "secret",
        "patient/{p}/medical_problem/9a0e0000-0000-4000-8000-0000000000d2",
    ),
    ("both", "patient/9470/surgery"),
    ("secret", "patient/9470/surgery/9477"),
    ("both", "patient/9470/dental_issue"),
    ("secret", "patient/9470/dental_issue/9474"),
    ("both", "procedure"),
    ("secret", "procedure/9a0e0000-0000-4000-8000-0000000000e2"),
    ("both", "patient/9470/document?path=/Medical_Record"),
];

/// Every standard API read shows a visit's records only to who may see the
/// visit (`AP6.138`).
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn the_standard_api_hides_sensitive_visits() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let gone = [CHART_GONE, PROBLEMS_GONE, REPORTS_GONE, VISITS_GONE];
    for sql in gone
        .into_iter()
        .chain([VISITS, PROBLEMS, OPERATIONS, CHART])
    {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, token) = api_token(&live, GOLDEN_STAFF_SCOPE).await;
    let read = async |path: &str| {
        let path = path.replace("{p}", "9a0e0000-0000-4000-8000-0000000000ba");
        let path = format!("/apis/default/api/{path}");
        let request = Request::builder()
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .expect("request");
        let response = app.clone().oneshot(request).await.expect("answer");
        (response.status(), text(response).await)
    };

    for marked in [true, false] {
        if !marked {
            // The same records, once their visit is not marked.
            sqlx::raw_sql("UPDATE form_encounter SET sensitivity = 'normal' WHERE id = 9471")
                .execute(&pool)
                .await
                .expect("unmark");
        }
        for (of, path) in CHART_READS {
            let (status, body) = read(path).await;
            let (open, secret) = (of != "secret", of != "open" && !marked);
            assert_eq!(body.contains("Synthetic open"), open, "{path}: {body}");
            assert_eq!(body.contains("Synthetic secret"), secret, "{path}: {body}");
            assert!(
                status == StatusCode::OK || !(open || secret),
                "{path}: {status}"
            );
        }
        // The file is not there: a document that may be seen is 400.
        let (open, _) = read("patient/9470/document/9470").await;
        assert_eq!(open, StatusCode::BAD_REQUEST);
        let (secret, _) = read("patient/9470/document/9471").await;
        let refused = if marked {
            StatusCode::FORBIDDEN
        } else {
            StatusCode::BAD_REQUEST
        };
        assert_eq!(secret, refused);
        // A medicine is shown whatever visit it is from.
        let (_, body) = read("patient/9470/medication").await;
        assert!(body.contains("Synthetic medicine"), "{body}");

        // Nor does a change answer with what a read hides.
        let path = "/apis/default/api/patient/9a0e0000-0000-4000-8000-0000000000ba/\
                    medical_problem/9a0e0000-0000-4000-8000-0000000000d2";
        let request = Request::builder()
            .method("PUT")
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .body(Body::from(r#"{"begdate": "2025-01-03"}"#))
            .expect("request");
        let (status, _, body) = send(&app, request).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body.to_string().contains("Synthetic secret"),
            !marked,
            "{body}"
        );
    }

    forget_client(&pool, &id).await;
    for sql in gone.into_iter().chain([LOGIN_CLEANUP]) {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const AIMS: &str = "
INSERT INTO form_care_plan (id, pid, encounter, activity, description, care_plan_type, plan_status) VALUES
  (9476, 9470, '94701', 1, 'Synthetic open', 'goal', 'active'),
  (9477, 9470, '94702', 1, 'Synthetic secret', 'goal', 'active'),
  (9478, 9471, '94711', 1, 'Synthetic other', 'goal', 'active');
INSERT INTO forms (id, date, pid, encounter, form_id, formdir, deleted) VALUES
  (9476, '2025-01-02', 9470, 94701, 9476, 'care_plan', 0),
  (9477, '2025-01-03', 9470, 94702, 9477, 'care_plan', 0),
  (9478, '2025-01-05', 9471, 94711, 9478, 'care_plan', 0);
INSERT INTO form_care_plan (id, pid, encounter, activity, description, care_plan_type, plan_status) VALUES
  (9473, 9470, '94701', 1, 'Synthetic open', 'plan_of_care', 'active'),
  (9474, 9470, '94702', 1, 'Synthetic secret', 'plan_of_care', 'active'),
  (9475, 9471, '94711', 1, 'Synthetic other', 'plan_of_care', 'active');
INSERT INTO forms (id, date, pid, encounter, form_id, formdir, deleted) VALUES
  (9473, '2025-01-02', 9470, 94701, 9473, 'care_plan', 0),
  (9474, '2025-01-03', 9470, 94702, 9474, 'care_plan', 0),
  (9475, '2025-01-05', 9471, 94711, 9475, 'care_plan', 0);";

const AIMS_GONE: &str = "
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;
DELETE FROM form_care_plan WHERE id BETWEEN 9470 AND 9479;";

/// The words of the goals or care plans a search finds.
async fn aims(app: &axum::Router, token: &str, search: &str) -> Vec<String> {
    let query = match search.strip_prefix("plan") {
        Some(rest) => format!("/CarePlan{rest}"),
        None => format!("/Goal{search}"),
    };
    let (status, body) = fhir_get(app, token, &query).await;
    assert_eq!(status, StatusCode::OK, "{query}: {body}");
    let entries = body["entry"].as_array().cloned().unwrap_or_default();
    entries
        .iter()
        .map(|e| {
            let description = &e["resource"]["description"];
            let text = description
                .as_str()
                .or_else(|| description["text"].as_str());
            text.unwrap_or("").to_owned()
        })
        .collect()
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_goals_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [AIMS_GONE, VISITS_GONE, VISITS, AIMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    // Staff need admin/super for goals (FH7.1), which holds every
    // sensitivity; without it they are refused.
    let (id, staff) = api_token(&live, "openid%20user%2FGoal.rs%20user%2FCarePlan.rs").await;
    // A physician reads care plans, but not those of a sensitive encounter.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let plans = format!("plan?patient={VERA}");
    assert_eq!(aims(&app, &staff, &plans).await, ["Synthetic open"]);
    let (status, _) = fhir_get(&app, &staff, &format!("/Goal?patient={VERA}")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let all = format!("?patient={VERA}");
    assert_eq!(
        aims(&app, &staff, &all).await,
        ["Synthetic secret", "Synthetic open"]
    );

    // Several ids find each form named, and a second `_id` holds too (FH7.97).
    let open = "9a0e0000-0000-4000-8000-0000000000c1-SK";
    let secret = "9a0e0000-0000-4000-8000-0000000000c2-SK";
    for (kind, first, second) in [("", 9476, 9477), ("plan", 9473, 9474)] {
        let both = format!("{kind}?_id={open}-{first},nope,{secret}-{second}");
        assert_eq!(
            aims(&app, &staff, &both).await,
            ["Synthetic secret", "Synthetic open"]
        );
        // The numbers of two forms are not each other's encounter's.
        let crossed = format!("{kind}?_id={open}-{second},{secret}-{first}");
        assert_eq!(
            aims(&app, &staff, &crossed).await,
            Vec::<String>::new(),
            "{crossed}"
        );
        let narrowed = format!("{both}&_id={open}-{first}");
        assert_eq!(aims(&app, &staff, &narrowed).await, ["Synthetic open"]);
    }

    let grants = ["Goal", "CarePlan"]
        .map(|r| {
            format!(
                "&grant%5Bpatient-{r}%5D%5Bactions%5D%5B%5D=r\
                 &grant%5Bpatient-{r}%5D%5Bactions%5D%5B%5D=s"
            )
        })
        .concat();
    let scope = "openid launch/patient patient/Patient.rs patient/Goal.rs patient/CarePlan.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    assert_eq!(
        aims(&app, vera, "").await,
        ["Synthetic secret", "Synthetic open"]
    );
    assert_eq!(
        aims(&app, vera, "plan").await,
        ["Synthetic secret", "Synthetic open"]
    );
    let theirs = "plan?patient=9a0e0000-0000-4000-8000-0000000000bb";
    assert_eq!(aims(&app, vera, theirs).await, Vec::<String>::new());
    let theirs = "/CarePlan/9a0e0000-0000-4000-8000-0000000000c4-SK-9475";
    let (status, _) = fhir_get(&app, vera, theirs).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's plan");
    let other = "9a0e0000-0000-4000-8000-0000000000c4-SK-9478";
    assert_eq!(
        aims(&app, vera, &format!("?_id={other}")).await,
        Vec::<String>::new()
    );
    let (status, _) = fhir_get(&app, vera, &format!("/Goal/{other}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's");
    let own = "/Goal/9a0e0000-0000-4000-8000-0000000000c1-SK-9476";
    let (status, body) = fhir_get(&app, vera, own).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    forget_client(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [AIMS_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_care_plan_lines_are_found_by_their_date() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    // One plan of two lines, dated apart.
    let lines = "
        INSERT INTO form_care_plan (id, pid, encounter, activity, description, care_plan_type,
            plan_status, date) VALUES
          (9479, 9470, '94701', 1, 'Synthetic early', 'plan_of_care', 'active', '2025-01-02'),
          (9479, 9470, '94701', 1, 'Synthetic later', 'plan_of_care', 'active', '2025-07-02');
        INSERT INTO forms (id, date, pid, encounter, form_id, formdir, deleted) VALUES
          (9479, '2025-01-02', 9470, 94701, 9479, 'care_plan', 0);";
    for sql in [AIMS_GONE, VISITS_GONE, VISITS, lines] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (id, staff) = api_token(&live, "openid%20user%2FCarePlan.rs").await;

    // Each line is compared, before the lines make the plan (FH7.313).
    let plans = |when: &str| format!("plan?patient={VERA}&_lastUpdated={when}");
    assert_eq!(
        aims(&app, &staff, &plans("ge2025")).await,
        ["Synthetic early\nSynthetic later"]
    );
    assert_eq!(
        aims(&app, &staff, &plans("2025-07")).await,
        ["Synthetic later"]
    );
    assert_eq!(
        aims(&app, &staff, &plans("lt2025-07")).await,
        ["Synthetic early"]
    );
    assert_eq!(
        aims(&app, &staff, &plans("2026")).await,
        Vec::<String>::new()
    );

    forget_client(&pool, &id).await;
    for sql in [AIMS_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const TEAMS: &str = "
DELETE FROM care_team_member WHERE care_team_id BETWEEN 9470 AND 9479;
DELETE FROM care_teams WHERE id BETWEEN 9470 AND 9479;
INSERT INTO care_teams (id, uuid, pid, team_name) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000051', 9470, 'Synthetic own'),
  (9471, '9a0e0000-0000-4000-8000-000000000052', 9471, 'Synthetic other');
INSERT INTO care_team_member (id, care_team_id, user_id, role, status) VALUES
  (9470, 9470, 9450, 'physician', 'active'),
  (9471, 9470, 9450, 'nurse', 'inactive'),
  (9472, 9470, 9450, 'nurse', 'entered-in-error');";

const TEAMS_GONE: &str = "
DELETE FROM care_team_member WHERE care_team_id BETWEEN 9470 AND 9479;
DELETE FROM care_teams WHERE id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_care_teams_list_who_is_on_them() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OTHER: &str = "9a0e0000-0000-4000-8000-000000000052";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, TEAMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-CareTeam%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-CareTeam%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/CareTeam.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's team, and only those still on it (FH7.107).
    let (status, body) = fhir_get(&app, vera, "/CareTeam").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ["9a0e0000-0000-4000-8000-000000000051"]);
    let members = body["entry"][0]["resource"]["participant"]
        .as_array()
        .expect("participants");
    assert_eq!(members.len(), 1, "{body}");
    assert_eq!(members[0]["role"][0]["coding"][0]["code"], "158965000");
    let (status, _) = fhir_get(&app, vera, &format!("/CareTeam/{OTHER}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's");

    forget_client(&pool, &client).await;
    for sql in [TEAMS_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const KIN: &str = "
DELETE FROM contact_telecom WHERE contact_id BETWEEN 9470 AND 9479;
DELETE FROM contact_relation WHERE contact_id BETWEEN 9470 AND 9479;
DELETE FROM contact WHERE id BETWEEN 9470 AND 9479;
DELETE FROM person WHERE id BETWEEN 9470 AND 9479;
INSERT INTO person (id, uuid, first_name, last_name, ssn) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000061', 'Synthetic', 'Own', '000-00-0000'),
  (9471, '9a0e0000-0000-4000-8000-000000000062', 'Synthetic', 'Other', NULL),
  (9472, '9a0e0000-0000-4000-8000-000000000063', 'Synthetic', 'Shared', NULL);
INSERT INTO contact (id, foreign_table_name, foreign_id) VALUES
  (9470, 'patient_data', 9470), (9471, 'patient_data', 9471), (9472, 'person', 9470);
INSERT INTO contact_relation (id, contact_id, target_table, target_id, active, relationship, end_date) VALUES
  (9470, 9470, 'person', 9470, 1, 'MTH', '2020-01-01'),
  (9471, 9471, 'person', 9471, 1, 'BRO', NULL),
  (9472, 9471, 'person', 9472, 1, 'SIS', NULL),
  (9473, 9470, 'person', 9472, 1, 'FRND', NULL);
INSERT INTO contact_telecom (contact_id, value, status) VALUES
  (9472, '555-0001', 'A'), (9472, '555-0002', 'I');";

const KIN_GONE: &str = "
DELETE FROM contact_telecom WHERE contact_id BETWEEN 9470 AND 9479;
DELETE FROM contact_relation WHERE contact_id BETWEEN 9470 AND 9479;
DELETE FROM contact WHERE id BETWEEN 9470 AND 9479;
DELETE FROM person WHERE id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_related_persons_are_ones_own() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-000000000061";
    const OTHER: &str = "9a0e0000-0000-4000-8000-000000000062";
    const SHARED: &str = "9a0e0000-0000-4000-8000-000000000063";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, KIN] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-RelatedPerson%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-RelatedPerson%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/RelatedPerson.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's relations (FH7.109); a shared person is
    // related as to this patient.
    let (status, body) = fhir_get(&app, vera, "/RelatedPerson").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), [OWN, SHARED]);
    let own = &body["entry"][0]["resource"];
    let shared = &body["entry"][1]["resource"];
    assert_eq!(own["active"], false, "ended: {body}");
    assert_eq!(shared["relationship"][0]["coding"][0]["code"], "FRND");
    assert_eq!(
        shared["patient"]["reference"],
        format!("Patient/{VERA}"),
        "{body}"
    );
    // The inactive telephone and the social security number are not sent.
    let text = body.to_string();
    assert!(!text.contains("555-0002"), "{text}");
    assert!(!text.contains("000-00-0000"), "{text}");
    let (status, _) = fhir_get(&app, vera, &format!("/RelatedPerson/{OTHER}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's");

    forget_client(&pool, &client).await;
    for sql in [KIN_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const DEVICES: &str = "
DELETE FROM lists WHERE id BETWEEN 9470 AND 9479;
INSERT INTO lists (id, uuid, pid, type, title, enddate, activity, verification) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000071', 9470, 'medical_device', 'Synthetic in place', NULL, 1, ''),
  (9471, '9a0e0000-0000-4000-8000-000000000072', 9470, 'medical_device', 'Synthetic removed', '2020-01-01', 1, ''),
  (9472, '9a0e0000-0000-4000-8000-000000000073', 9470, 'medical_device', 'Synthetic mistake', NULL, 1, 'entered-in-error'),
  (9473, '9a0e0000-0000-4000-8000-000000000074', 9471, 'medical_device', 'Synthetic other', NULL, 1, '');";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_devices_say_what_and_whether() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OTHER: &str = "9a0e0000-0000-4000-8000-000000000074";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, DEVICES] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Device%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Device%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Device.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's, each saying whether it is still there
    // (FH7.114, FH7.116).
    let (status, body) = fhir_get(&app, vera, "/Device").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let said: Vec<(&str, &str)> = body["entry"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| {
            let resource = &e["resource"];
            (
                resource["deviceName"][0]["name"].as_str().expect("name"),
                resource["status"].as_str().expect("status"),
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            ("Synthetic in place", "active"),
            ("Synthetic removed", "inactive"),
            ("Synthetic mistake", "entered-in-error"),
        ]
    );
    let (status, _) = fhir_get(&app, vera, &format!("/Device/{OTHER}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's");

    forget_client(&pool, &client).await;
    for sql in [
        "DELETE FROM lists WHERE id BETWEEN 9470 AND 9479",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const SAMPLES: &str = "
DELETE FROM procedure_specimen WHERE procedure_specimen_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order WHERE procedure_order_id BETWEEN 9470 AND 9479;
INSERT INTO procedure_order (procedure_order_id, patient_id, activity) VALUES
  (9470, 9470, 1), (9471, 9470, 0), (9472, 9471, 1);
INSERT INTO procedure_specimen (procedure_specimen_id, uuid, procedure_order_id, procedure_order_seq, deleted) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000081', 9470, 1, 0),
  (9471, '9a0e0000-0000-4000-8000-000000000082', 9470, 1, 1),
  (9472, '9a0e0000-0000-4000-8000-000000000083', 9471, 1, 0),
  (9473, '9a0e0000-0000-4000-8000-000000000084', 9472, 1, 0);";

const SAMPLES_GONE: &str = "
DELETE FROM procedure_specimen WHERE procedure_specimen_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order WHERE procedure_order_id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_specimens_are_ones_own() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, SAMPLES] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Specimen%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Specimen%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Specimen.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's, and neither a deleted one nor one of a
    // deleted order (FH7.118, FH7.120).
    let (status, body) = fhir_get(&app, vera, "/Specimen").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ["9a0e0000-0000-4000-8000-000000000081"]);
    for hidden in ["82", "83", "84"] {
        let path = format!("/Specimen/9a0e0000-0000-4000-8000-0000000000{hidden}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }

    forget_client(&pool, &client).await;
    for sql in [SAMPLES_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const ORDERED: &str = "
DELETE FROM procedure_order_code WHERE procedure_order_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order WHERE procedure_order_id BETWEEN 9470 AND 9479;
INSERT INTO procedure_order (procedure_order_id, uuid, patient_id, encounter_id, activity) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000091', 9470, 0, 1),
  (9471, '9a0e0000-0000-4000-8000-000000000092', 9470, 0, 0),
  (9472, '9a0e0000-0000-4000-8000-000000000093', 9471, 0, 1);
INSERT INTO procedure_order_code (procedure_order_id, procedure_order_seq, procedure_name) VALUES
  (9470, 1, 'Synthetic first test'), (9470, 2, 'Synthetic second test');";

const ORDERED_GONE: &str = "
DELETE FROM procedure_order_code WHERE procedure_order_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order WHERE procedure_order_id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_service_requests_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-000000000091";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, ORDERED] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-ServiceRequest%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-ServiceRequest%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/ServiceRequest.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's, not a deleted one, and every test of the
    // order (FH7.122, FH7.124).
    let (status, body) = fhir_get(&app, vera, "/ServiceRequest").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), [OWN]);
    let own = &body["entry"][0]["resource"];
    assert_eq!(own["code"]["text"], "Synthetic first test", "{body}");
    assert_eq!(own["orderDetail"][0]["text"], "Synthetic second test");
    assert!(own.get("authoredOn").is_none(), "no date: {body}");
    for hidden in ["92", "93"] {
        let path = format!("/ServiceRequest/9a0e0000-0000-4000-8000-0000000000{hidden}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }

    // A sensitive encounter hides its order from staff who may not see it.
    sqlx::raw_sql(
        "UPDATE procedure_order SET encounter_id = 94702 WHERE procedure_order_id = 9470",
    )
    .execute(&pool)
    .await
    .expect("sensitive");
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FServiceRequest.crus").await;
    let (status, body) = fhir_get(&app, &staff, &format!("/ServiceRequest/{OWN}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    forget_staff(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [ORDERED_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const REFERRED: &str = "
DELETE FROM task WHERE id BETWEEN 9470 AND 9479;
DELETE FROM lbt_data WHERE form_id BETWEEN 9470 AND 9479;
DELETE FROM transactions WHERE id BETWEEN 9470 AND 9479;
UPDATE users SET uuid = '9a0e0000-0000-4000-8000-0000000000a9' WHERE id = 9450;
INSERT INTO transactions (id, uuid, title, pid) VALUES
  (9470, '9a0e0000-0000-4000-8000-0000000000e1', 'LBTref', 9470),
  (9471, '9a0e0000-0000-4000-8000-0000000000e2', 'LBTref', 9470),
  (9472, '9a0e0000-0000-4000-8000-0000000000e3', 'LBTref', 9470),
  (9473, '9a0e0000-0000-4000-8000-0000000000e4', 'LBTref', 9471),
  (9474, '9a0e0000-0000-4000-8000-0000000000e5', 'LBTptreq', 9470);
INSERT INTO lbt_data (form_id, field_id, field_value) VALUES
  (9470, 'refer_to', '9450'), (9471, 'refer_to', '9450'), (9472, 'refer_to', '9450'),
  (9470, 'refer_date', 'soon'), (9470, 'refer_related_code', 'Synthetic words');
INSERT INTO task (id, status, status_reason, code, focus_type, focus_uuid, owner_uuid) VALUES
  (9470, 'rejected', NULL, 'fulfill', 'ServiceRequest', '9a0e0000-0000-4000-8000-0000000000e1',
   '9a0e0000-0000-4000-8000-0000000000a9'),
  (9471, 'cancelled', 'The referral was deleted.', 'fulfill', 'ServiceRequest',
   '9a0e0000-0000-4000-8000-0000000000e2', '9a0e0000-0000-4000-8000-0000000000a9'),
  (9472, 'completed', NULL, 'fulfill', 'ServiceRequest', '9a0e0000-0000-4000-8000-0000000000e3',
   '9a0e0000-0000-4000-8000-0000000000a9');";

const REFERRED_GONE: &str = "
DELETE FROM task WHERE id BETWEEN 9470 AND 9479;
DELETE FROM lbt_data WHERE form_id BETWEEN 9470 AND 9479;
DELETE FROM transactions WHERE id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_referrals_say_what_became_of_them() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, REFERRED] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-ServiceRequest%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-ServiceRequest%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/ServiceRequest.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's referrals, and no other transaction
    // (FH7.122, FH7.126). A rejected one is not active (FH7.127); a task that
    // OpenEMR set aside does not count.
    let (status, body) = fhir_get(&app, vera, "/ServiceRequest").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let said: Vec<&str> = body["entry"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| e["resource"]["status"].as_str().expect("status"))
        .collect();
    assert_eq!(said, ["revoked", "active", "completed"], "{body}");
    let first = &body["entry"][0]["resource"];
    assert_eq!(first["code"]["text"], "Synthetic words", "{body}");
    assert!(first.get("authoredOn").is_none(), "no date: {body}");
    let other = "/ServiceRequest/9a0e0000-0000-4000-8000-0000000000e4";
    let (status, _) = fhir_get(&app, vera, other).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's");

    forget_client(&pool, &client).await;
    for sql in [REFERRED_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const NOTED: &str = "
DELETE FROM form_clinical_notes WHERE id BETWEEN 9470 AND 9479;
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;
INSERT INTO form_clinical_notes (id, uuid, form_id, pid, activity, description, clinical_notes_category) VALUES
  (9470, '9a0e0000-0000-4000-8000-0000000001a1', 9470, 9470, 1, 'Synthetic own', 'radiology'),
  (9471, '9a0e0000-0000-4000-8000-0000000001a2', 9471, 9470, 1, 'Synthetic deleted', 'radiology'),
  (9472, '9a0e0000-0000-4000-8000-0000000001a3', 9472, 9470, 0, 'Synthetic inactive', 'radiology'),
  (9473, '9a0e0000-0000-4000-8000-0000000001a4', 9473, 9470, 1, 'Synthetic secret', 'radiology'),
  (9474, '9a0e0000-0000-4000-8000-0000000001a5', 9474, 9471, 1, 'Synthetic other', 'radiology');
INSERT INTO forms (id, form_id, pid, encounter, deleted, formdir) VALUES
  (9470, 9470, 9470, 94701, 0, 'clinical_notes'),
  (9471, 9471, 9470, 94701, 1, 'clinical_notes'),
  (9472, 9472, 9470, 94701, 0, 'clinical_notes'),
  (9473, 9473, 9470, 94702, 0, 'clinical_notes'),
  (9474, 9474, 9471, 94711, 0, 'clinical_notes');";

const NOTED_GONE: &str = "
DELETE FROM form_clinical_notes WHERE id BETWEEN 9470 AND 9479;
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_note_reports_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-0000000001a1";
    const SECRET: &str = "9a0e0000-0000-4000-8000-0000000001a4";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, NOTED] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-DiagnosticReport%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-DiagnosticReport%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/DiagnosticReport.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // The token's patient's notes, not a deleted or inactive one (FH7.130).
    let (status, body) = fhir_get(&app, vera, "/DiagnosticReport?category=LP29684-5").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), [OWN, SECRET]);
    for hidden in ["a2", "a3", "a5"] {
        let path = format!("/DiagnosticReport/9a0e0000-0000-4000-8000-0000000001{hidden}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }
    let (status, _) = fhir_get(&app, vera, "/DiagnosticReport?category=nonsense").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);

    // A sensitive encounter hides its note from staff who may not see it.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FDiagnosticReport.crus").await;
    let search = format!("/DiagnosticReport?category=LP29684-5&patient={VERA}");
    let (status, body) = fhir_get(&app, &staff, &search).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), [OWN]);

    forget_staff(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [NOTED_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_note_documents_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    // The same notes, with no category or one without a code.
    let uncategorised = "UPDATE form_clinical_notes SET clinical_notes_category = \
        CASE id WHEN 9470 THEN 'synthetic_uncoded' ELSE '' END WHERE id BETWEEN 9470 AND 9479";
    for sql in [VISITS_GONE, VISITS, NOTED, uncategorised] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-DocumentReference%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-DocumentReference%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/DocumentReference.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // The token's patient's notes, not a deleted or inactive one (FH7.134).
    let (status, body) = fhir_get(&app, vera, "/DocumentReference?category=clinical-note").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        bundled(&body),
        [
            "9a0e0000-0000-4000-8000-0000000001a4",
            "9a0e0000-0000-4000-8000-0000000001a1"
        ]
    );
    for hidden in ["a2", "a3", "a5"] {
        let path = format!("/DocumentReference/9a0e0000-0000-4000-8000-0000000001{hidden}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }
    // A category not built is refused rather than answered in part.
    let (status, _) = fhir_get(&app, vera, "/DocumentReference?category=advance-directive").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);

    forget_client(&pool, &client).await;
    for sql in [NOTED_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const FILED: &str = "
DELETE FROM categories_to_documents WHERE document_id BETWEEN 9470 AND 9479;
DELETE FROM documents WHERE id BETWEEN 9470 AND 9479;
DELETE FROM categories WHERE id = 9470;
INSERT INTO categories (id, name, parent, lft, rght, aco_spec) VALUES
  (9470, 'Synthetic guarded', 1, 9470, 9471, 'admin|super');
INSERT INTO documents (id, uuid, type, url, path_depth, foreign_id, name, mimetype, deleted, date_expires, revision, owner)
SELECT n, ('9a0e0000-0000-4000-8000-0000000002' || lpad((n - 9469)::text, 2, '0'))::uuid, 'file_url',
  'file:///synthetic/documents/9470/file-' || n, 1,
  CASE n WHEN 9475 THEN 9471 ELSE 9470 END, 'synthetic.txt', 'text/plain',
  CASE n WHEN 9472 THEN 1 ELSE 0 END,
  CASE n WHEN 9473 THEN TIMESTAMP '2020-01-01' END, CURRENT_TIMESTAMP, 1
FROM generate_series(9470, 9475) AS n;
INSERT INTO categories_to_documents (category_id, document_id) VALUES (9470, 9471);";

const FILED_GONE: &str = "
DELETE FROM categories_to_documents WHERE document_id BETWEEN 9470 AND 9479;
DELETE FROM documents WHERE id BETWEEN 9470 AND 9479;
DELETE FROM categories WHERE id = 9470;
DELETE FROM gacl_aco_map WHERE section_value = 'admin' AND value = 'users' AND acl_id IN
  (SELECT acl_id FROM gacl_aro_groups_map WHERE group_id = 12);";

/// The status and body of a file's download.
async fn downloaded(app: &axum::Router, token: &str, number: u8) -> (StatusCode, Vec<u8>) {
    use tower::ServiceExt as _;
    let uri = format!("/apis/default/fhir/Binary/9a0e0000-0000-4000-8000-0000000002{number:02}");
    let request = axum::http::Request::get(uri)
        .header("authorization", format!("Bearer {token}"))
        .body(axum::body::Body::empty())
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("body");
    (status, body.to_vec())
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_filed_documents_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    // The verifier's NPI, before any token names them.
    let verifier = "UPDATE users SET npi = '1000000001' WHERE id = 9450";
    for sql in [FILED_GONE, VISITS_GONE, VISITS, FILED, verifier] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    // Every file but one is there.
    let folder = live.site.path().join("documents/9470");
    std::fs::create_dir_all(&folder).expect("folder");
    for number in [9470, 9471, 9472, 9473, 9475] {
        std::fs::write(folder.join(format!("file-{number}")), "Synthetic").expect("file");
    }
    let grants = "&grant%5Bpatient-DocumentReference%5D%5Bactions%5D%5B%5D=s\
                  &grant%5Bpatient-Binary%5D%5Bactions%5D%5B%5D=r";
    let scope = "openid launch/patient patient/Patient.rs patient/DocumentReference.s \
                 patient/Binary.r";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // The token's patient's, not a deleted or expired one (FH7.136).
    let (status, body) = fhir_get(&app, vera, "/DocumentReference").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let own = ["01", "02", "05"].map(|n| format!("9a0e0000-0000-4000-8000-0000000002{n}"));
    assert_eq!(bundled(&body), own);
    assert_eq!(
        downloaded(&app, vera, 1).await,
        (StatusCode::OK, b"Synthetic".to_vec())
    );
    // Deleted, expired, unreadable and another's give nothing (FH7.138).
    for number in [3, 4, 5, 6] {
        let (status, body) = downloaded(&app, vera, number).await;
        assert_eq!((status, body.len()), (StatusCode::NOT_FOUND, 0), "{number}");
    }

    // A verification counts only for a directive unchanged since (FH7.141).
    let directives = "
        INSERT INTO categories_to_documents (category_id, document_id) VALUES (9, 9470), (7, 9474);
        UPDATE documents SET date = '2020-01-01', revision = '2020-01-01' WHERE id = 9470;
        UPDATE documents SET date = '2022-01-01' WHERE id = 9474;
        UPDATE patient_data SET ad_reviewed = '2021-01-01', advance_directive_user_authenticator = 9450
          WHERE pid = 9470;";
    sqlx::raw_sql(directives)
        .execute(&pool)
        .await
        .expect("directives");
    let (status, body) = fhir_get(&app, vera, "/DocumentReference?category=42348-3").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let attested: Vec<(&str, bool)> = body["entry"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| {
            let resource = &e["resource"];
            let kind = resource["type"]["coding"][0]["code"]
                .as_str()
                .expect("kind");
            (kind, resource.get("authenticator").is_some())
        })
        .collect();
    assert_eq!(attested, [("84095-9", false), ("86533-7", true)], "{body}");

    // Staff need the access of the category a file is filed in.
    for sql in [
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)",
        "INSERT INTO gacl_aco_map (acl_id, section_value, value) \
           SELECT acl_id, 'admin', 'users' FROM gacl_aro_groups_map WHERE group_id = 12 \
           ORDER BY acl_id LIMIT 1",
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("physician");
    }
    let (id, staff) = api_token(&live, "openid%20user%2FBinary.r").await;
    assert_eq!(downloaded(&app, &staff, 1).await.0, StatusCode::OK);
    let (status, body) = downloaded(&app, &staff, 2).await;
    assert_eq!((status, body.len()), (StatusCode::UNAUTHORIZED, 0));

    // That they are on file is observed of this patient alone (FH7.153); the
    // do not resuscitate order is among them (FH7.154).
    let (watcher, observer) = api_token(&live, "openid%20user%2FObservation.crus").await;
    let search = format!("/Observation?category=observation-adi-documentation&patient={VERA}");
    let (status, body) = fhir_get(&app, &observer, &search).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut codes: Vec<&str> = body["entry"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| {
            e["resource"]["code"]["coding"][0]["code"]
                .as_str()
                .expect("code")
        })
        .collect();
    codes.sort_unstable();
    assert_eq!(codes, ["75320-2", "78823-2"], "{body}");
    forget_staff(&pool, &watcher).await;

    forget_staff(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [FILED_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const ENTERED: &str = "
DELETE FROM form_observation WHERE id BETWEEN 9470 AND 9479;
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;
INSERT INTO form_observation (id, uuid, form_id, pid, activity, code, ob_type, ob_value) VALUES
  (9470, '9a0e0000-0000-4000-8000-0000000003a1', 9470, 9470, 1, '8716-3', 'laboratory', 'own'),
  (9471, '9a0e0000-0000-4000-8000-0000000003a2', 9471, 9470, 1, '8716-3', 'laboratory', 'deleted form'),
  (9472, '9a0e0000-0000-4000-8000-0000000003a3', 9470, 9470, 0, '8716-3', 'laboratory', 'inactive'),
  (9473, '9a0e0000-0000-4000-8000-0000000003a4', 9473, 9471, 1, '8716-3', 'laboratory', 'other'),
  (9474, '9a0e0000-0000-4000-8000-0000000003a5', 9470, 9470, 1, '8716-3', 'exam', 'out of scope');
INSERT INTO forms (id, form_id, pid, deleted, formdir) VALUES
  (9470, 9470, 9470, 0, 'observation'),
  (9471, 9471, 9470, 1, 'observation'),
  (9473, 9473, 9471, 0, 'observation');";

const ENTERED_GONE: &str = "
DELETE FROM form_history_sdoh WHERE id BETWEEN 9470 AND 9479;
DELETE FROM employer_data WHERE id BETWEEN 9470 AND 9479;
DELETE FROM patient_treatment_intervention_preferences WHERE id BETWEEN 9470 AND 9479;
DELETE FROM form_observation WHERE id BETWEEN 9470 AND 9479;
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_observation_entries_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-0000000003a1";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, ENTERED] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let lab =
        form_encode_test("http://terminology.hl7.org/CodeSystem/observation-category|laboratory");
    let grants = format!(
        "&grant%5Bpatient-Observation%5D%5Bactions%5D%5B%5D=r\
         &grant%5Bpatient-Observation%5D%5Bactions%5D%5B%5D=s\
         &grant%5Bpatient-Observation%5D%5Bcategories%5D%5B%5D={lab}"
    );
    let scope = "openid launch/patient patient/Patient.rs patient/Observation.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // The token's patient's, not inactive or of a deleted form (FH7.142), and
    // nothing outside the category its scope is limited to (FH7.43).
    let (status, body) = fhir_get(&app, vera, "/Observation?category=laboratory").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), [OWN]);
    let (status, _) = fhir_get(&app, vera, &format!("/Observation/{OWN}")).await;
    assert_eq!(status, StatusCode::OK, "read by id");
    for hidden in ["a2", "a3", "a4", "a5"] {
        let path = format!("/Observation/9a0e0000-0000-4000-8000-0000000003{hidden}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }
    let (_, body) = fhir_get(&app, vera, "/Observation?category=exam").await;
    assert_eq!(bundled(&body), Vec::<&str>::new(), "out of scope: {body}");
    let (status, _) = fhir_get(&app, vera, "/Observation?category=sdoh").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    // Nor a preference, which the scope's category does not take in (FH7.145).
    let wishes = "
        DELETE FROM patient_treatment_intervention_preferences WHERE id BETWEEN 9470 AND 9479;
        INSERT INTO patient_treatment_intervention_preferences
          (id, uuid, patient_id, observation_code, value_type, value_boolean) VALUES
          (9470, '9a0e0000-0000-4000-8000-0000000003b1', 9470, '81329-5', 'boolean', 0),
          (9471, '9a0e0000-0000-4000-8000-0000000003b2', 9471, '81329-5', 'boolean', 1);";
    sqlx::raw_sql(wishes).execute(&pool).await.expect("wishes");
    let (status, _) = fhir_get(
        &app,
        vera,
        "/Observation/9a0e0000-0000-4000-8000-0000000003b1",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "out of scope");
    let (id, staff) = api_token(&live, "openid%20user%2FObservation.crus").await;
    let search = format!("/Observation?category=treatment-intervention-preference&patient={VERA}");
    let (status, body) = fhir_get(&app, &staff, &search).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ["9a0e0000-0000-4000-8000-0000000003b1"]);
    assert_eq!(
        body["entry"][0]["resource"]["valueBoolean"], false,
        "{body}"
    );
    // Work and orientation are social history: another patient's are not
    // reached, nor either by a scope limited to laboratory (FH7.148).
    let private = "
        UPDATE patient_data SET sexual_orientation = '20430005' WHERE pid IN (9470, 9471);
        DELETE FROM employer_data WHERE id BETWEEN 9470 AND 9479;
        INSERT INTO employer_data (id, uuid, pid, occupation) VALUES
          (9470, '9a0e0000-0000-4000-8000-0000000003c1', 9470, 'synthetic'),
          (9471, '9a0e0000-0000-4000-8000-0000000003c2', 9471, 'synthetic');";
    sqlx::raw_sql(private)
        .execute(&pool)
        .await
        .expect("private");
    let (_, body) = fhir_get(&app, vera, "/Observation?code=11341-5,76690-7").await;
    assert_eq!(bundled(&body), Vec::<&str>::new(), "out of scope: {body}");
    let search = format!("/Observation?code=11341-5&patient={VERA}");
    let (_, body) = fhir_get(&app, &staff, &search).await;
    assert_eq!(bundled(&body), ["9a0e0000-0000-4000-8000-0000000003c1"]);
    let search = format!("/Observation?code=76690-7&patient={VERA}");
    let (_, body) = fhir_get(&app, &staff, &search).await;
    assert_eq!(bundled(&body).len(), 1, "{body}");
    // Pregnancy, too: only this patient's (FH7.151).
    let screened = "
        DELETE FROM form_history_sdoh WHERE id BETWEEN 9470 AND 9479;
        INSERT INTO form_history_sdoh (id, uuid, pid, pregnancy_status) VALUES
          (9470, '9a0e0000-0000-4000-8000-0000000003d1', 9470, 'pregnant'),
          (9471, '9a0e0000-0000-4000-8000-0000000003d2', 9471, 'pregnant');";
    sqlx::raw_sql(screened)
        .execute(&pool)
        .await
        .expect("screened");
    let (_, body) = fhir_get(&app, vera, "/Observation?code=82810-3").await;
    assert_eq!(bundled(&body), Vec::<&str>::new(), "out of scope: {body}");
    let search = format!("/Observation?code=82810-3&patient={VERA}");
    let (_, body) = fhir_get(&app, &staff, &search).await;
    assert_eq!(bundled(&body).len(), 1, "{body}");
    found_by_id(&app, &staff, VERA).await;
    forget_staff(&pool, &id).await;

    forget_client(&pool, &client).await;
    for sql in [ENTERED_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

/// Each social history observation of `patient` is found by its id alone, and
/// only it (`FH7.61`).
async fn found_by_id(app: &axum::Router, token: &str, patient: &str) {
    for code in ["11341-5", "76690-7", "82810-3"] {
        let search = format!("/Observation?code={code}&patient={patient}");
        let (_, body) = fhir_get(app, token, &search).await;
        let id = bundled(&body)[0].to_owned();
        let (_, body) = fhir_get(app, token, &format!("/Observation?_id={id}")).await;
        assert_eq!(bundled(&body), [id.as_str()], "{code}: {body}");
    }
}

const PRESSURES: &str = "
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;
DELETE FROM form_vitals WHERE id BETWEEN 9470 AND 9479;
INSERT INTO form_vitals (id, pid, date, bps, bpd) VALUES
  (9470, 9470, LOCALTIMESTAMP - interval '1 hour', '120', '80'),
  (9471, 9470, LOCALTIMESTAMP - interval '2 hours', '130', '90'),
  (9472, 9470, LOCALTIMESTAMP - interval '3 hours', '200', '150'),
  (9473, 9470, LOCALTIMESTAMP - interval '4 hours', '0', '0'),
  (9474, 9471, LOCALTIMESTAMP - interval '1 hour', '180', '110');
INSERT INTO forms (id, form_id, pid, encounter, deleted, formdir) VALUES
  (9470, 9470, 9470, 94701, 0, 'vitals'),
  (9471, 9471, 9470, 94701, 0, 'vitals'),
  (9472, 9472, 9470, 94701, 1, 'vitals'),
  (9473, 9473, 9470, 94701, 0, 'vitals'),
  (9474, 9474, 9471, 94711, 0, 'vitals');";

const PRESSURES_GONE: &str = "
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;
DELETE FROM form_vitals WHERE id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_average_pressures_are_of_real_readings() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PRESSURES_GONE, VISITS_GONE, VISITS, PRESSURES] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FObservation.crus").await;

    // The last five, the last three days' and the encounter's, of the two
    // real readings of this patient alone (FH7.155, FH7.157).
    let search = format!("/Observation?code=96607-7&patient={VERA}");
    let (status, body) = fhir_get(&app, &staff, &search).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let entries = body["entry"].as_array().expect("entries");
    assert_eq!(entries.len(), 3, "{body}");
    for entry in entries {
        let resource = &entry["resource"];
        assert_eq!(resource["component"][0]["valueQuantity"]["value"], 125.0);
        assert_eq!(resource["component"][1]["valueQuantity"]["value"], 85.0);
        assert_eq!(resource["derivedFrom"].as_array().map(Vec::len), Some(2));
    }
    // Each is read again by the id it was given.
    for one in bundled(&body) {
        let (status, read) = fhir_get(&app, &staff, &format!("/Observation/{one}")).await;
        assert_eq!(status, StatusCode::OK, "{read}");
        assert_eq!(read["component"][0]["valueQuantity"]["value"], 125.0);
    }
    // A sensitive encounter's readings are not averaged for one who may not
    // see them.
    let hide = "UPDATE forms SET encounter = 94702 WHERE id = 9471";
    sqlx::raw_sql(hide).execute(&pool).await.expect("sensitive");
    let (_, body) = fhir_get(&app, &staff, &search).await;
    let systolic: Vec<f64> = body["entry"]
        .as_array()
        .expect("entries")
        .iter()
        .filter_map(|e| e["resource"]["component"][0]["valueQuantity"]["value"].as_f64())
        .collect();
    assert_eq!(systolic, [120.0, 120.0, 120.0], "{body}");

    forget_staff(&pool, &id).await;
    for sql in [PRESSURES_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const POLICIES: &str = "
DELETE FROM insurance_data WHERE id BETWEEN 9470 AND 9479;
DELETE FROM insurance_companies WHERE id = 9470;
INSERT INTO insurance_companies (id, name) VALUES (9470, 'Synthetic Insurer');
INSERT INTO insurance_data (id, uuid, pid, provider, type, date_end, subscriber_ss) VALUES
  (9470, '9a0e0000-0000-4000-8000-0000000004a1', 9470, '9470', 'primary', '2020-01-01', '000-00-0000'),
  (9471, '9a0e0000-0000-4000-8000-0000000004a2', 9471, '9470', 'primary', NULL, NULL),
  (9472, '9a0e0000-0000-4000-8000-0000000004a3', 9470, '999999', 'secondary', NULL, NULL);";

const POLICIES_GONE: &str = "
DELETE FROM insurance_data WHERE id BETWEEN 9470 AND 9479;
DELETE FROM insurance_companies WHERE id = 9470;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_coverage_is_ones_own() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, POLICIES_GONE, POLICIES] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Coverage%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Coverage%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Coverage.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's, with an insurer; an ended one says so
    // though it has no start, and nothing of the subscriber is sent
    // (FH7.158-FH7.160).
    let (status, body) = fhir_get(&app, vera, "/Coverage").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ["9a0e0000-0000-4000-8000-0000000004a1"]);
    assert_eq!(
        body["entry"][0]["resource"]["status"], "cancelled",
        "{body}"
    );
    assert!(!body.to_string().contains("000-00-0000"), "{body}");
    for hidden in ["a2", "a3"] {
        let path = format!("/Coverage/9a0e0000-0000-4000-8000-0000000004{hidden}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }

    forget_client(&pool, &client).await;
    for sql in [POLICIES_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const BOOKED: &str = "
DELETE FROM openemr_postcalendar_events WHERE pc_eid BETWEEN 9470 AND 9479;
INSERT INTO openemr_postcalendar_events (pc_eid, uuid, pc_pid, pc_eventdate, pc_apptstatus, pc_hometext, pc_multiple) VALUES
  (9470, '9a0e0000-0000-4000-8000-0000000005a1', '9470', '2025-03-10', 'x', 'Synthetic private note', 0),
  (9471, '9a0e0000-0000-4000-8000-0000000005a2', '9471', '2025-03-10', '-', NULL, 0),
  (9472, '9a0e0000-0000-4000-8000-0000000005a3', '', '2025-03-10', '-', NULL, 0);";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_appointments_are_ones_own() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, BOOKED] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Appointment%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Appointment%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Appointment.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's, saying it was cancelled, without the
    // comment (FH7.162, FH7.163).
    let (status, body) = fhir_get(&app, vera, "/Appointment?date=2025-03-10").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ["9a0e0000-0000-4000-8000-0000000005a1"]);
    assert_eq!(
        body["entry"][0]["resource"]["status"], "cancelled",
        "{body}"
    );
    assert!(!body.to_string().contains("private note"), "{body}");
    for hidden in ["a2", "a3"] {
        let path = format!("/Appointment/9a0e0000-0000-4000-8000-0000000005{hidden}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }

    forget_client(&pool, &client).await;
    for sql in [
        "DELETE FROM openemr_postcalendar_events WHERE pc_eid BETWEEN 9470 AND 9479",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_provenance_shows_no_more_than_its_target() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-0000000006a1";
    const OTHER: &str = "9a0e0000-0000-4000-8000-0000000006a2";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let allergies = "
        UPDATE facility SET primary_business_entity = 1 WHERE id = 9470;
        DELETE FROM lists WHERE id BETWEEN 9470 AND 9479;
        INSERT INTO lists (id, uuid, pid, type, title) VALUES
          (9470, '9a0e0000-0000-4000-8000-0000000006a1', 9470, 'allergy', 'Synthetic own'),
          (9471, '9a0e0000-0000-4000-8000-0000000006a2', 9471, 'allergy', 'Synthetic other');";
    for sql in [VISITS_GONE, VISITS, allergies] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Provenance%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Provenance%5D%5Bactions%5D%5B%5D=s\
                  &grant%5Bpatient-AllergyIntolerance%5D%5Bactions%5D%5B%5D=r";
    let scope = "openid launch/patient patient/Patient.rs patient/Provenance.rs \
                 patient/AllergyIntolerance.r";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Of one's own record, by either spelling of the id (FH7.166).
    for key in [
        format!("AllergyIntolerance-PSK-{OWN}"),
        format!("AllergyIntolerance:{OWN}"),
    ] {
        let (status, body) = fhir_get(&app, vera, &format!("/Provenance/{key}")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body["target"][0]["reference"],
            format!("AllergyIntolerance/{OWN}")
        );
    }
    // Not of another patient's, nor of a kind of record the token cannot
    // read (FH7.167).
    let path = format!("/Provenance/AllergyIntolerance-PSK-{OTHER}");
    let (status, _) = fhir_get(&app, vera, &path).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's");
    let (status, _) = fhir_get(&app, vera, "/Provenance/Condition-PSK-x").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "no scope for the target");
    let path =
        format!("/Provenance?_id=AllergyIntolerance-PSK-{OWN},AllergyIntolerance-PSK-{OTHER}");
    let (status, body) = fhir_get(&app, vera, &path).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), [format!("AllergyIntolerance-PSK-{OWN}")]);
    let (status, _) = fhir_get(&app, vera, "/Provenance").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);

    forget_client(&pool, &client).await;
    for sql in [
        "DELETE FROM lists WHERE id BETWEEN 9470 AND 9479",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_searches_include_provenance_only_with_its_scope() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-0000000006a3";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let allergies = "
        UPDATE facility SET primary_business_entity = 1 WHERE id = 9470;
        DELETE FROM lists WHERE id BETWEEN 9480 AND 9489;
        INSERT INTO lists (id, uuid, pid, type, title) VALUES
          (9480, '9a0e0000-0000-4000-8000-0000000006a3', 9470, 'allergy', 'Synthetic own');";
    for sql in [VISITS_GONE, VISITS, allergies] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grant = |kind: &str| {
        format!(
            "&grant%5Bpatient-{kind}%5D%5Bactions%5D%5B%5D=r\
             &grant%5Bpatient-{kind}%5D%5Bactions%5D%5B%5D=s"
        )
    };
    let search = "/AllergyIntolerance?_revinclude=Provenance:target";
    let mut clients = Vec::new();

    // With the scope, each resource is followed by its provenance (FH7.308).
    let grants = [
        grant("Provenance"),
        grant("AllergyIntolerance"),
        grant("Observation"),
        format!(
            "&grant%5Bpatient-Observation%5D%5Bcategories%5D%5B%5D={}",
            openemr_server::authorize::form_encode(
                "http://terminology.hl7.org/CodeSystem/observation-category|laboratory"
            )
        ),
    ]
    .concat();
    let scope = "openid launch/patient patient/Patient.rs patient/Provenance.rs \
                 patient/AllergyIntolerance.rs patient/Observation.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    clients.push(client);
    let vera = tokens["access_token"].as_str().expect("token");
    let (status, body) = fhir_get(&app, vera, search).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        bundled(&body),
        [OWN.to_owned(), format!("AllergyIntolerance-PSK-{OWN}")]
    );
    assert_eq!(body["total"], 2);
    // A search OpenEMR pages in parts is paged whole, provenances with the
    // resources (FH7.310).
    let paged = format!("/Observation?patient={VERA}&_revinclude=Provenance:target&_count=1");
    let (status, body) = fhir_get(&app, vera, &paged).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["total"].as_u64().is_some_and(|n| n <= 1), "{body}");

    // Without it, the search is answered as if none was asked for.
    let grants = grant("AllergyIntolerance");
    let scope = "openid launch/patient patient/Patient.rs patient/AllergyIntolerance.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    clients.push(client);
    let vera = tokens["access_token"].as_str().expect("token");
    let (status, body) = fhir_get(&app, vera, search).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), [OWN]);

    for client in &clients {
        forget_client(&pool, client).await;
    }
    for sql in [
        "DELETE FROM lists WHERE id BETWEEN 9480 AND 9489",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_patients_are_found_by_when_they_changed() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    // Changed at 10:00 UTC, kept in the server's time as OpenEMR keeps it.
    let changed = "UPDATE patient_data SET last_updated =
        ('2025-03-01 10:00:00+00'::timestamptz AT TIME ZONE current_setting('TimeZone'))
        WHERE id = 9470";
    for sql in [VISITS_GONE, VISITS, changed] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Patient%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Patient%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // A value's period runs from its first to its last instant, in the zone
    // it names (FH7.312).
    for (value, found) in [
        ("2025-03-01T10:00Z", true),
        ("gt2025-03-01T10:00Z", false),
        ("ge2025-03-01T10:00Z", true),
        ("lt2025-03-01T10:00:00.001Z", true),
        ("lt2025-03-01T10:00:00Z", false),
        ("eq2025-03-01T15:00%2B05:00", true),
        ("eq2025-03-01T10:00%2B05:00", false),
        ("ne2025-03-01T10:00Z", false),
        ("le2025-03-01T09:59:59.999Z", false),
    ] {
        let path = format!("/Patient?_lastUpdated={value}");
        let (status, body) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::OK, "{value}: {body}");
        let expected: &[&str] = if found { &[VERA] } else { &[] };
        assert_eq!(bundled(&body), expected, "{value}");
    }
    let (status, _) = fhir_get(&app, vera, "/Patient?_lastUpdated=2025-03").await;
    assert_eq!(status, StatusCode::OK);
    // A date is never searched as missing, as OpenEMR (FH7.321).
    let (status, body) = fhir_get(&app, vera, "/Patient?_lastUpdated:missing=true").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), Vec::<&str>::new());

    forget_client(&pool, &client).await;
    for sql in [VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_medications_hold_nothing_of_patients() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const DRUG: &str = "9a0e0000-0000-4000-8000-0000000007a1";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    // Another patient's prescription of the drug carries a code.
    let drug = "
        DELETE FROM prescriptions WHERE id = 9470;
        DELETE FROM drugs WHERE drug_id = 9470;
        INSERT INTO drugs (drug_id, uuid, name) VALUES
          (9470, '9a0e0000-0000-4000-8000-0000000007a1', 'Synthetic drug');
        INSERT INTO prescriptions (id, patient_id, drug_id, rxnorm_drugcode, txdate,
          usage_category_title, request_intent_title)
          VALUES (9470, 9471, 9470, '4444444', '2025-01-01', '', '');";
    for sql in [VISITS_GONE, VISITS, drug] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Medication%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Medication%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Medication.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    let (status, body) = fhir_get(&app, vera, &format!("/Medication/{DRUG}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["code"]["text"], "Synthetic drug");
    assert!(!body.to_string().contains("4444444"), "{body}");
    let (status, _) = fhir_get(&app, vera, "/Medication").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "not every drug");

    forget_client(&pool, &client).await;
    for sql in [
        "DELETE FROM prescriptions WHERE id = 9470; DELETE FROM drugs WHERE drug_id = 9470",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_dispenses_stay_with_their_patient() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-0000000008a1";
    const OTHER: &str = "9a0e0000-0000-4000-8000-0000000008a2";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    // The patient's own sale names the other patient's prescription.
    let sales = "
        DELETE FROM prescriptions WHERE id = 9470;
        DELETE FROM drug_sales WHERE sale_id IN (9470, 9471);
        INSERT INTO prescriptions (id, patient_id, dosage, drug_dosage_instructions, txdate,
          usage_category_title, request_intent_title)
          VALUES (9470, 9471, '1', 'Synthetic secret', '2025-01-01', '', '');
        INSERT INTO drug_sales (sale_id, uuid, drug_id, inventory_id, prescription_id, pid,
          sale_date, quantity) VALUES
          (9470, '9a0e0000-0000-4000-8000-0000000008a1', 0, 0, 9470, 9470, '2025-01-02', 1),
          (9471, '9a0e0000-0000-4000-8000-0000000008a2', 0, 0, 0, 9471, '2025-01-03', 1);";
    for sql in [VISITS_GONE, VISITS, sales] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-MedicationDispense%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-MedicationDispense%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/MedicationDispense.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    let (status, body) = fhir_get(&app, vera, &format!("/MedicationDispense/{OWN}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.get("authorizingPrescription").is_none(), "{body}");
    assert!(!body.to_string().contains("Synthetic secret"), "{body}");
    let (status, _) = fhir_get(&app, vera, &format!("/MedicationDispense/{OTHER}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for query in ["", "?patient=9a0e0000-0000-4000-8000-0000000000bb"] {
        let (status, body) = fhir_get(&app, vera, &format!("/MedicationDispense{query}")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(!body.to_string().contains(OTHER), "{body}");
    }

    forget_client(&pool, &client).await;
    for sql in [
        "DELETE FROM prescriptions WHERE id = 9470; \
         DELETE FROM drug_sales WHERE sale_id IN (9470, 9471)",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_person_without_the_directory_right() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::raw_sql(
        "DELETE FROM users WHERE id = 9470; \
         INSERT INTO users (id, uuid, username, fname, lname) VALUES \
           (9470, '9a0e0000-0000-4000-8000-0000000009a1', '', 'Other', 'Synthetic')",
    )
    .execute(&pool)
    .await
    .expect("fixture");
    let (client, token) = api_token(&live, "openid%20user%2FPerson.rs").await;
    let own: String = sqlx::query_scalar("SELECT uuid::text FROM users WHERE id = 9450")
        .fetch_one(&pool)
        .await
        .expect("uuid");

    let (status, body) = fhir_get(&app, &token, &format!("/Person/{own}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], own.as_str());
    for path in ["/Person/9a0e0000-0000-4000-8000-0000000009a1", "/Person"] {
        let (status, body) = fhir_get(&app, &token, path).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
    }

    forget_client(&pool, &client).await;
    for sql in ["DELETE FROM users WHERE id = 9470", LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_groups_are_not_for_patients() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Group%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Group%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Group.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    for path in ["/Group", "/Group/9a0e0000-0000-4000-8000-0000000000bb"] {
        let (status, body) = fhir_get(&app, vera, path).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
    }

    forget_client(&pool, &client).await;
    for sql in [VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_tasks_stay_with_their_patient() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-0000000000b1";
    const OTHER: &str = "9a0e0000-0000-4000-8000-0000000000b2";
    const NONE: &str = "9a0e0000-0000-4000-8000-0000000000b3";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let tasks = "
        DELETE FROM task WHERE id BETWEEN 9470 AND 9479;
        INSERT INTO task (id, uuid, status, patient_id) VALUES
          (9470, '9a0e0000-0000-4000-8000-0000000000b1', 'requested', 9470),
          (9471, '9a0e0000-0000-4000-8000-0000000000b2', 'requested', 9471),
          (9472, '9a0e0000-0000-4000-8000-0000000000b3', 'requested', NULL);";
    for sql in [VISITS_GONE, VISITS, tasks] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Task%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Task%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Task.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    let (status, body) = fhir_get(&app, vera, &format!("/Task/{OWN}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for hidden in [OTHER, NONE] {
        let (status, _) = fhir_get(&app, vera, &format!("/Task/{hidden}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }
    for query in [
        "",
        "?status=requested",
        "?patient=9a0e0000-0000-4000-8000-0000000000bb",
    ] {
        let (status, body) = fhir_get(&app, vera, &format!("/Task{query}")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let found = bundled(&body);
        assert!(
            !found.contains(&OTHER) && !found.contains(&NONE),
            "{query}: {body}"
        );
        assert_eq!(found.contains(&OWN), !query.contains("patient="), "{query}");
    }

    forget_client(&pool, &client).await;
    for sql in [
        "DELETE FROM task WHERE id BETWEEN 9470 AND 9479",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

const PICTURES: &str = "
DELETE FROM categories_to_documents WHERE document_id BETWEEN 9470 AND 9479;
DELETE FROM documents WHERE id BETWEEN 9470 AND 9479;
DELETE FROM categories WHERE id = 9470;
INSERT INTO categories (id, name, parent, lft, rght, aco_spec) VALUES
  (9470, 'Synthetic guarded', 1, 9470, 9471, 'admin|super');
INSERT INTO documents (id, uuid, type, url, path_depth, foreign_id, name, mimetype, deleted, revision, owner) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000501', 'file_url', 'file:///s/1', 1, 9470, 'a.jpg', 'image/jpeg', 0, CURRENT_TIMESTAMP, 1),
  (9471, '9a0e0000-0000-4000-8000-000000000502', 'file_url', 'file:///s/2', 1, 9470, 'b.png', 'image/png', 0, CURRENT_TIMESTAMP, 1),
  (9472, '9a0e0000-0000-4000-8000-000000000503', 'file_url', 'file:///s/3', 1, 9470, 'c.txt', 'text/plain', 0, CURRENT_TIMESTAMP, 1),
  (9473, '9a0e0000-0000-4000-8000-000000000504', 'file_url', 'file:///s/4', 1, 9471, 'd.jpg', 'image/jpeg', 0, CURRENT_TIMESTAMP, 1),
  (9474, '9a0e0000-0000-4000-8000-000000000505', 'file_url', 'file:///s/5', 1, 9470, 'e.jpg', 'image/jpeg', 1, CURRENT_TIMESTAMP, 1);
INSERT INTO categories_to_documents (category_id, document_id) VALUES (9470, 9471);";

const PICTURES_GONE: &str = "
DELETE FROM categories_to_documents WHERE document_id BETWEEN 9470 AND 9479;
DELETE FROM documents WHERE id BETWEEN 9470 AND 9479;
DELETE FROM categories WHERE id = 9470;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_media_stays_with_its_patient() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let ids = |n: &[u8]| -> Vec<String> {
        n.iter()
            .map(|n| format!("9a0e0000-0000-4000-8000-0000000005{n:02}"))
            .collect()
    };
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PICTURES_GONE, VISITS_GONE, VISITS, PICTURES] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Media%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Media%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Media.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // The token's patient's images and videos: no text, no deleted, no other.
    let (status, body) = fhir_get(&app, vera, "/Media").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ids(&[1, 2]));
    for hidden in [3, 4, 5] {
        let path = format!("/Media/9a0e0000-0000-4000-8000-0000000005{hidden:02}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }

    // Staff see what their access to the categories allows.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FMedia.rs").await;
    let (status, body) = fhir_get(&app, &staff, "/Media").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ids(&[1, 4]), "not the guarded category's");
    let (status, _) = fhir_get(&app, &staff, "/Media/9a0e0000-0000-4000-8000-000000000502").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "guarded");

    forget_staff(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [PICTURES_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_responses_stay_with_their_patient() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let ids = |n: &[u8]| -> Vec<String> {
        n.iter()
            .map(|n| format!("9a0e0000-0000-4000-8000-0000000006{n:02}"))
            .collect()
    };
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    // Of the patient: one plain, one made during a sensitive visit; another's.
    let answers = "
        DELETE FROM questionnaire_response WHERE id BETWEEN 9470 AND 9479;
        INSERT INTO questionnaire_response (id, uuid, patient_id, encounter, create_time, questionnaire_response) VALUES
          (9470, '9a0e0000-0000-4000-8000-000000000601', 9470, NULL, '2025-01-01 10:00:00', '{}'),
          (9471, '9a0e0000-0000-4000-8000-000000000602', 9470, 94702, '2025-01-02 10:00:00', '{}'),
          (9472, '9a0e0000-0000-4000-8000-000000000603', 9471, 94711, '2025-01-03 10:00:00', '{}'),
          (9473, '9a0e0000-0000-4000-8000-000000000604', 9470, 94711, '2025-01-04 10:00:00', '{}');";
    for sql in [VISITS_GONE, VISITS, answers] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-QuestionnaireResponse%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-QuestionnaireResponse%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/QuestionnaireResponse.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // The patient's own, the sensitive one too, and never another's, even
    // where the answer names another patient's visit.
    let (status, body) = fhir_get(&app, vera, "/QuestionnaireResponse").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ids(&[4, 2, 1]));
    let (status, _) = fhir_get(
        &app,
        vera,
        "/QuestionnaireResponse/9a0e0000-0000-4000-8000-000000000603",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, body) = fhir_get(
        &app,
        vera,
        "/QuestionnaireResponse?patient=9a0e0000-0000-4000-8000-0000000000bb",
    )
    .await;
    assert_eq!(bundled(&body), Vec::<&str>::new(), "{body}");

    // Staff do not see what a sensitive visit holds.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FQuestionnaireResponse.rs").await;
    let (status, body) = fhir_get(&app, &staff, "/QuestionnaireResponse").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ids(&[4, 3, 1]), "not the sensitive visit's");

    forget_staff(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [
        "DELETE FROM questionnaire_response WHERE id BETWEEN 9470 AND 9479",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_value_sets_are_for_administrators() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-ValueSet%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-ValueSet%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/ValueSet.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    for path in ["/ValueSet", "/ValueSet/drug_form"] {
        let (status, body) = fhir_get(&app, vera, path).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
    }

    // A physician has no `admin/super`.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FValueSet.rs").await;
    let (status, body) = fhir_get(&app, &staff, "/ValueSet/drug_form").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    forget_staff(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
}

/// Everything a token bound to `own` can and cannot reach (`FH7.28`).
async fn only_its_patient(app: &axum::Router, token: &str, own: &str, other: &str) {
    for id in [own.to_owned(), own.to_uppercase()] {
        let (status, body) = fhir_get(app, token, &format!("/Patient/{id}")).await;
        assert_eq!(
            (status, body["id"].as_str()),
            (StatusCode::OK, Some(own)),
            "{body}"
        );
    }
    for id in [other, "90000000-0000-4000-8000-000000000000", "nope"] {
        let (status, body) = fhir_get(app, token, &format!("/Patient/{id}")).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "another patient: {body}");
        assert_eq!(body["message"], "patient id invalid");
    }
    let (_, body) = fhir_get(app, token, "/Patient").await;
    assert_eq!(bundled(&body), [own], "the list is only one's own: {body}");
    for query in [
        format!("?_id={other}"),
        "?family=Otherpatient".to_owned(),
        format!("?_id={other}&_count=10"),
    ] {
        let (status, body) = fhir_get(app, token, &format!("/Patient{query}")).await;
        assert_eq!(status, StatusCode::OK, "{query}");
        assert_eq!(bundled(&body), Vec::<&str>::new(), "{query}");
    }
    let (_, body) = fhir_get(app, token, &format!("/Patient?_id={own},{other}")).await;
    assert_eq!(bundled(&body), [own]);
    // No other resource, and none of another patient through it.
    let (status, _) = fhir_get(app, token, "/Coverage").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "no scope for it");
}

/// The binding is read at each request: with the user's access gone, or the
/// stored context, nothing is reached (`FH7.27`).
async fn binding_is_read_each_time(
    app: &axum::Router,
    pool: &sqlx::PgPool,
    access: &str,
    own: &str,
) {
    let jti = |c: &str| {
        use base64::Engine as _;
        let payload = c.split('.').nth(1).expect("jwt");
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(payload)
            .expect("base64");
        let claims: serde_json::Value = serde_json::from_slice(&bytes).expect("claims");
        claims["jti"].as_str().expect("jti").to_owned()
    };
    // Take the user's groups away, then give them back.
    let groups: Vec<(i32, i32)> = sqlx::query_as(
        "SELECT group_id::int4, aro_id::int4 FROM gacl_groups_aro_map WHERE aro_id IN \
         (SELECT id FROM gacl_aro WHERE value = 'ac4_oli')",
    )
    .fetch_all(pool)
    .await
    .expect("groups");
    for (group, aro) in &groups {
        sqlx::query("DELETE FROM gacl_groups_aro_map WHERE group_id = $1 AND aro_id = $2")
            .bind(group)
            .bind(aro)
            .execute(pool)
            .await
            .expect("revoke");
    }
    let (status, _) = fhir_get(app, access, &format!("/Patient/{own}")).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "no longer allowed patients"
    );
    for (group, aro) in &groups {
        sqlx::query("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES ($1, $2)")
            .bind(group)
            .bind(aro)
            .execute(pool)
            .await
            .expect("restore");
    }
    let (status, _) = fhir_get(app, access, &format!("/Patient/{own}")).await;
    assert_eq!(status, StatusCode::OK, "allowed again");
    for context in [
        "{}",
        "[]",
        r#"{"patient":"90000000-0000-4000-8000-000000000000"}"#,
    ] {
        sqlx::query("UPDATE api_token SET context = $1 WHERE token = $2")
            .bind(context)
            .bind(jti(access))
            .execute(pool)
            .await
            .expect("context");
        let (status, _) = fhir_get(app, access, &format!("/Patient/{own}")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{context}");
        let (status, _) = fhir_get(app, access, "/Patient").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{context}");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_patient_token_reaches_only_its_patient() {
    const OWN: &str = "9a0e0000-0000-4000-8000-0000000000aa";
    const OTHER: &str = "9a0e0000-0000-4000-8000-0000000000ab";
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::query("INSERT INTO patient_data (id, pid, uuid, fname, lname) VALUES (9460, 9460, $1::uuid, 'Quinn', 'Ownpatient'), (9461, 9461, $2::uuid, 'Robin', 'Otherpatient')")
        .bind(OWN)
        .bind(OTHER)
        .execute(&pool)
        .await
        .expect("patients");
    let scope = "openid launch/patient patient/Patient.rs";
    let search = "&grant%5Bpatient-Patient%5D%5Bactions%5D%5B%5D=s";
    let (id, tokens) = launched_for(&app, OWN, scope, search).await;
    assert_eq!(tokens["patient"], OWN);
    let access = tokens["access_token"].as_str().expect("token");

    only_its_patient(&app, access, OWN, OTHER).await;

    binding_is_read_each_time(&app, &pool, access, OWN).await;

    forget_client(&pool, &id).await;
    sqlx::query("DELETE FROM patient_data WHERE id IN (9460, 9461)")
        .execute(&pool)
        .await
        .expect("cleanup");
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    live.finish().await;
}

/// The rows of `spec/fhir`'s route table: method, path, and what becomes of
/// a token in a patient's context.
fn fhir_table() -> Vec<(&'static str, &'static str, &'static str)> {
    let rows: Vec<_> = include_str!("../../spec/fhir/index.md")
        .lines()
        .filter_map(|line| {
            let cells: Vec<_> = line
                .split('|')
                .map(|c| c.trim().trim_matches('`'))
                .collect();
            match cells.as_slice() {
                ["", number, method, path, _, context, ""] if number.parse::<u32>().is_ok() => {
                    Some((*method, *path, *context))
                }
                _ => None,
            }
        })
        .collect();
    assert_eq!(rows.len(), 136);
    rows
}

/// Each route as the table says it treats a patient's context (`FH7.3`,
/// `FH7.5`), asked with every read scope a patient can grant.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn every_fhir_route_keeps_to_the_tokens_patient() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const WALT: &str = "9a0e0000-0000-4000-8000-0000000000bb";
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let gone = [CHART_GONE, PROBLEMS_GONE, REPORTS_GONE, VISITS_GONE];
    for sql in gone
        .into_iter()
        .chain([VISITS, PROBLEMS, OPERATIONS, CHART])
    {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let mut scope = "openid launch/patient".to_owned();
    let mut grants = String::new();
    let newer = ["Media", "MedicationDispense", "Specimen"];
    for resource in openemr_core::oauth::FHIR_V1_READ.into_iter().chain(newer) {
        use std::fmt::Write as _;
        write!(scope, " patient/{resource}.rs").expect("scope");
        for letter in ["r", "s"] {
            write!(
                grants,
                "&grant%5Bpatient-{resource}%5D%5Bactions%5D%5B%5D={letter}"
            )
            .expect("grants");
        }
    }
    // These two are granted by category.
    for (resource, category) in [
        ("Condition", "condition-category|problem-list-item"),
        ("Observation", "observation-category|vital-signs"),
    ] {
        use std::fmt::Write as _;
        let value = format!("http://terminology.hl7.org/CodeSystem/{category}");
        let value = openemr_server::authorize::form_encode(&value);
        write!(
            grants,
            "&grant%5Bpatient-{resource}%5D%5Bcategories%5D%5B%5D={value}"
        )
        .expect("grants");
    }
    let (client, tokens) = launched_for(&app, VERA, &scope, &grants).await;
    let token = tokens["access_token"].as_str().expect("token");
    let mut wrong = Vec::new();
    for (method, path, context) in fhir_table() {
        let one = path.contains(':');
        let asked = path.replace(":uuid", WALT).replace(":id", WALT);
        let asked = asked.replace(":operation", "none");
        let query = match path {
            "/fhir/Observation" => "?category=vital-signs",
            // Searched by id alone (FH7.166).
            "/fhir/Provenance" => "?_id=,",
            _ => "",
        };
        let url = format!("/apis/default{asked}{query}");
        let request = Request::builder()
            .method(method)
            .uri(url)
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .expect("request");
        let response = app.clone().oneshot(request).await.expect("answer");
        let status = response.status();
        let text = text(response).await;
        let held = match context {
            "its patient" | "its own record" if one || method != "GET" => {
                !status.is_success() && !text.contains("Walt")
            }
            "its patient" => {
                status == StatusCode::OK
                    && !text.contains(WALT)
                    && !text.contains("9a0e0000-0000-4000-8000-0000000000c4")
            }
            "any" | "directory view" | "no restriction" if one => {
                ![StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&status)
            }
            "any" | "directory view" | "no restriction" => status == StatusCode::OK,
            _ => [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&status),
        };
        if !held {
            let shown: String = text.chars().take(160).collect();
            wrong.push(format!("{method} {path} ({context}): {status} {shown}"));
        }
    }
    let (status, _) = fhir_get(&app, token, &format!("/Patient/{VERA}")).await;

    forget_client(&pool, &client).await;
    for sql in gone.into_iter().chain([LOGIN_CLEANUP]) {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    live.finish().await;
    assert_eq!(status, StatusCode::OK, "its own record");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_describes_what_is_built() {
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let app = live.app.clone();
    let get = async |path: &str| {
        let path = format!("/apis/default/fhir{path}");
        let (status, headers, body) = api_call(&app, None, "GET", &path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers["content-type"], "application/json", "{path}");
        body
    };
    let smart = get("/.well-known/smart-configuration").await;
    assert_eq!(
        smart["issuer"], "https://emr.example/oauth2/default",
        "FH7.23"
    );
    assert_eq!(
        smart["token_endpoint"],
        "https://emr.example/oauth2/default/token"
    );
    assert_eq!(
        smart["response_types_supported"],
        serde_json::json!(["code"])
    );
    let statement = get("/metadata").await;
    assert_eq!(statement["resourceType"], "CapabilityStatement", "FH7.24");
    assert_eq!(
        statement["implementation"]["url"],
        "https://emr.example/apis/default/fhir"
    );
    assert_eq!(statement["date"].as_str().map(str::len), Some(10));
    let (status, _, _) =
        api_call(&app, None, "GET", "/apis/default/fhir/OperationDefinition").await;
    assert_eq!(status, StatusCode::OK, "FH7.199");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_every_search_parameter_claimed_is_answered() {
    const VERA: &str = "Patient/9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, _, statement) = api_call(&app, None, "GET", "/apis/default/fhir/metadata").await;
    let resources = statement["rest"][0]["resource"]
        .as_array()
        .expect("resources")
        .clone();
    let scope = std::iter::once("openid".to_owned())
        .chain(
            resources
                .iter()
                .filter_map(|r| r["type"].as_str().map(|t| format!("user/{t}.rs"))),
        )
        .collect::<Vec<_>>()
        .join("%20");
    let (id, token) = api_token(&live, &scope).await;
    for resource in &resources {
        let kind = resource["type"].as_str().expect("type");
        for parameter in resource["searchParam"].as_array().expect("parameters") {
            let name = parameter["name"].as_str().expect("name");
            let value = match (kind, name, parameter["type"].as_str()) {
                ("Observation", "category", _) => "vital-signs",
                ("DiagnosticReport", "category", _) => "LAB",
                ("DocumentReference", "category", _) => "clinical-note",
                (_, "active", _) => "true",
                (_, _, Some("date")) => "ge2020",
                (_, _, Some("reference")) => VERA,
                _ => "x",
            };
            // An observation search names its category (FH7.61).
            let category = if kind == "Observation" && name != "category" {
                "category=vital-signs&"
            } else {
                ""
            };
            let path = format!("/apis/default/fhir/{kind}?{category}{name}={value}");
            let (status, _, body) = api_call(&app, Some(&token), "GET", &path).await;
            assert_ne!(status, StatusCode::NOT_IMPLEMENTED, "FH7.25: {path} {body}");
        }
    }
    forget_client(&pool, &id).await;
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    live.finish().await;
}

/// `FH7.11`: a route not built says so only to a caller who may use it, and
/// is audited. `Questionnaire`'s create is such a route.
async fn not_built_is_said_after_the_checks(pool: &sqlx::PgPool, app: &axum::Router, token: &str) {
    let post = async |token: Option<&str>, mark: &str| {
        let path = format!("/apis/default/fhir/Questionnaire?mark={mark}");
        let (status, _, _) = api_call(app, token, "POST", &path).await;
        let rows = api_rows(pool, &path).await;
        let named: Vec<_> = rows.into_iter().map(|r| (r.method, r.request)).collect();
        (status, named)
    };
    let row = |resource: &str| vec![("POST".to_owned(), resource.to_owned())];
    assert_eq!(
        post(None, "none").await,
        (StatusCode::UNAUTHORIZED, row("")),
        "no token"
    );
    assert_eq!(
        post(Some(token), "acl").await,
        (StatusCode::FORBIDDEN, row("Questionnaire")),
        "admin/super"
    );
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(pool)
        .await
        .expect("administrator");
    assert_eq!(
        post(Some(token), "built").await,
        (StatusCode::NOT_IMPLEMENTED, row("Questionnaire"))
    );
    sqlx::raw_sql("DELETE FROM gacl_groups_aro_map WHERE group_id = 11 AND aro_id = 9450")
        .execute(pool)
        .await
        .expect("no administrator");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_requests_pass_the_same_gate() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
        ("api_log_option", "2"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let scope = "openid%20user%2FPatient.rs%20user%2FCoverage.crus%20user%2FGroup.cruds\
                 %20user%2FQuestionnaire.write";
    let (id, token) = api_token(&live, scope).await;
    let call = async |token: Option<&str>, method: &str, path: &str| {
        let path = format!("/apis/default/fhir{path}");
        let (status, _, body) = api_call(&app, token, method, &path).await;
        (status, body)
    };

    // The public paths need no token (FH7.7).
    for (path, expected) in [
        ("/metadata", StatusCode::OK),
        ("/.well-known/smart-configuration", StatusCode::OK),
        ("/OperationDefinition", StatusCode::OK),
    ] {
        let (status, _) = call(None, "GET", path).await;
        assert_eq!(status, expected, "FH7.7: {path}");
    }
    let (status, _) = call(None, "GET", "/Patient").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "FH7.8");
    // No api: scope is needed; the resource scope and the ACL are.
    let (status, body) = call(Some(&token), "GET", "/Patient").await;
    assert_eq!(status, StatusCode::OK, "FH7.8, FH7.17: {body}");
    assert_eq!(body["resourceType"], "Bundle");
    let (status, body) = call(Some(&token), "GET", "/Coverage").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "FH7.2 admin/super: {body}");
    let (status, _) = call(Some(&token), "GET", "/Encounter").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "FH7.10");
    let (status, body) = call(Some(&token), "POST", "/Group").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "FH7.4");
    assert_eq!(body["issue"][0]["code"], "not-supported");

    let rows = api_rows(&pool, "/apis/default/fhir/Patient").await;
    assert!(
        rows.iter()
            .any(|r| r.request == "Patient" && r.client_id == id),
        "FH7.11: {rows:?}"
    );

    not_built_is_said_after_the_checks(&pool, &app, &token).await;

    // A site is checked before the token, for a public path too.
    for path in ["/apis/nosite/fhir/Patient", "/apis/nosite/fhir/metadata"] {
        let (status, _, body) = api_call(&app, Some(&token), "GET", path).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "FH7.6: {path}");
        let message = body["message"].as_str().expect("message");
        assert!(message.contains("api site error"), "FH7.6: {message}");
    }
    // A client limited to an address book entry is let nowhere (FH7.11).
    exec(
        &pool,
        "UPDATE oauth_clients SET address_book_uuid = \
         '9a0e0000-0000-4000-8000-0000000000ab' WHERE client_id = $1",
        &id,
    )
    .await;
    for path in ["/Patient", "/Task"] {
        let (status, _) = call(Some(&token), "GET", path).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "FH7.11: {path}");
    }
    exec(
        &pool,
        "UPDATE oauth_clients SET address_book_uuid = NULL WHERE client_id = $1",
        &id,
    )
    .await;

    // Off with the FHIR setting alone.
    exec(
        &pool,
        "UPDATE globals SET gl_value = $1 WHERE gl_name = 'rest_fhir_api'",
        "0",
    )
    .await;
    for path in ["/Patient", "/metadata", "/.well-known/smart-configuration"] {
        let (status, body) = call(Some(&token), "GET", path).await;
        assert_eq!(
            (status, body["message"].as_str()),
            (StatusCode::NOT_FOUND, Some("Route not found")),
            "FH7.6: {path}"
        );
    }

    forget_client(&pool, &id).await;
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    live.finish().await;
}

/// An `api_log` row with its `log` row's user, group and comment.
#[derive(Debug, sqlx::FromRow)]
struct ApiRow {
    user_id: i64,
    client_id: String,
    patient_id: i64,
    method: String,
    request: String,
    request_url: Option<String>,
    request_body: Option<String>,
    response: Option<String>,
    username: Option<String>,
    groupname: Option<String>,
    comments: Option<String>,
}

/// The rows written for `url`, oldest first.
async fn api_rows(pool: &sqlx::PgPool, url: &str) -> Vec<ApiRow> {
    sqlx::query_as(
        "SELECT a.user_id::int8, a.client_id::text, a.patient_id::int8, a.method::text, \
                a.request::text, a.request_url::text, a.request_body, a.response, \
                l.\"user\"::text AS username, l.groupname::text, l.comments \
         FROM api_log a JOIN log l ON l.id = a.log_id WHERE a.request_url = $1 ORDER BY a.id",
    )
    .bind(url)
    .fetch_all(pool)
    .await
    .expect("api_log")
}

/// Every `api_log` row of the authorization server, as one text to search.
async fn oauth_rows(pool: &sqlx::PgPool, after: i64) -> Vec<(String, i64, String, String, String)> {
    sqlx::query_as(
        "SELECT a.request_url::text, a.user_id::int8, a.client_id::text, \
                COALESCE(a.request_body, ''), COALESCE(a.response, '') \
         FROM api_log a WHERE a.id > $1 AND a.request_url LIKE '/oauth2/%' ORDER BY a.id",
    )
    .bind(after)
    .fetch_all(pool)
    .await
    .expect("api_log")
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn the_authorization_server_audits_without_secrets() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
        ("api_log_option", "2"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let before: i64 = sqlx::query_scalar("SELECT COALESCE(max(id), 0)::int8 FROM api_log")
        .fetch_one(&pool)
        .await
        .expect("last");

    // Registration, then a password grant, then a sign-out with a query.
    let (id, token) = api_token(&live, "openid%20api%3Aoemr").await;
    let (_, _) = get(&app, "/oauth2/default/logout?id_token_hint=hint.to.hide").await;

    let rows = oauth_rows(&pool, before).await;
    let urls: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(
        urls,
        [
            "/oauth2/default/registration",
            "/oauth2/default/token",
            "/oauth2/default/logout?[REDACTED]",
        ],
        "AU5.21"
    );
    assert!(
        rows.iter().all(|r| r.1 == 0 && r.2.is_empty()),
        "AU5.21: no user, no client"
    );
    let all = format!("{rows:?}");
    for secret in [
        "correct+horse",
        "correct horse",
        token.as_str(),
        "hint.to.hide",
    ] {
        assert!(!all.contains(secret), "AU5.22: a secret was stored");
    }
    let (_, _, _, sent, answered) = &rows[1];
    assert!(sent.contains("username=ac4_oli"), "{sent}");
    assert!(sent.contains("password=%5BREDACTED%5D"), "{sent}");
    assert!(sent.contains("client_secret=%5BREDACTED%5D"), "{sent}");
    // A successful token answer is not exactly `application/json` (AU5.18).
    assert_eq!(answered, "");
    let registered: serde_json::Value = serde_json::from_str(&rows[0].4).expect("registration");
    assert_eq!(registered["client_secret"], "[REDACTED]");
    assert_eq!(registered["registration_access_token"], "[REDACTED]");
    assert_eq!(registered["client_id"], id.as_str());

    forget_client(&pool, &id).await;
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    live.finish().await;
}

/// `api_log_option` 1 keeps no bodies, and 0 writes nothing (`AU5.18`).
async fn api_log_options(pool: &sqlx::PgPool, app: &axum::Router, token: &str) {
    for (option, expected) in [("1", 1), ("0", 0)] {
        exec(
            pool,
            "UPDATE globals SET gl_value = $1 WHERE gl_name = 'api_log_option'",
            option,
        )
        .await;
        let url = format!("/apis/default/api/patient?fname=option{option}");
        api_call(app, Some(token), "GET", &url).await;
        let rows = api_rows(pool, &url).await;
        assert_eq!(rows.len(), expected, "api_log_option {option}");
        assert!(rows.iter().all(|r| r.response.as_deref() == Some("")
            && r.request_body.as_deref() == Some("")
            && r.request_url.as_deref() == Some(url.as_str())));
    }
}

/// AU5.19: a caller who leaves while the work is under way is audited, the
/// work held until they have gone.
async fn a_caller_who_leaves_is_audited(live: &Live, token: &str) {
    const WAITING: &str = "SELECT count(*) FROM pg_locks WHERE NOT granted \
         AND relation = 'patient_data'::regclass \
         AND database = (SELECT oid FROM pg_database WHERE datname = current_database())";
    let pool = &live.pool;
    let url = "/apis/default/api/patient?fname=au519";
    let mut held = pool.begin().await.expect("begin");
    sqlx::raw_sql("LOCK TABLE patient_data IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *held)
        .await
        .expect("lock");
    let call = tokio::spawn(live.app.clone().oneshot(read_with(url, token)));
    let mut tries = 0;
    while sqlx::query_scalar::<_, i64>(WAITING)
        .fetch_one(&mut *held)
        .await
        .expect("locks")
        == 0
    {
        tries += 1;
        assert!(tries < 1200, "the request never reached the table");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    call.abort();
    assert!(call.await.expect_err("gone").is_cancelled());
    assert_eq!(api_rows(pool, url).await.len(), 0);
    held.rollback().await.expect("release");
    let mut rows = Vec::new();
    for _ in 0..1200 {
        rows = api_rows(pool, url).await;
        if !rows.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(rows.len(), 1, "one row, though no one was there to answer");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn each_api_request_is_one_api_log_row() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
        ("api_log_option", "2"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let (id, token) = api_token(&live, "openid%20api%3Aoemr%20user%2Fpatient.read").await;

    // An answered request: who, what, and the response (AU5.16–AU5.18).
    let url = "/apis/default/api/patient?fname=au516";
    let (status, _, body) = api_call(&app, Some(&token), "GET", url).await;
    assert_eq!(status, StatusCode::OK);
    let rows = api_rows(&pool, url).await;
    let [row] = rows.as_slice() else {
        panic!("one row: {rows:?}");
    };
    assert!(row.user_id > 0);
    assert_eq!(
        (
            row.client_id.as_str(),
            row.patient_id,
            row.method.as_str(),
            row.request.as_str()
        ),
        (id.as_str(), 0, "GET", "patient")
    );
    assert_eq!(
        (
            row.username.as_deref(),
            row.groupname.as_deref(),
            row.comments.as_deref()
        ),
        (Some("ac4_oli"), Some("Default"), Some("YXBpIGxvZw=="))
    );
    let stored: serde_json::Value =
        serde_json::from_str(row.response.as_deref().expect("response")).expect("json");
    assert_eq!(stored, body);

    // A refused token: no one, and its body is not read (AU5.20).
    let url = "/apis/default/api/patient?mark=au520";
    let request = Request::builder()
        .method("POST")
        .uri(url)
        .header("content-type", "application/json")
        .body(Body::from("{\"fname\":\"Synthetic\"}"))
        .expect("request");
    let (status, _, _) = send(&app, request).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let rows = api_rows(&pool, url).await;
    let [row] = rows.as_slice() else {
        panic!("one row: {rows:?}");
    };
    assert_eq!(
        (
            row.user_id,
            row.client_id.as_str(),
            row.request.as_str(),
            row.username.as_deref()
        ),
        (0, "", "", Some(""))
    );
    assert_eq!(row.request_body.as_deref(), Some(""));
    assert!(row.response.as_deref().is_some_and(|r| r.contains("error")));

    // A scope refusal names no resource; a NUL does not stop the row.
    let url = "/apis/default/api/patient?mark=au517";
    let request = Request::builder()
        .method("POST")
        .uri(url)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from("{\"fname\":\"Syn\0thetic\"}"))
        .expect("request");
    let (status, _, _) = send(&app, request).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let rows = api_rows(&pool, url).await;
    let [row] = rows.as_slice() else {
        panic!("one row: {rows:?}");
    };
    assert_eq!(
        (row.request.as_str(), row.username.as_deref()),
        ("", Some("ac4_oli"))
    );
    assert_eq!(
        row.request_body.as_deref(),
        Some("{\"fname\":\"Syn\u{fffd}thetic\"}")
    );

    a_caller_who_leaves_is_audited(&live, &token).await;
    api_log_options(&pool, &app, &token).await;

    forget_client(&pool, &id).await;
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
    live.finish().await;
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn api_scopes_and_acl() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let mut clients = Vec::new();
    let mut call = async |scope: &str, method: &str, path: &str| {
        let (id, token) = api_token(&live, scope).await;
        clients.push(id);
        let (status, _, body) = api_call(&app, Some(&token), method, path).await;
        (
            status,
            body["message"].as_str().unwrap_or_default().to_owned(),
        )
    };
    let unauthorized = (StatusCode::UNAUTHORIZED, "Unauthorized".to_owned());
    assert_eq!(
        call("openid%20api%3Aoemr", "GET", "/apis/default/api/patient").await,
        unauthorized,
        "AP6.26: no user/patient scope"
    );
    let broad = "openid%20api%3Aoemr%20user%2Fpatient.read%20user%2Fbackground_service.rs";
    assert_eq!(
        call(broad, "GET", "/apis/default/api/patient").await,
        (StatusCode::OK, String::new()),
        "AP6.44: scope and ACL pass (a physician has patients/demo)"
    );
    assert_eq!(
        call(broad, "GET", "/apis/default/api/background_service").await,
        (
            StatusCode::FORBIDDEN,
            "Organization policy does not have permit access resource".to_owned()
        ),
        "AP6.27: admin/super"
    );
    // Two checks, of which a physician passes the first (AP6.3).
    assert_eq!(
        call(
            "openid%20api%3Aoemr%20user%2Finsurance.%24reopen-charges",
            "GET",
            "/apis/default/api/patient/9a0e0000-0000-4000-8000-0000000000ba/insurance/\
             9a0e0000-0000-4000-8000-0000000000bb/$reopen-charges"
        )
        .await
        .0,
        StatusCode::FORBIDDEN,
        "AP6.3: patients/demo, and acct/bill to write"
    );
    assert_eq!(
        call(broad, "POST", "/apis/default/api/patient").await,
        unauthorized,
        "AP6.26: read does not hold user/patient.c"
    );
    assert_eq!(
        call(broad, "GET", "/apis/default/api/patient/a.b").await.0,
        StatusCode::NOT_FOUND,
        "AP6.24"
    );
    assert_eq!(
        call(
            "openid%20api%3Aoemr%20patient%2Fpatient.read",
            "GET",
            "/apis/default/api/patient"
        )
        .await,
        unauthorized,
        "AP6.26: a patient request"
    );
    for id in &clients {
        forget_staff(&pool, id).await;
    }
    live.finish().await;
}

/// Forget the staff client `id`, the API audit rows of `ac4_oli`, and the
/// login fixture.
async fn forget_staff(pool: &sqlx::PgPool, id: &str) {
    let user: Option<uuid::Uuid> =
        sqlx::query_scalar("SELECT uuid FROM users WHERE username = 'ac4_oli'")
            .fetch_optional(pool)
            .await
            .expect("user");
    if let Some(user) = user {
        let pattern = format!("% and user {user}.");
        exec(
            pool,
            "DELETE FROM log_comment_encrypt WHERE log_id IN (SELECT id FROM log WHERE event = 'api' \
             AND convert_from(decode(comments, 'base64'), 'UTF8') LIKE $1)",
            &pattern,
        )
        .await;
        exec(
            pool,
            "DELETE FROM log WHERE event = 'api' AND convert_from(decode(comments, 'base64'), 'UTF8') LIKE $1",
            &pattern,
        )
        .await;
    }
    forget_client(pool, id).await;
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(pool)
        .await
        .expect("cleanup");
}

/// Each refusal of the bearer check, in its order (`AP6.11`–`AP6.20`).
async fn api_refusals(live: &Live, id: &str, token: &str) {
    let (pool, app) = (&live.pool, &live.app);
    let denied = |code| {
        (
            StatusCode::UNAUTHORIZED,
            openemr_server::api::DENIED.to_owned(),
            code,
        )
    };
    let (status, _, body) = api_call(app, None, "GET", "/apis/default/api/version").await;
    assert_eq!(
        (status, body["code"].as_i64()),
        (StatusCode::UNAUTHORIZED, Some(0)),
        "AP6.12"
    );
    assert_eq!(api_refusal(app, "abc").await, denied(0), "AP6.12");

    let (narrow_client, narrow) = api_token(live, "openid").await;
    assert_eq!(
        api_refusal(app, &narrow).await.0,
        StatusCode::FORBIDDEN,
        "AP6.19: without api:oemr"
    );
    forget_client(pool, &narrow_client).await;

    exec(pool, "DELETE FROM groups WHERE \"user\" = $1", "ac4_oli").await;
    assert_eq!(
        api_refusal(app, token).await,
        (StatusCode::UNAUTHORIZED, String::new(), 0),
        "AP6.20"
    );
    exec(
        pool,
        "INSERT INTO groups (name, \"user\") VALUES ('Default', $1)",
        "ac4_oli",
    )
    .await;

    exec(
        pool,
        "UPDATE users SET active = 0 WHERE username = $1",
        "ac4_oli",
    )
    .await;
    assert_eq!(api_refusal(app, token).await, denied(9), "AP6.18: inactive");
    exec(
        pool,
        "UPDATE users SET active = 1 WHERE username = $1",
        "ac4_oli",
    )
    .await;

    api_refusals_of_the_client(live, id, token).await;
}

/// The refusals that follow from the token's row and its client
/// (`AP6.11`, `AP6.14`–`AP6.17`).
async fn api_refusals_of_the_client(live: &Live, id: &str, token: &str) {
    let (pool, app) = (&live.pool, &live.app);
    let denied = |code| {
        (
            StatusCode::UNAUTHORIZED,
            openemr_server::api::DENIED.to_owned(),
            code,
        )
    };
    exec(
        pool,
        "UPDATE api_token SET expiry = LOCALTIMESTAMP - interval '1 hour' WHERE client_id = $1",
        id,
    )
    .await;
    let (status, headers, body) =
        api_call(app, Some(token), "GET", "/apis/default/api/version").await;
    assert_eq!(
        (
            status,
            body["message"].as_str(),
            headers
                .get("www-authenticate")
                .and_then(|v| v.to_str().ok())
        ),
        (
            StatusCode::UNAUTHORIZED,
            Some("OpenEMR Error: API call failed due to invalid token or expired token."),
            Some("Bearer")
        ),
        "AP6.17"
    );
    exec(
        pool,
        "UPDATE api_token SET expiry = LOCALTIMESTAMP + interval '1 hour' WHERE client_id = $1",
        id,
    )
    .await;

    exec(
        pool,
        "UPDATE oauth_clients SET is_enabled = 0 WHERE client_id = $1",
        id,
    )
    .await;
    assert_eq!(
        api_refusal(app, token).await,
        denied(9),
        "AP6.14: disabled client"
    );
    exec(
        pool,
        "UPDATE oauth_clients SET is_enabled = 1 WHERE client_id = $1",
        id,
    )
    .await;

    exec(
        pool,
        "UPDATE oauth_clients SET address_book_uuid = gen_random_uuid() WHERE client_id = $1",
        id,
    )
    .await;
    assert_eq!(
        api_refusal(app, token).await.0,
        StatusCode::FORBIDDEN,
        "AP6.15"
    );
    exec(
        pool,
        "UPDATE oauth_clients SET address_book_uuid = NULL WHERE client_id = $1",
        id,
    )
    .await;

    api_refusals_of_the_session(live, id, token).await;
}

/// The refusals once the client is in order: the API turned off, the
/// trusted user gone, the token revoked (`AP6.11`, `AP6.14`, `AP6.16`).
async fn api_refusals_of_the_session(live: &Live, id: &str, token: &str) {
    let (pool, app) = (&live.pool, &live.app);
    let denied = |code| {
        (
            StatusCode::UNAUTHORIZED,
            openemr_server::api::DENIED.to_owned(),
            code,
        )
    };
    set(
        pool,
        &[
            ("site_addr_oath", "https://emr.example"),
            ("oauth_password_grant", "1"),
        ],
    )
    .await;
    let (status, _, _) = api_call(app, Some(token), "GET", "/apis/default/api/version").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "AP6.11: rest_api off");
    set(
        pool,
        &[
            ("rest_api", "1"),
            ("site_addr_oath", "https://emr.example"),
            ("oauth_password_grant", "1"),
        ],
    )
    .await;

    exec(
        pool,
        "DELETE FROM oauth_trusted_user WHERE client_id = $1",
        id,
    )
    .await;
    assert_eq!(
        api_refusal(app, token).await,
        (
            StatusCode::BAD_REQUEST,
            "Refresh Token revoked or logged out".to_owned(),
            0
        ),
        "AP6.16"
    );
    exec(
        pool,
        "UPDATE api_token SET revoked = 1 WHERE client_id = $1",
        id,
    )
    .await;
    assert_eq!(api_refusal(app, token).await, denied(9), "AP6.14: revoked");
}

// ---- The golden-response harness (tests/golden/README.md) ----

/// A request recorded against PHP OpenEMR 8.6.0.
#[derive(Debug, serde::Deserialize)]
struct GoldenCase {
    name: String,
    method: String,
    path: String,
    form: Option<String>,
    json: Option<serde_json::Value>,
    raw_json: Option<String>,
    #[serde(default)]
    varies: Vec<String>,
    /// Request headers beyond the body's content type.
    #[serde(default)]
    headers: std::collections::BTreeMap<String, String>,
    /// JSON pointers (a segment `*` for every element) of members OpenEMR's
    /// source has that the recorded image predates: taken out of this
    /// server's answer before it is compared.
    #[serde(default)]
    newer: Vec<String>,
    /// JSON pointers (as `newer`) of members the recorded image has that
    /// OpenEMR's source at the parity commit does not: taken out of the
    /// recorded answer before it is compared.
    #[serde(default)]
    later: Vec<String>,
    /// JSON pointers of arrays whose order neither side promises: sorted,
    /// on both sides, before they are compared.
    #[serde(default)]
    unordered: Vec<String>,
    /// A file sent as `multipart/form-data`.
    #[serde(default)]
    upload: Option<GoldenUpload>,
    /// `"staff"`: sent with a staff user's bearer token, from
    /// `golden/token.sh` when recording and the password grant here.
    auth: Option<String>,
    /// The suite's directory, set when the cases are read.
    #[serde(skip)]
    dir: String,
}

/// The file part of a case's `multipart/form-data` body.
#[derive(Debug, serde::Deserialize)]
struct GoldenUpload {
    /// The form field's name.
    field: String,
    /// The file's name, as the client gives it.
    name: String,
    /// The file's text.
    #[serde(default)]
    content: String,
}

const GOLDEN_BOUNDARY: &str = "golden-boundary-6b1f";

fn golden_multipart(upload: &GoldenUpload) -> (Vec<(&'static str, String)>, Vec<u8>) {
    let GoldenUpload {
        field,
        name,
        content,
    } = upload;
    let body = format!(
        "--{GOLDEN_BOUNDARY}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\n\
         Content-Type: application/octet-stream\r\n\r\n{content}\r\n--{GOLDEN_BOUNDARY}--\r\n"
    );
    let content_type = format!("multipart/form-data; boundary={GOLDEN_BOUNDARY}");
    (vec![("content-type", content_type)], body.into_bytes())
}

/// The headers a case compares.
const GOLDEN_HEADERS: [&str; 7] = [
    "content-disposition",
    "content-type",
    "cache-control",
    "pragma",
    "www-authenticate",
    "location",
    "allow",
];

const GOLDEN_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden");

/// The suites, each a directory of `GOLDEN_ROOT`.
const GOLDEN_SUITES: [&str; 2] = ["oauth", "api"];

fn golden_cases() -> Vec<GoldenCase> {
    let mut all = Vec::new();
    for suite in GOLDEN_SUITES {
        let dir = format!("{GOLDEN_ROOT}/{suite}");
        let text = std::fs::read_to_string(format!("{dir}/cases.json")).expect("cases");
        let cases: Vec<GoldenCase> = serde_json::from_str(&text).expect("cases json");
        all.extend(cases.into_iter().map(|case| GoldenCase {
            dir: dir.clone(),
            ..case
        }));
    }
    all
}

/// Each case's recorded answer, in the cases' order; or, when any cannot be
/// read, every one that cannot, by its path (which has its suite and name).
fn golden_recorded(cases: &[GoldenCase]) -> Result<Vec<serde_json::Value>, String> {
    let mut answers = Vec::with_capacity(cases.len());
    let mut unread = Vec::new();
    for case in cases {
        let path = format!("{}/{}.json", case.dir, case.name);
        let answer = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()));
        match answer {
            Ok(answer) => answers.push(answer),
            Err(e) => unread.push(format!("{path}: {e}")),
        }
    }
    if unread.is_empty() {
        Ok(answers)
    } else {
        Err(unread.join("\n"))
    }
}

/// Every case has its recorded answer and every recorded answer its case, so
/// the replay leaves none out (`W0.12`); one that is missing is named.
#[test]
fn every_golden_case_is_recorded() {
    let mut cases = golden_cases();
    golden_recorded(&cases).expect("recorded answers");
    let mut listed = std::collections::BTreeSet::new();
    for case in &cases {
        let path = format!("{}/{}.json", case.dir, case.name);
        assert!(listed.insert(path), "two cases named {}", case.name);
    }
    for suite in GOLDEN_SUITES {
        for file in std::fs::read_dir(format!("{GOLDEN_ROOT}/{suite}")).expect("suite") {
            let name = file.expect("file").file_name();
            let name = name.to_str().expect("name");
            let path = format!("{GOLDEN_ROOT}/{suite}/{name}");
            assert!(
                ["cases.json", "differences.json"].contains(&name) || listed.contains(&path),
                "{path} is no case's answer"
            );
        }
    }
    cases[1].name = "no-such-recording".into();
    let unread = golden_recorded(&cases).expect_err("one is missing");
    assert_eq!(unread.lines().count(), 1, "{unread}");
    assert!(unread.contains("/no-such-recording.json: "), "{unread}");
}

/// A response as recorded: status, the compared headers, the body (JSON
/// when it is JSON, else `{"text": …}`), the varying members replaced.
fn golden_answer(
    case: &GoldenCase,
    status: u16,
    headers: &[(String, String)],
    body: &[u8],
) -> serde_json::Value {
    let mut kept = serde_json::Map::new();
    for (name, value) in headers {
        let name = name.to_ascii_lowercase();
        if GOLDEN_HEADERS.contains(&name.as_str()) {
            let value = if name == "content-type" {
                value.to_ascii_lowercase().replace(' ', "")
            } else {
                value.clone()
            };
            kept.insert(name, serde_json::Value::String(value));
        }
    }
    let text = String::from_utf8_lossy(body).into_owned();
    let mut body = serde_json::from_str::<serde_json::Value>(&text)
        .unwrap_or_else(|_| serde_json::json!({ "text": text }));
    golden_incident(&mut body);
    for pointer in &case.varies {
        golden_vary(&mut body, pointer);
    }
    golden_sort(case, &mut body);
    serde_json::json!({"status": status, "headers": kept, "body": body})
}

/// OpenEMR's patient faults this server does not copy (`AP6.45`), taken out
/// of a recorded answer before it is compared: an address or previous name
/// listed again, and a suffix found inside a surname.
fn golden_corrected(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Array(items) => items.iter_mut().for_each(golden_corrected),
        serde_json::Value::Object(map) => {
            for (key, member) in map.iter_mut() {
                let listed = ["addresses", "address", "previous_names", "name"];
                if let (true, Some(items)) = (listed.contains(&key.as_str()), member.as_array_mut())
                {
                    let mut kept: Vec<serde_json::Value> = Vec::new();
                    items.retain(|item| {
                        let new = !kept.contains(item);
                        kept.push(item.clone());
                        new
                    });
                }
                golden_corrected(member);
            }
            for surname in ["lname", "family"] {
                golden_suffix(map, surname);
            }
        }
        _ => {}
    }
}

/// A suffix taken from within the surname is not one: the record has `null`,
/// the FHIR name none.
fn golden_suffix(map: &mut serde_json::Map<String, serde_json::Value>, surname: &str) {
    let Some(name) = map.get(surname).and_then(serde_json::Value::as_str) else {
        return;
    };
    let found = match map.get("suffix") {
        Some(serde_json::Value::Array(all)) => all.first().and_then(serde_json::Value::as_str),
        other => other.and_then(serde_json::Value::as_str),
    };
    // Only the surnames of the fixtures that OpenEMR misreads.
    if (name, found) != ("Ivanova", Some("IV")) {
        return;
    }
    if surname == "family" {
        map.remove("suffix");
    } else {
        map.insert("suffix".to_owned(), serde_json::Value::Null);
    }
}

/// Take out of each answer the members only the other's OpenEMR has
/// (`newer`, `later`), then sort again, as their loss may move elements.
fn golden_set_aside(
    case: &GoldenCase,
    expected: &mut serde_json::Value,
    actual: &mut serde_json::Value,
) {
    for pointer in &case.newer {
        golden_omit(&mut actual["body"], pointer);
    }
    for pointer in &case.later {
        golden_omit(&mut expected["body"], pointer);
    }
    golden_corrected(&mut expected["body"]);
    golden_sort(case, &mut expected["body"]);
    golden_sort(case, &mut actual["body"]);
}

/// Sort the arrays whose order neither side promises.
fn golden_sort(case: &GoldenCase, body: &mut serde_json::Value) {
    for pointer in &case.unordered {
        if let Some(serde_json::Value::Array(items)) = body.pointer_mut(pointer) {
            items.sort_by_cached_key(golden_canonical);
        }
    }
}

/// A value as text with each object's members in name order, so that two
/// answers sort alike whatever order their members came in.
fn golden_canonical(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(map) => {
            let mut members: Vec<(&String, String)> =
                map.iter().map(|(k, v)| (k, golden_canonical(v))).collect();
            members.sort();
            let inner: Vec<String> = members
                .into_iter()
                .map(|(k, v)| format!("{}:{v}", serde_json::Value::String(k.clone())))
                .collect();
            format!("{{{}}}", inner.join(","))
        }
        serde_json::Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(golden_canonical).collect();
            format!("[{}]", inner.join(","))
        }
        other => other.to_string(),
    }
}

/// Take out the member at the JSON pointer `pointer`; a segment `*`
/// stands for every element of an array.
fn golden_omit(value: &mut serde_json::Value, pointer: &str) {
    if let Some((head, rest)) = pointer.split_once("/*") {
        let target = if head.is_empty() {
            Some(value)
        } else {
            value.pointer_mut(head)
        };
        if let Some(serde_json::Value::Array(items)) = target {
            for item in items {
                golden_omit(item, rest);
            }
        }
    } else if let Some((parent, key)) = pointer.rsplit_once('/') {
        let target = if parent.is_empty() {
            Some(value)
        } else {
            value.pointer_mut(parent)
        };
        if let Some(serde_json::Value::Object(map)) = target {
            map.shift_remove(key);
        }
    }
}

/// Replace the random incident number of a FHIR write's failure
/// (`(incident 0123456789ab)`, `FH7.220`) with `<varies>`.
fn golden_incident(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => {
            let mark = "(incident ";
            if let Some(at) = text.find(mark) {
                let start = at + mark.len();
                let digits = text[start..]
                    .bytes()
                    .take_while(u8::is_ascii_hexdigit)
                    .count();
                if digits == 12 && text[start + digits..].starts_with(')') {
                    text.replace_range(start..start + digits, "<varies>");
                }
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(golden_incident),
        serde_json::Value::Object(map) => map.values_mut().for_each(golden_incident),
        _ => {}
    }
}

/// Replace the member at the JSON pointer `pointer` with `"<varies>"`; a
/// segment `*` stands for every element of an array.
fn golden_vary(value: &mut serde_json::Value, pointer: &str) {
    match pointer.split_once("/*") {
        Some((head, rest)) => {
            let target = if head.is_empty() {
                Some(value)
            } else {
                value.pointer_mut(head)
            };
            if let Some(serde_json::Value::Array(items)) = target {
                for item in items {
                    golden_vary(item, rest);
                }
            }
        }
        None => {
            if let Some(member) = value.pointer_mut(pointer) {
                *member = serde_json::Value::String("<varies>".into());
            }
        }
    }
}

/// `path` with each `{uuid:<table>}` replaced by the uuid of the table's
/// first row, `{uuid:<table>:<id>}` by that of the row `id`, and
/// `{UUID:…}` by the same in capitals. `uuid_of` gets `<table>` or
/// `<table>:<id>`.
fn golden_path(path: &str, mut uuid_of: impl FnMut(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some(start) = rest.find('{') {
        let end = rest[start..].find('}').expect("closing brace") + start;
        let (kind, row) = rest[start + 1..end].split_once(':').expect("{uuid:table}");
        let uuid = uuid_of(row);
        out.push_str(&rest[..start]);
        out.push_str(&if kind == "UUID" {
            uuid.to_ascii_uppercase()
        } else {
            uuid
        });
        rest = &rest[end + 1..];
    }
    out + rest
}

/// The golden fixtures (`golden/fixtures.sql`), shared with the recorder.
const GOLDEN_FIXTURES: &str = include_str!("../../golden/fixtures.sql");

/// The rows golden paths name, for [`golden_path`].
const GOLDEN_ROWS: [&str; 6] = [
    "facility",
    "facility:9701",
    "users:9601",
    "users:9602",
    "users:9603",
    "users:9604",
];

/// The documents' files under `site`, as `golden/configure.sh` writes them.
fn golden_files(site: &std::path::Path) {
    let documents = site.join("documents");
    for (pid, id) in [
        (9801, 9801),
        (9801, 9802),
        (9801, 9803),
        (9801, 9806),
        (9801, 9807),
        (9801, 9808),
        (9802, 9805),
    ] {
        let dir = documents.join(pid.to_string());
        std::fs::create_dir_all(&dir).expect("documents dir");
        let contents = if id == 9802 {
            "%PDF-1.4 synthetic\n".to_owned()
        } else {
            format!("Synthetic file {id}\n")
        };
        std::fs::write(dir.join(format!("gold-{id}")), contents).expect("document file");
    }
}

/// Load the fixtures and answer the uuid of each of [`GOLDEN_ROWS`]; missing
/// uuids are made first, as OpenEMR's services make them. Also the ids of
/// the facility rows that had none, for [`golden_uuids_back`].
/// The patient fixtures' uuids and address uses, as `golden/configure.sh`
/// sets them in OpenEMR.
const GOLDEN_PATIENT_UUIDS: &str = "\
    UPDATE patient_data SET uuid = ('00000000-0000-4000-8000-' || lpad(pid::text, 12, '0'))::uuid \
     WHERE pid BETWEEN 9801 AND 9809; \
    UPDATE patient_history SET uuid = ('00000000-0000-4000-9000-' || lpad(id::text, 12, '0'))::uuid \
     WHERE pid BETWEEN 9801 AND 9809; \
    UPDATE issue_encounter SET uuid = ('00000000-0000-4100-8000-' || lpad(id::text, 12, '0'))::uuid \
      WHERE pid BETWEEN 9801 AND 9809; \
    UPDATE form_encounter SET uuid = ('00000000-0000-4000-a000-' || lpad(id::text, 12, '0'))::uuid \
     WHERE pid BETWEEN 9801 AND 9809; \
    SELECT setval(pg_get_serial_sequence('form_encounter', 'id'), (SELECT max(id) FROM form_encounter)); \
    SELECT setval(pg_get_serial_sequence('forms', 'id'), (SELECT max(id) FROM forms)); \
    SELECT setval(pg_get_serial_sequence('form_soap', 'id'), (SELECT max(id) FROM form_soap)); \
    DELETE FROM uuid_mapping WHERE resource = 'Location' AND (\"table\" IN ('facility', 'users') \
      OR target_uuid IN ('00000000-0000-4000-8000-000000009801', '00000000-0000-4000-8000-000000009803')); \
    INSERT INTO uuid_mapping (uuid, resource, \"table\", target_uuid) VALUES \
    ('00000000-0000-4500-8000-000000009801', 'Location', 'patient_data', '00000000-0000-4000-8000-000000009801'), \
    ('00000000-0000-4500-8000-000000009803', 'Location', 'patient_data', '00000000-0000-4000-8000-000000009803'); \
    UPDATE person SET uuid = ('00000000-0000-4700-8000-' || lpad(id::text, 12, '0'))::uuid \
      WHERE id BETWEEN 9801 AND 9809; \
    UPDATE contact_telecom SET \"system\" = CASE id WHEN 9803 THEN 'email' ELSE 'phone' END, \
      \"use\" = CASE id WHEN 9802 THEN 'mobile' ELSE 'home' END WHERE id BETWEEN 9801 AND 9809; \
    UPDATE contact_address SET \"use\" = 'home' WHERE id IN (9807, 9808); \
    UPDATE care_teams SET uuid = ('00000000-0000-4600-8000-' || lpad(id::text, 12, '0'))::uuid \
      WHERE id BETWEEN 9801 AND 9809; \
    UPDATE care_teams SET date_updated = CASE id WHEN 9801 THEN TIMESTAMP '2025-07-01 09:00:00' \
      ELSE TIMESTAMP '2025-07-02 09:00:00' END WHERE id BETWEEN 9801 AND 9809; \
    UPDATE form_care_plan SET \"user\" = CASE WHEN id IN (9871, 9873) THEN 'gold_prac' ELSE '' END \
      WHERE id IN (9871, 9872, 9873, 9874); \
    UPDATE history_data SET uuid = ('00000000-0000-4300-8000-' || lpad(id::text, 12, '0'))::uuid \
     WHERE pid BETWEEN 9801 AND 9809; \
    DELETE FROM uuid_mapping WHERE \"table\" = 'history_data' AND target_uuid::text LIKE '00000000-0000-4300-8000-%'; \
    INSERT INTO uuid_mapping (uuid, resource, resource_path, \"table\", target_uuid, created) VALUES \
    ('00000000-0000-4400-8000-000000098010', 'Observation', 'category=social-history&code=72166-2', 'history_data', '00000000-0000-4300-8000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4400-8000-000000098011', 'Observation', 'category=social-history&code=401201003', 'history_data', '00000000-0000-4300-8000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4400-8000-000000098020', 'Observation', 'category=social-history&code=72166-2', 'history_data', '00000000-0000-4300-8000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4400-8000-000000098021', 'Observation', 'category=social-history&code=401201003', 'history_data', '00000000-0000-4300-8000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4400-8000-000000098030', 'Observation', 'category=social-history&code=72166-2', 'history_data', '00000000-0000-4300-8000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4400-8000-000000098031', 'Observation', 'category=social-history&code=401201003', 'history_data', '00000000-0000-4300-8000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4400-8000-000000098050', 'Observation', 'category=social-history&code=72166-2', 'history_data', '00000000-0000-4300-8000-000000009805', LOCALTIMESTAMP), \
    ('00000000-0000-4400-8000-000000098051', 'Observation', 'category=social-history&code=401201003', 'history_data', '00000000-0000-4300-8000-000000009805', LOCALTIMESTAMP); \
    UPDATE form_vitals SET uuid = ('00000000-0000-4000-b000-' || lpad(id::text, 12, '0'))::uuid \
     WHERE pid BETWEEN 9801 AND 9809; \
    DELETE FROM uuid_mapping WHERE \"table\" = 'form_vitals' AND target_uuid::text LIKE '00000000-0000-4000-b000-%'; \
    INSERT INTO uuid_mapping (uuid, resource, resource_path, \"table\", target_uuid, created) VALUES \
    ('00000000-0000-4200-8000-000000980100', 'Observation', 'category=vital-signs&code=85353-1', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980101', 'Observation', 'category=vital-signs&code=9279-1', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980102', 'Observation', 'category=vital-signs&code=8867-4', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980103', 'Observation', 'category=vital-signs&code=2708-6', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980104', 'Observation', 'category=vital-signs&code=59408-5', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980105', 'Observation', 'category=vital-signs&code=8310-5', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980106', 'Observation', 'category=vital-signs&code=8327-9', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980107', 'Observation', 'category=vital-signs&code=8302-2', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980108', 'Observation', 'category=vital-signs&code=9843-4', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980109', 'Observation', 'category=vital-signs&code=29463-7', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980110', 'Observation', 'category=vital-signs&code=39156-5', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980111', 'Observation', 'category=vital-signs&code=85354-9', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980112', 'Observation', 'category=vital-signs&code=8289-1', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980113', 'Observation', 'category=vital-signs&code=59576-9', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980114', 'Observation', 'category=vital-signs&code=77606-2', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980200', 'Observation', 'category=vital-signs&code=85353-1', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980201', 'Observation', 'category=vital-signs&code=9279-1', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980202', 'Observation', 'category=vital-signs&code=8867-4', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980203', 'Observation', 'category=vital-signs&code=2708-6', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980204', 'Observation', 'category=vital-signs&code=59408-5', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980205', 'Observation', 'category=vital-signs&code=8310-5', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980206', 'Observation', 'category=vital-signs&code=8327-9', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980207', 'Observation', 'category=vital-signs&code=8302-2', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980208', 'Observation', 'category=vital-signs&code=9843-4', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980209', 'Observation', 'category=vital-signs&code=29463-7', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980210', 'Observation', 'category=vital-signs&code=39156-5', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980211', 'Observation', 'category=vital-signs&code=85354-9', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980212', 'Observation', 'category=vital-signs&code=8289-1', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980213', 'Observation', 'category=vital-signs&code=59576-9', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980214', 'Observation', 'category=vital-signs&code=77606-2', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980300', 'Observation', 'category=vital-signs&code=85353-1', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980301', 'Observation', 'category=vital-signs&code=9279-1', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980302', 'Observation', 'category=vital-signs&code=8867-4', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980303', 'Observation', 'category=vital-signs&code=2708-6', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980304', 'Observation', 'category=vital-signs&code=59408-5', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980305', 'Observation', 'category=vital-signs&code=8310-5', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980306', 'Observation', 'category=vital-signs&code=8327-9', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980307', 'Observation', 'category=vital-signs&code=8302-2', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980308', 'Observation', 'category=vital-signs&code=9843-4', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980309', 'Observation', 'category=vital-signs&code=29463-7', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980310', 'Observation', 'category=vital-signs&code=39156-5', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980311', 'Observation', 'category=vital-signs&code=85354-9', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980312', 'Observation', 'category=vital-signs&code=8289-1', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980313', 'Observation', 'category=vital-signs&code=59576-9', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980314', 'Observation', 'category=vital-signs&code=77606-2', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980400', 'Observation', 'category=vital-signs&code=85353-1', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980401', 'Observation', 'category=vital-signs&code=9279-1', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980402', 'Observation', 'category=vital-signs&code=8867-4', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980403', 'Observation', 'category=vital-signs&code=2708-6', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980404', 'Observation', 'category=vital-signs&code=59408-5', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980405', 'Observation', 'category=vital-signs&code=8310-5', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980406', 'Observation', 'category=vital-signs&code=8327-9', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980407', 'Observation', 'category=vital-signs&code=8302-2', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980408', 'Observation', 'category=vital-signs&code=9843-4', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980409', 'Observation', 'category=vital-signs&code=29463-7', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980410', 'Observation', 'category=vital-signs&code=39156-5', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980411', 'Observation', 'category=vital-signs&code=85354-9', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980412', 'Observation', 'category=vital-signs&code=8289-1', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980413', 'Observation', 'category=vital-signs&code=59576-9', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980414', 'Observation', 'category=vital-signs&code=77606-2', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP); \
    SELECT setval(pg_get_serial_sequence('form_vitals', 'id'), (SELECT max(id) FROM form_vitals)); \
    SELECT setval(pg_get_serial_sequence('form_vital_details', 'id'), (SELECT max(id) FROM form_vital_details)); \
    UPDATE lists SET uuid = ('00000000-0000-4000-c000-' || lpad(id::text, 12, '0'))::uuid \
     WHERE pid BETWEEN 9801 AND 9809; \
    UPDATE lists SET \"user\" = 'gold_prac' WHERE id = 9801; \
    UPDATE lists SET \"user\" = 'nobody' WHERE id = 9804; \
    UPDATE lists SET \"user\" = 'gold_prac' WHERE id = 9805; \
    UPDATE lists SET \"user\" = '' WHERE id = 9807; \
    UPDATE lists SET reaction = 'nausea' WHERE id = 9803; \
    UPDATE immunizations SET uuid = ('00000000-0000-4000-e000-' || lpad(id::text, 12, '0'))::uuid \
     WHERE id BETWEEN 9801 AND 9899; \
    UPDATE drugs SET uuid = ('00000000-0000-4000-f000-' || lpad(drug_id::text, 12, '0'))::uuid \
     WHERE drug_id BETWEEN 9801 AND 9899; \
    UPDATE drugs SET last_updated = date_created + interval '5 minutes' WHERE drug_id BETWEEN 9801 AND 9899; \
    UPDATE users SET uuid = '00000000-0000-4001-8900-000000009601' WHERE id = 9601; \
    UPDATE drug_sales SET uuid = ('00000000-0000-4000-f100-' || lpad(sale_id::text, 12, '0'))::uuid \
     WHERE sale_id BETWEEN 9790 AND 9809; \
    UPDATE drug_sales SET \"user\" = CASE WHEN sale_id = 9792 THEN 'nobody' ELSE 'gold_prac' END \
     WHERE sale_id IN (9791, 9792, 9793); \
    UPDATE facility_user_ids SET uuid = ('00000000-0000-4000-f200-' || lpad(id::text, 12, '0'))::uuid \
     WHERE id BETWEEN 9801 AND 9809; \
    UPDATE facility_user_ids SET last_updated = CASE id WHEN 9802 THEN TIMESTAMP '2025-01-03 11:00:00' \
     ELSE date_created END WHERE id BETWEEN 9801 AND 9809; \
    UPDATE task SET uuid = ('00000000-0000-4000-f300-' || lpad(id::text, 12, '0'))::uuid \
     WHERE id BETWEEN 9801 AND 9809; \
    UPDATE task SET focus_uuid = '00000000-0000-4999-8000-000000009801' WHERE id = 9801; \
    UPDATE task SET owner_uuid = '00000000-0000-4001-8900-000000009601', \
      requester_uuid = '00000000-0000-4001-8900-000000009601' WHERE id = 9801; \
    UPDATE task SET part_of_uuid = '00000000-0000-4000-f300-000000009801' WHERE id = 9802; \
    UPDATE task_input SET value_uuid = '00000000-0000-4999-8000-000000009801' WHERE id = 9801; \
    UPDATE task SET last_modified = CASE id WHEN 9801 THEN TIMESTAMP '2025-03-02 10:00:00' \
      ELSE authored_on END WHERE id BETWEEN 9801 AND 9809; \
    UPDATE questionnaire_repository SET uuid = ('00000000-0000-4000-f400-' || lpad(id::text, 12, '0'))::uuid \
     WHERE id BETWEEN 9801 AND 9809; \
    UPDATE questionnaire_repository SET modified_date = CASE id WHEN 9801 THEN TIMESTAMP '2025-04-02 09:00:00' \
      ELSE created_date END WHERE id BETWEEN 9801 AND 9809; \
    UPDATE questionnaire_response SET uuid = ('00000000-0000-4000-f500-' || lpad(id::text, 12, '0'))::uuid \
     WHERE id BETWEEN 9801 AND 9809; \
    UPDATE questionnaire_response SET last_updated = CASE id WHEN 9801 THEN TIMESTAMP '2025-05-01 10:30:00' \
      ELSE create_time END WHERE id BETWEEN 9801 AND 9809; \
    DELETE FROM uuid_mapping WHERE resource = 'Group' AND target_uuid = '00000000-0000-4001-8900-000000009601'; \
    INSERT INTO uuid_mapping (uuid, resource, \"table\", target_uuid, created) VALUES \
     ('00000000-0000-4508-8000-000000009601', 'Group', 'users', '00000000-0000-4001-8900-000000009601', \
      '2025-01-02 10:00:00'); \
    UPDATE prescriptions SET uuid = ('00000000-0000-4001-8000-' || lpad(id::text, 12, '0'))::uuid WHERE id > 9800; \
    UPDATE prescriptions SET \"interval\" = 1 WHERE id = 9803; \
    UPDATE procedure_order SET uuid = ('00000000-0000-4002-8000-' || lpad(procedure_order_id::text, 12, '0'))::uuid \
        WHERE procedure_order_id > 9800; \
    UPDATE procedure_report SET uuid = ('00000000-0000-4002-9000-' || lpad(procedure_report_id::text, 12, '0'))::uuid \
        WHERE procedure_report_id > 9800; \
    UPDATE procedure_result SET uuid = ('00000000-0000-4002-a000-' || lpad(procedure_result_id::text, 12, '0'))::uuid \
        WHERE procedure_result_id > 9800; \
    UPDATE procedure_specimen SET uuid = ('00000000-0000-4002-c000-' || lpad(procedure_specimen_id::text, 12, '0'))::uuid \
        WHERE procedure_specimen_id BETWEEN 9801 AND 9809; \
    UPDATE procedure_specimen SET updated_at = TIMESTAMP '2025-06-10 10:00:00' \
        WHERE procedure_specimen_id BETWEEN 9801 AND 9809; \
    UPDATE form_clinical_notes SET uuid = ('00000000-0000-4002-e000-' || lpad(id::text, 12, '0'))::uuid, \
        \"user\" = CASE WHEN id IN (9801, 9804) THEN 'gold_prac' ELSE 'nobody' END WHERE id BETWEEN 9801 AND 9809; \
    UPDATE form_clinical_notes SET last_updated = date + TIME '10:00:00' \
        WHERE id BETWEEN 9801 AND 9809; \
    UPDATE documents SET uuid = ('00000000-0000-4002-f000-' || lpad(id::text, 12, '0'))::uuid \
        WHERE id BETWEEN 9786 AND 9809; \
    UPDATE form_observation SET uuid = ('00000000-0000-4003-8000-' || lpad(id::text, 12, '0'))::uuid, \
        \"user\" = CASE id WHEN 9804 THEN '' ELSE 'gold_prac' END WHERE id BETWEEN 9801 AND 9809; \
    UPDATE patient_treatment_intervention_preferences \
        SET uuid = ('00000000-0000-4003-9000-' || lpad(id::text, 12, '0'))::uuid WHERE id BETWEEN 9801 AND 9809; \
    UPDATE patient_care_experience_preferences \
        SET uuid = ('00000000-0000-4003-a000-' || lpad(id::text, 12, '0'))::uuid WHERE id BETWEEN 9801 AND 9809; \
    UPDATE form_history_sdoh SET uuid = ('00000000-0000-4003-d000-' || lpad(id::text, 12, '0'))::uuid \
        WHERE id BETWEEN 9801 AND 9809; \
    UPDATE form_history_sdoh SET updated_at = CASE id WHEN 9801 THEN TIMESTAMP '2025-11-02 09:00:00' \
        ELSE TIMESTAMP '2025-11-03 09:00:00' END WHERE id BETWEEN 9801 AND 9809; \
    DELETE FROM uuid_registry WHERE uuid IN (SELECT uuid FROM uuid_mapping WHERE \"table\" = 'form_history_sdoh'); \
    DELETE FROM uuid_mapping WHERE \"table\" = 'form_history_sdoh'; \
    INSERT INTO uuid_mapping (uuid, resource, resource_path, \"table\", target_uuid, created) VALUES \
      ('00000000-0000-4003-e000-000000009801', 'Observation', 'category=social-history&code=82810-3', 'form_history_sdoh', '00000000-0000-4003-d000-000000009801', CURRENT_TIMESTAMP(0)), \
      ('00000000-0000-4003-e000-000000009802', 'Observation', 'category=social-history&code=86645-9', 'form_history_sdoh', '00000000-0000-4003-d000-000000009801', CURRENT_TIMESTAMP(0)), \
      ('00000000-0000-4003-e000-000000009803', 'Observation', 'category=social-history&code=82810-3', 'form_history_sdoh', '00000000-0000-4003-d000-000000009802', CURRENT_TIMESTAMP(0)); \
    UPDATE procedure_providers SET uuid = ('00000000-0000-4002-b000-' || lpad(ppid::text, 12, '0'))::uuid \
        WHERE ppid > 9800; \
    UPDATE procedure_result SET \"range\" = '70-99' WHERE procedure_result_id = 9801; \
    UPDATE insurance_companies SET uuid = ('00000000-0000-4003-8000-' || lpad(id::text, 12, '0'))::uuid \
        WHERE id > 9850; \
    UPDATE employer_data SET uuid = ('00000000-0000-4004-8000-' || lpad(id::text, 12, '0'))::uuid \
        WHERE id > 9800; \
    UPDATE insurance_data SET uuid = ('00000000-0000-4005-8000-' || lpad(id::text, 12, '0'))::uuid \
        WHERE id > 9700; \
    SELECT setval(pg_get_serial_sequence('insurance_data', 'id'), (SELECT max(id) FROM insurance_data)); \
    SELECT setval(pg_get_serial_sequence('pnotes', 'id'), (SELECT max(id) FROM pnotes)); \
    SELECT setval(pg_get_serial_sequence('transactions', 'id'), (SELECT max(id) FROM transactions)); \
    UPDATE transactions SET uuid = ('00000000-0000-4002-d000-' || lpad(id::text, 12, '0'))::uuid \
      WHERE id IN (9801, 9802, 9803); \
    UPDATE insurance_companies SET last_updated = date_created + interval '5 minutes' \
        WHERE id > 9850; \
    SELECT setval(pg_get_serial_sequence('prescriptions', 'id'), (SELECT max(id) FROM prescriptions)); \
    UPDATE openemr_postcalendar_events SET uuid = ('00000000-0000-4000-d000-' || lpad(pc_eid::text, 12, '0'))::uuid \
     WHERE pc_eid BETWEEN 9801 AND 9899; \
    SELECT setval(pg_get_serial_sequence('openemr_postcalendar_events', 'pc_eid'), (SELECT max(pc_eid) FROM openemr_postcalendar_events)); \
    UPDATE lists SET modifydate = \"date\" + interval '5 minutes' WHERE pid BETWEEN 9801 AND 9809; \
    SELECT setval(pg_get_serial_sequence('lists', 'id'), (SELECT max(id) FROM lists)); \
    UPDATE contact_address SET \"use\" = 'old' WHERE id = 9801; \
    UPDATE contact_address SET \"use\" = 'home' WHERE id IN (9802, 9803, 9804); \
    SELECT setval(pg_get_serial_sequence('patient_data', 'id'), (SELECT max(id) FROM patient_data));";

async fn golden_uuids(
    pool: &sqlx::PgPool,
) -> (std::collections::HashMap<String, String>, Vec<i32>) {
    use openemr_db::records::{Table, fill_missing_uuids};
    others_gone(pool).await;
    sqlx::raw_sql(GOLDEN_FIXTURES)
        .execute(pool)
        .await
        .expect("fixtures");
    let unnamed: Vec<i32> = sqlx::query_scalar("SELECT id FROM facility WHERE uuid IS NULL")
        .fetch_all(pool)
        .await
        .expect("facility");
    sqlx::raw_sql(GOLDEN_PATIENT_UUIDS)
        .execute(pool)
        .await
        .expect("patient uuids");
    let mut conn = pool.acquire().await.expect("conn");
    for table in [Table::Facility, Table::Users] {
        fill_missing_uuids(&mut conn, table).await.expect("uuids");
    }
    let mut uuids = std::collections::HashMap::new();
    for row in GOLDEN_ROWS {
        let uuid: String = match row.split_once(':') {
            None => {
                sqlx::query_scalar("SELECT uuid::text FROM facility ORDER BY id LIMIT 1")
                    .fetch_one(&mut *conn)
                    .await
            }
            Some(("facility", id)) => {
                sqlx::query_scalar("SELECT uuid::text FROM facility WHERE id = $1")
                    .bind(id.parse::<i32>().expect("id"))
                    .fetch_one(&mut *conn)
                    .await
            }
            Some((_, id)) => {
                sqlx::query_scalar("SELECT uuid::text FROM users WHERE id = $1")
                    .bind(id.parse::<i64>().expect("id"))
                    .fetch_one(&mut *conn)
                    .await
            }
        }
        .expect("uuid");
        uuids.insert(row.to_owned(), uuid);
    }
    (uuids, unnamed)
}

/// The golden fixtures' rows, taken away again.
const GOLDEN_FIXTURES_GONE: &str = "DELETE FROM uuid_registry WHERE table_name = 'users' AND uuid IN \
           (SELECT uuid FROM users WHERE id BETWEEN 9601 AND 9604); \
         DELETE FROM uuid_registry WHERE table_name = 'users' AND uuid IN \
           (SELECT uuid FROM users WHERE lname IN ('Postgold', 'Telegold')); \
         DELETE FROM users WHERE lname IN ('Postgold', 'Telegold'); \
         DELETE FROM users WHERE id BETWEEN 9601 AND 9604; \
         DELETE FROM uuid_registry WHERE table_name = 'facility' AND uuid IN \
           (SELECT uuid FROM facility WHERE id > 3); \
         DELETE FROM facility WHERE id > 3; \
         DELETE FROM uuid_registry WHERE table_name = 'form_encounter' AND uuid IN \
           (SELECT uuid FROM form_encounter WHERE pid BETWEEN 9801 AND 9809); \
         DELETE FROM form_encounter WHERE pid BETWEEN 9801 AND 9809; \
         DELETE FROM forms WHERE pid BETWEEN 9801 AND 9809; \
         DELETE FROM form_soap WHERE pid BETWEEN 9801 AND 9809; \
         DELETE FROM uuid_registry WHERE table_name = 'form_vitals' AND uuid IN \
           (SELECT uuid FROM form_vitals WHERE pid BETWEEN 9801 AND 9809); \
         DELETE FROM form_vital_details WHERE form_id IN \
           (SELECT id FROM form_vitals WHERE pid BETWEEN 9801 AND 9809); \
         DELETE FROM form_vitals WHERE pid BETWEEN 9801 AND 9809; \
         DELETE FROM uuid_registry WHERE table_name = 'lists' AND uuid IN \
           (SELECT uuid FROM lists WHERE pid BETWEEN 9801 AND 9809); \
         DELETE FROM issue_encounter WHERE pid BETWEEN 9801 AND 9809; \
         DELETE FROM lists WHERE pid BETWEEN 9801 AND 9809; \
         DELETE FROM immunizations WHERE id BETWEEN 9801 AND 9899; \
         DELETE FROM drugs WHERE drug_id BETWEEN 9801 AND 9899; \
         DELETE FROM drug_inventory WHERE drug_id BETWEEN 9801 AND 9899; \
         DELETE FROM facility_user_ids WHERE id BETWEEN 9801 AND 9809; \
         DELETE FROM questionnaire_repository WHERE id BETWEEN 9801 AND 9809; \
         DELETE FROM questionnaire_response WHERE id BETWEEN 9801 AND 9809; \
         DELETE FROM form_questionnaire_assessments WHERE id BETWEEN 9801 AND 9809; \
         DELETE FROM task_input WHERE task_id BETWEEN 9801 AND 9809; \
         DELETE FROM task_output WHERE task_id BETWEEN 9801 AND 9809; \
         DELETE FROM task WHERE id BETWEEN 9801 AND 9809; \
         DELETE FROM uuid_mapping WHERE uuid = '00000000-0000-4508-8000-000000009601'; \
         DELETE FROM uuid_registry WHERE uuid IN (SELECT uuid FROM prescriptions WHERE id > 9800); \
         DELETE FROM prescriptions WHERE id > 9800; \
         DELETE FROM uuid_registry WHERE uuid IN (SELECT uuid FROM procedure_order WHERE procedure_order_id > 9800); \
         DELETE FROM procedure_specimen WHERE procedure_specimen_id BETWEEN 9801 AND 9809; \
         DELETE FROM form_clinical_notes WHERE id BETWEEN 9801 AND 9809; \
         DELETE FROM form_observation WHERE id BETWEEN 9801 AND 9809; \
         DELETE FROM uuid_mapping WHERE \"table\" = 'form_history_sdoh'; \
         DELETE FROM form_history_sdoh WHERE id BETWEEN 9801 AND 9809; \
         DELETE FROM patient_treatment_intervention_preferences WHERE id BETWEEN 9801 AND 9809; \
         DELETE FROM patient_care_experience_preferences WHERE id BETWEEN 9801 AND 9809; \
         DELETE FROM procedure_order WHERE procedure_order_id > 9800; \
         DELETE FROM uuid_registry WHERE uuid IN (SELECT uuid FROM procedure_report WHERE procedure_report_id > 9800); \
         DELETE FROM procedure_report WHERE procedure_report_id > 9800; \
         DELETE FROM uuid_registry WHERE uuid IN (SELECT uuid FROM procedure_result WHERE procedure_result_id > 9800); \
         DELETE FROM procedure_result WHERE procedure_result_id > 9800; \
         DELETE FROM uuid_registry WHERE uuid IN (SELECT uuid FROM procedure_providers WHERE ppid > 9800); \
         DELETE FROM procedure_providers WHERE ppid > 9800; \
         DELETE FROM procedure_order_code WHERE procedure_order_id > 9800; \
         DELETE FROM addresses WHERE foreign_id IN \
           (SELECT id FROM insurance_companies WHERE id > 9850 OR name LIKE 'Posted%'); \
         DELETE FROM phone_numbers WHERE foreign_id IN \
           (SELECT id FROM insurance_companies WHERE id > 9850 OR name LIKE 'Posted%'); \
         DELETE FROM uuid_registry WHERE uuid IN \
           (SELECT uuid FROM insurance_companies WHERE id > 9850 OR name LIKE 'Posted%'); \
         DELETE FROM insurance_companies WHERE id > 9850 OR name LIKE 'Posted%'; \
         DELETE FROM x12_partners WHERE id > 9850; \
         DELETE FROM categories_to_documents WHERE document_id IN \
           (SELECT id FROM documents WHERE id > 9800 OR foreign_id BETWEEN 9801 AND 9809); \
         DELETE FROM uuid_registry WHERE uuid IN \
           (SELECT uuid FROM documents WHERE id > 9800 OR foreign_id BETWEEN 9801 AND 9809); \
         DELETE FROM uuid_registry WHERE uuid IN \
           (SELECT drive_uuid FROM documents WHERE id > 9800 OR foreign_id BETWEEN 9801 AND 9809); \
         DELETE FROM documents WHERE id > 9800 OR foreign_id BETWEEN 9801 AND 9809; \
         DELETE FROM employer_data WHERE id > 9800 OR pid BETWEEN 9801 AND 9809; \
         DELETE FROM billing WHERE pid BETWEEN 9801 AND 9809; \
         DELETE FROM pnotes WHERE id > 9800 OR pid BETWEEN 9801 AND 9809; \
         DELETE FROM background_services WHERE name LIKE 'synthetic%'; \
         UPDATE background_services SET sort_order = 100, running = 0, lock_expires_at = NULL; \
         DELETE FROM lbt_data WHERE form_id IN \
           (SELECT id FROM transactions WHERE id > 9800 OR pid BETWEEN 9801 AND 9809); \
         DELETE FROM transactions WHERE id > 9800 OR pid BETWEEN 9801 AND 9809; \
         DELETE FROM drug_sales WHERE pid BETWEEN 9801 AND 9809; \
         DELETE FROM claims WHERE patient_id BETWEEN 9801 AND 9809; \
         DELETE FROM ar_activity WHERE pid BETWEEN 9801 AND 9809; \
         DELETE FROM uuid_registry WHERE uuid IN \
           (SELECT uuid FROM insurance_data WHERE id > 9800 OR pid BETWEEN 9801 AND 9809); \
         DELETE FROM insurance_data WHERE id > 9800 OR pid BETWEEN 9801 AND 9809; \
         DELETE FROM lists_medication WHERE id > 9800; \
         DELETE FROM codes WHERE id BETWEEN 9801 AND 9809; \
         DELETE FROM uuid_registry WHERE uuid IN \
           (SELECT uuid FROM openemr_postcalendar_events WHERE pc_eid > 9800); \
         DELETE FROM openemr_postcalendar_events WHERE pc_eid > 9800; \
         DELETE FROM patient_history WHERE pid BETWEEN 9801 AND 9809; \
         DELETE FROM contact_address WHERE contact_id BETWEEN 9801 AND 9809; \
         DELETE FROM contact_telecom WHERE contact_id BETWEEN 9801 AND 9809; \
         DELETE FROM contact_relation WHERE contact_id BETWEEN 9801 AND 9809; \
         DELETE FROM person WHERE id BETWEEN 9801 AND 9809; \
         DELETE FROM contact WHERE id BETWEEN 9801 AND 9809; \
         DELETE FROM addresses WHERE id BETWEEN 9801 AND 9809; \
         DELETE FROM uuid_registry WHERE table_name = 'patient_data' AND uuid IN \
           (SELECT uuid FROM patient_data WHERE pid BETWEEN 9801 AND 9809); \
         DELETE FROM patient_data WHERE pid BETWEEN 9801 AND 9809;";

/// Take back the uuids the replay gave the facility rows `unnamed`, and
/// the fixtures.
async fn golden_uuids_back(pool: &sqlx::PgPool, unnamed: &[i32]) {
    let taken: Vec<uuid::Uuid> =
        sqlx::query_scalar("UPDATE facility f SET uuid = NULL FROM facility o WHERE f.id = o.id AND f.id = ANY($1) RETURNING o.uuid")
            .bind(unnamed)
            .fetch_all(pool)
            .await
            .expect("uuids back");
    sqlx::query("DELETE FROM uuid_registry WHERE table_name = 'facility' AND uuid = ANY($1)")
        .bind(&taken)
        .execute(pool)
        .await
        .expect("registry");
    sqlx::raw_sql(GOLDEN_FIXTURES_GONE)
        .execute(pool)
        .await
        .expect("fixtures gone");
}

/// The uuid OpenEMR's database gives the row `row` (`<table>:<id>`), by
/// `golden/uuid.sh`.
fn golden_oracle_uuid(row: &str) -> String {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/uuid.sh");
    let out = std::process::Command::new(script)
        .args(row.split(':'))
        .output()
        .expect("golden/uuid.sh");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .expect("uuid")
        .trim()
        .to_owned()
}

/// A JSON body with its `{uuid:<table>:<id>}` rows named as
/// [`golden_path`] names them.
fn golden_json(case: &GoldenCase, body: Vec<u8>, uuid_of: impl FnMut(&str) -> String) -> Vec<u8> {
    let mut uuid_of = uuid_of;
    if case.json.is_none() {
        return body;
    }
    let text = String::from_utf8_lossy(&body);
    let mut out = String::new();
    let mut rest = text.as_ref();
    while let Some(start) = rest.find("{uuid:") {
        let end = rest[start..].find('}').expect("closing brace") + start;
        out.push_str(&rest[..start]);
        out.push_str(&uuid_of(&rest[start + 6..end]));
        rest = &rest[end + 1..];
    }
    (out + rest).into_bytes()
}

fn golden_request(case: &GoldenCase) -> (Vec<(String, String)>, Vec<u8>) {
    let (content, body) = golden_body(case);
    let mut headers: Vec<(String, String)> = content
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
    headers.extend(case.headers.iter().map(|(k, v)| (k.clone(), v.clone())));
    (headers, body)
}

fn golden_body(case: &GoldenCase) -> (Vec<(&'static str, String)>, Vec<u8>) {
    if let Some(upload) = &case.upload {
        return golden_multipart(upload);
    }
    match (&case.form, &case.json) {
        (Some(form), _) => (
            vec![(
                "content-type",
                "application/x-www-form-urlencoded".to_owned(),
            )],
            form.clone().into_bytes(),
        ),
        (None, Some(json)) => (
            vec![("content-type", "application/json".to_owned())],
            json.to_string().into_bytes(),
        ),
        (None, None) => case.raw_json.as_ref().map_or_else(
            || (Vec::new(), Vec::new()),
            |raw| {
                (
                    vec![("content-type", "application/json".to_owned())],
                    raw.clone().into_bytes(),
                )
            },
        ),
    }
}

/// Load the fixtures into the golden OpenEMR again (the write cases
/// change them), and get its staff token when a case needs one.
fn golden_recorder_setup() -> Option<String> {
    // The fixtures again, as the write cases change them.
    let configure = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/configure.sh");
    let out = std::process::Command::new(configure)
        .output()
        .expect("golden/configure.sh");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    golden_cases().iter().any(|c| c.auth.is_some()).then(|| {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/token.sh");
        let out = std::process::Command::new(script)
            .output()
            .expect("golden/token.sh");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout)
            .expect("token")
            .trim()
            .to_owned()
    })
}

/// Record each case against PHP OpenEMR at `OPENEMR_GOLDEN_URL`
/// (`golden/compose.yaml`), writing `<name>.json`.
#[tokio::test]
#[ignore = "needs OPENEMR_GOLDEN_URL, the golden OpenEMR"]
async fn golden_record() {
    use http_body_util::BodyExt as _;
    // Skipped, as the live tests are, when there is no oracle to record.
    let Ok(url) = std::env::var("OPENEMR_GOLDEN_URL") else {
        return;
    };
    let authority = url
        .strip_prefix("http://")
        .expect("an http:// URL")
        .trim_end_matches('/')
        .to_owned();
    let staff = golden_recorder_setup();
    for case in golden_cases() {
        let stream = tokio::net::TcpStream::connect(&authority)
            .await
            .expect("connect");
        let (mut sender, connection) =
            hyper::client::conn::http1::handshake(hyper_util::rt::TokioIo::new(stream))
                .await
                .expect("handshake");
        tokio::spawn(connection);
        let (headers, body) = golden_request(&case);
        let body = golden_json(&case, body, golden_oracle_uuid);
        let path = golden_path(&case.path, golden_oracle_uuid);
        let mut request = hyper::Request::builder()
            .method(case.method.as_str())
            .uri(&path)
            .header("host", &authority);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        if let (Some(_), Some(token)) = (&case.auth, &staff) {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let response = sender
            .send_request(
                request
                    .body(http_body_util::Full::new(axum::body::Bytes::from(body)))
                    .expect("request"),
            )
            .await
            .expect("response");
        let status = response.status().as_u16();
        let headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_owned(),
                    v.to_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        let body = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let answer = golden_answer(&case, status, &headers, &body);
        std::fs::write(
            format!("{}/{}.json", case.dir, case.name),
            serde_json::to_string_pretty(&answer).expect("json") + "\n",
        )
        .expect("write");
    }
}

/// Every suite's documented differences, merged by case name.
fn golden_documented() -> serde_json::Value {
    let mut documented = serde_json::Map::new();
    for suite in GOLDEN_SUITES {
        let text = std::fs::read_to_string(format!("{GOLDEN_ROOT}/{suite}/differences.json"))
            .unwrap_or_else(|_| "{}".into());
        let serde_json::Value::Object(map) = serde_json::from_str(&text).expect("differences")
        else {
            panic!("differences.json is an object");
        };
        for (name, list) in map {
            let entry = documented
                .entry(name)
                .or_insert_with(|| serde_json::json!([]));
            if let (Some(all), Some(more)) = (entry.as_array_mut(), list.as_array()) {
                all.extend(more.iter().cloned());
            }
        }
    }
    serde_json::Value::Object(documented)
}

/// The replay's staff token (`auth: "staff"`): the test user, made an
/// administrator as `golden/token.sh`'s user is, by the password grant.
async fn golden_staff(live: &Live) -> (String, String) {
    // The password grant is on only while the staff token is made, as
    // golden/token.sh does, so the discovery cases see it off.
    login_fixture(&live.pool).await;
    // An administrator, as golden/token.sh's user is (lists/default, AP6.28).
    exec(
        &live.pool,
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) SELECT id, 9450 FROM gacl_aro_groups WHERE value = $1",
        "admin",
    )
    .await;
    let (staff_client, staff) = api_token(live, GOLDEN_STAFF_SCOPE).await;
    sqlx::query("UPDATE globals SET gl_value = '0' WHERE gl_name = 'oauth_password_grant'")
        .execute(&live.pool)
        .await
        .expect("grant off");
    (staff_client, staff)
}

/// `AP6.95`: an upload larger than the 2 MiB a body is otherwise allowed
/// reaches the route.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_large_document_is_taken() {
    let live = Live::begin(&[("rest_api", "1"), ("oauth_password_grant", "1")]).await;
    let (staff_client, staff) = golden_staff(&live).await;
    let (_, unnamed) = golden_uuids(&live.pool).await;
    let upload = GoldenUpload {
        field: "document".to_owned(),
        name: "large.txt".to_owned(),
        content: "synthetic ".repeat(400_000),
    };
    let (headers, body) = golden_multipart(&upload);
    let request = Request::post("/apis/default/api/patient/9801/document?path=/ccd")
        .header(headers[0].0, &headers[0].1)
        .header("authorization", format!("Bearer {staff}"))
        .body(Body::from(body))
        .expect("request");
    let response = live.app.clone().oneshot(request).await.expect("response");
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("body");
    // Any other route keeps the service's limit.
    let request = Request::post("/apis/default/api/facility")
        .header("authorization", format!("Bearer {staff}"))
        .body(Body::from(vec![b' '; 4 << 20]))
        .expect("request");
    let other = live.app.clone().oneshot(request).await.expect("response");
    forget_staff(&live.pool, &staff_client).await;
    golden_uuids_back(&live.pool, &unnamed).await;
    live.finish().await;
    assert_eq!((status, body.as_ref()), (200, &b"true"[..]));
    assert_eq!(other.status().as_u16(), 413);
}

/// `AP6.137`: an upload refused at the commit is a "Server Error" and leaves
/// neither row nor file; the next one leaves both.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_upload_refused_at_the_commit_leaves_no_file() {
    const GONE: &str = "DROP TRIGGER IF EXISTS zz_refuse_late ON documents; \
                        DROP FUNCTION IF EXISTS zz_refuse_late();";
    const REFUSE: &str = "CREATE FUNCTION zz_refuse_late() RETURNS trigger LANGUAGE plpgsql \
         AS $$ BEGIN RAISE EXCEPTION 'synthetic'; END $$; \
         CREATE CONSTRAINT TRIGGER zz_refuse_late AFTER INSERT ON documents \
         DEFERRABLE INITIALLY DEFERRED FOR EACH ROW \
         WHEN (NEW.name = 'zz-late.txt') EXECUTE FUNCTION zz_refuse_late();";
    let live = Live::begin(&[("rest_api", "1"), ("oauth_password_grant", "1")]).await;
    let (staff_client, staff) = golden_staff(&live).await;
    let (_, unnamed) = golden_uuids(&live.pool).await;
    for sql in [GONE, REFUSE] {
        sqlx::raw_sql(sql).execute(&live.pool).await.expect("late");
    }
    let mut seen = Vec::new();
    for name in ["zz-late.txt", "zz-kept.txt"] {
        let (headers, body) = golden_multipart(&GoldenUpload {
            field: "document".to_owned(),
            name: name.to_owned(),
            content: "synthetic".to_owned(),
        });
        let request = Request::post("/apis/default/api/patient/9801/document?path=/ccd")
            .header(headers[0].0, &headers[0].1)
            .header("authorization", format!("Bearer {staff}"))
            .body(Body::from(body))
            .expect("request");
        let (status, _, _) = send(&live.app, request).await;
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM documents WHERE name = $1")
            .bind(name)
            .fetch_one(&live.pool)
            .await
            .expect("rows");
        let files = std::fs::read_dir(live.site.path().join("documents/9801"))
            .expect("the file was written")
            .count();
        seen.push((status.as_u16(), rows, files));
    }
    sqlx::raw_sql(GONE).execute(&live.pool).await.expect("gone");
    forget_staff(&live.pool, &staff_client).await;
    golden_uuids_back(&live.pool, &unnamed).await;
    live.finish().await;
    assert_eq!(seen, [(500, 0, 0), (200, 1, 1)]);
}

/// Replay each recorded case against this server: every difference MUST
/// be one `differences.json` documents, and each documented one MUST
/// still differ.
/// Remove the fixtures other live tests leave, which would show in the
/// recorded lists.
async fn others_gone(pool: &sqlx::PgPool) {
    for sql in [PROBLEMS_GONE, VISITS_GONE] {
        sqlx::raw_sql(sql)
            .execute(pool)
            .await
            .expect("others' fixtures gone");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn golden_oauth_matches_openemr() {
    let cases = golden_cases();
    let recorded = golden_recorded(&cases).expect("recorded answers");
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (staff_client, staff) = golden_staff(&live).await;
    let (uuids, unnamed) = golden_uuids(&live.pool).await;
    golden_files(live.site.path());
    let documented = golden_documented();
    let mut unexplained = Vec::new();
    let mut stale = Vec::new();
    for (case, mut expected) in cases.into_iter().zip(recorded) {
        let (headers, body) = golden_request(&case);
        let body = golden_json(&case, body, |table| uuids[table].clone());
        let path = golden_path(&case.path, |table| uuids[table].clone());
        let mut request = Request::builder().method(case.method.as_str()).uri(&path);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        if case.auth.is_some() {
            request = request.header("authorization", format!("Bearer {staff}"));
        }
        let response = live
            .app
            .clone()
            .oneshot(request.body(Body::from(body)).expect("request"))
            .await
            .expect("response");
        let status = response.status().as_u16();
        let headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_owned(),
                    v.to_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let mut actual = golden_answer(&case, status, &headers, &body);
        golden_set_aside(&case, &mut expected, &mut actual);
        let allowed: Vec<String> = [&documented["*"], &documented[&case.name]]
            .into_iter()
            .filter_map(serde_json::Value::as_array)
            .flatten()
            .filter_map(|d| d["part"].as_str().map(str::to_owned))
            .collect();
        let mut parts: Vec<(String, bool)> = vec![
            ("status".into(), expected["status"] != actual["status"]),
            ("body".into(), expected["body"] != actual["body"]),
        ];
        for name in GOLDEN_HEADERS {
            parts.push((
                format!("header:{name}"),
                expected["headers"][name] != actual["headers"][name],
            ));
        }
        for (part, differs) in parts {
            let documented_here = documented[&case.name]
                .as_array()
                .is_some_and(|list| list.iter().any(|d| d["part"] == part.as_str()));
            match (differs, allowed.contains(&part)) {
                (true, false) => {
                    let pick = |v: &serde_json::Value| match part.strip_prefix("header:") {
                        Some(name) => v["headers"][name].clone(),
                        None => v[part.as_str()].clone(),
                    };
                    unexplained.push(format!(
                        "{} {part}: OpenEMR {} / here {}",
                        case.name,
                        pick(&expected),
                        pick(&actual)
                    ));
                }
                (false, true) if documented_here => stale.push(format!("{} {part}", case.name)),
                _ => {}
            }
        }
    }
    forget_staff(&live.pool, &staff_client).await;
    golden_uuids_back(&live.pool, &unnamed).await;
    live.finish().await;
    assert!(
        unexplained.is_empty(),
        "undocumented differences:\n{}",
        unexplained.join("\n")
    );
    assert!(
        stale.is_empty(),
        "documented differences that no longer differ: {stale:?}"
    );
}
