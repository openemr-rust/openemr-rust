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
    assert_eq!(patient_id.len(), 43, "32 bytes, unpadded base64url");
    let uri = body["registration_client_uri"].as_str().expect("uri");
    assert!(
        uri.starts_with("https://emr.example/oauth2/default/client/"),
        "{uri}"
    );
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

    // Without a name the insert fails: league's server_error.
    let (status, _, body) = post_json(
        &app,
        path,
        &serde_json::json!({"scope": "openid", "redirect_uris": ["https://a.example"]}),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body["error"], "server_error");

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

/// A live router on a new site, with the OAuth 2 globals set; `finish`
/// puts the globals back and removes the keys the site made.
struct Live {
    pool: sqlx::PgPool,
    app: axum::Router,
    saved: Vec<(String, i32, String)>,
    before: Vec<String>,
    _site: tempfile::TempDir,
}

impl Live {
    async fn begin(values: &[(&str, &str)]) -> Self {
        use openemr_db::site_keys::SiteKeys;
        use openemr_server::auth::{session_options, store};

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
            _site: site,
        }
    }

    async fn finish(self) {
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
