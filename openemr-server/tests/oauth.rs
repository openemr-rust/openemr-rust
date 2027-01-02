//! Discovery (`AC4.79`, `AC4.80`) and live API tests on private sites (`W0.46`).

mod common;
use common::Database;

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
    let (_database, pool) = Database::create().await;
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
    let (_database, pool) = Database::create().await;
    set(&pool, &[("rest_api", "1")]).await;
    sqlx::query("DELETE FROM keys WHERE name IN ('oauth2key', 'oauth2passphrase')")
        .execute(&pool)
        .await
        .expect("clear keys");
    // The site keys this test's new site makes in `keys`, to remove after.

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
    let (_database, pool) = Database::create().await;
    set(
        &pool,
        &[
            ("rest_fhir_api", "1"),
            ("site_addr_oath", "https://emr.example"),
            ("rest_system_scopes_api", "1"),
        ],
    )
    .await;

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
}

/// A private site and its disposable database (`W0.46`).
struct Live {
    pool: sqlx::PgPool,
    app: axum::Router,
    site: tempfile::TempDir,
    _database: Database,
}

impl Live {
    async fn begin(values: &[(&str, &str)]) -> Self {
        use openemr_db::site_keys::SiteKeys;
        use openemr_server::auth::{session_options, store};

        let (database, pool) = Database::create().await;
        set(&pool, values).await;
        let site = tempfile::tempdir().expect("site");
        let options = session_options(&|_| None, false, 7200).expect("options");
        let sessions = store(pool.clone(), options, SiteKeys::new(site.path()))
            .await
            .expect("store");
        let app = app_with_site(&pool, &sessions);
        Self {
            pool,
            app,
            site,
            _database: database,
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
    grants_and_addresses(&live, &id, &request, &assertion).await;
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

/// A client not registered for the grant is refused, and so is an address
/// sent as a list; one of the client's own is accepted.
async fn grants_and_addresses(
    live: &Live,
    id: &str,
    request: &dyn Fn(&str) -> String,
    assertion: &dyn Fn(&str) -> String,
) {
    let (pool, app) = (&live.pool, &live.app);
    let grants = "UPDATE oauth_clients SET grant_types = $2 WHERE client_id = $1";
    let registered_for = |grant: &'static str| sqlx::query(grants).bind(id).bind(grant);
    registered_for("authorization_code")
        .execute(pool)
        .await
        .expect("another grant");
    let (status, body) = token_answer(app, &request(&assertion("g1"))).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("unauthorized_client")),
        "{body}"
    );
    registered_for("client_credentials")
        .execute(pool)
        .await
        .expect("the grant again");
    let listed = format!("{}&redirect_uri%5B%5D=x", request(&assertion("g2")));
    let (status, body) = token_answer(app, &listed).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_request")),
        "{body}"
    );
    let own = format!(
        "{}&redirect_uri=https%3A%2F%2Fapp.example%2Fcb",
        request(&assertion("g3"))
    );
    let (status, body) = token_answer(app, &own).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // A `client_id` beside the assertion names the same client.
    let another = format!("{}&client_id=another", request(&assertion("g4")));
    let (status, body) = token_answer(app, &another).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("invalid_client")),
        "{body}"
    );
    let same = format!("{}&client_id={id}", request(&assertion("g5")));
    let (status, body) = token_answer(app, &same).await;
    assert_eq!(status, StatusCode::OK, "{body}");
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
}

/// A staff token for the standard API (`AP6.12`): the client's id and the
/// access token, by the password grant.
/// What [`api_token`]'s client registers; each token asks for some.
const STAFF_SCOPES: &str = "openid offline_access launch/patient api:oemr user/patient.read user/background_service.rs \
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

#[path = "oauth/export.rs"]
mod export;
#[path = "oauth/golden.rs"]
mod golden;
#[path = "oauth/reads.rs"]
mod reads;
#[path = "oauth/writes.rs"]
mod writes;
