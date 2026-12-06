//! Signing in with an OpenEMR U2F key through WebAuthn (`AC4.67`). The live
//! test needs `OPENEMR_TEST_DATABASE_URL`; it commits, so it uses its own
//! user and address and removes them again.

use std::net::SocketAddr;

use axa::config::Config;
use axa::{AppContext, Environment};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use openemr_auth::u2f::{Assertion, Registration};
use openemr_auth::{Algorithm, Policy, hash};
use openemr_db::site_keys::SiteKeys;
use openemr_server::auth::{Challenge, Signed, session_options, store};
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use sha2::{Digest as _, Sha256};
use tower::ServiceExt as _;

const HOST: &str = "emr.example.test";
const APP_ID: &str = "https://emr.example.test";

const CLEANUP: &str = "
DELETE FROM login_mfa_registrations WHERE user_id = 9403;
DELETE FROM users_secure WHERE id = 9403;
DELETE FROM users WHERE id = 9403;
DELETE FROM groups WHERE \"user\" = 'ac67_kim';
DELETE FROM gacl_groups_aro_map WHERE aro_id = 9403;
DELETE FROM gacl_aro WHERE id = 9403;
DELETE FROM ip_tracking WHERE ip_string = '192.0.2.67';
";

const FIXTURE: &str = "
INSERT INTO users (id, username, active) VALUES (9403, 'ac67_kim', 1);
INSERT INTO groups (name, \"user\") VALUES ('Default', 'ac67_kim');
INSERT INTO gacl_aro (id, section_value, value, name) VALUES (9403, 'users', 'ac67_kim', 'Kim');
INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (13, 9403);
INSERT INTO users_secure (id, username, last_update_password) VALUES (9403, 'ac67_kim', LOCALTIMESTAMP(0));
";

fn key() -> SigningKey {
    SigningKey::from_slice(&[0x5a; 32]).expect("key")
}

fn registration() -> Registration {
    Registration {
        key_handle: URL_SAFE_NO_PAD.encode(b"kim's key"),
        public_key: STANDARD.encode(key().verifying_key().to_sec1_point(false).as_bytes()),
        certificate: String::new(),
        counter: 4,
    }
}

fn post(path: &str, body: &str, cookies: &str) -> Request<Body> {
    let mut request = Request::post(path)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::HOST, HOST)
        .header(header::COOKIE, cookies)
        .body(Body::from(body.to_owned()))
        .expect("request");
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([192, 0, 2, 67], 40_000))));
    request
}

async fn send(app: &axum::Router, request: Request<Body>) -> axum::response::Response {
    app.clone().oneshot(request).await.expect("response")
}

fn cookies(response: &axum::response::Response) -> String {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok()?.split(';').next())
        .collect::<Vec<_>>()
        .join("; ")
}

async fn json(response: axum::response::Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    serde_json::from_slice(&bytes).expect("json")
}

/// What a browser sends from `navigator.credentials.get` with the `appid`
/// extension, the key signing `counter`.
fn answer(challenge: &str, counter: u32) -> Assertion {
    let client =
        format!(r#"{{"type":"webauthn.get","challenge":"{challenge}","origin":"{APP_ID}"}}"#);
    let mut data = Sha256::digest(APP_ID.as_bytes()).to_vec();
    data.push(0x01);
    data.extend_from_slice(&counter.to_be_bytes());
    let mut message = data.clone();
    message.extend_from_slice(&Sha256::digest(client.as_bytes()));
    let signature: Signature = key().sign(&message);
    Assertion {
        key_handle: registration().key_handle,
        client_data_json: URL_SAFE_NO_PAD.encode(client),
        authenticator_data: URL_SAFE_NO_PAD.encode(data),
        signature: URL_SAFE_NO_PAD.encode(signature.to_der().as_bytes()),
    }
}

async fn held(app: &axum::Router) -> (String, Challenge) {
    let response = send(
        app,
        post(
            "/auth/login",
            r#"{"username":"ac67_kim","password":"correct horse"}"#,
            "",
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let jar = cookies(&response);
    let challenge: Challenge = serde_json::from_value(json(response).await).expect("challenge");
    (jar, challenge)
}

fn respond(jar: &str, challenge: &Challenge, assertion: &Assertion) -> Request<Body> {
    let body = serde_json::json!({ "challenge_id": challenge.challenge_id, "u2f": assertion });
    post("/auth/mfa", &body.to_string(), jar)
}

/// The log rows for Kim's refused counter; log rows are kept between runs.
async fn counter_too_low(pool: &sqlx::PgPool) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM log WHERE event = 'mfa' AND \"user\" = 'ac67_kim' AND success = 0
         AND convert_from(decode(comments, 'base64'), 'UTF8') LIKE '%U2F Key Authentication error: Counter too low.'",
    )
    .fetch_one(pool)
    .await
    .expect("log")
}

async fn stored(pool: &sqlx::PgPool) -> String {
    sqlx::query_scalar("SELECT var1 FROM login_mfa_registrations WHERE user_id = 9403")
        .fetch_one(pool)
        .await
        .expect("var1")
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_u2f_key_signs_in_through_webauthn() {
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
        bcrypt_cost: None,
        argon2_memory: None,
        argon2_time: None,
        argon2_threads: None,
        sha512_rounds: 100_000,
    };
    sqlx::query("UPDATE users_secure SET password = $1 WHERE id = 9403")
        .bind(hash(&policy, "correct horse").expect("hash"))
        .execute(&pool)
        .await
        .expect("password");
    sqlx::query("INSERT INTO login_mfa_registrations (user_id, name, method, var1) VALUES (9403, 'Kim key', 'U2F', $1)")
        .bind(registration().to_php_json())
        .execute(&pool)
        .await
        .expect("registration");
    let site = tempfile::tempdir().expect("site");
    let config = Config::from_lookup(&Environment::Test, &openemr_server::defaults(), |_| None)
        .expect("config");
    let sessions = store(
        pool.clone(),
        session_options(&|_| None, false, 7200).expect("options"),
        SiteKeys::new(site.path()),
    )
    .await
    .expect("store");
    let app = openemr_server::router(
        AppContext::new(Environment::Test, pool.clone(), config),
        None,
        Some(&sessions),
    )
    .expect("router");

    // The challenge names the key and OpenEMR's app id.
    let (jar, challenge) = held(&app).await;
    assert_eq!(challenge.methods, ["U2F"]);
    let request = challenge.u2f.clone().expect("a U2F request");
    assert_eq!(request.app_id, APP_ID);
    assert_eq!(request.key_handles, [registration().key_handle]);
    assert_eq!(
        URL_SAFE_NO_PAD
            .decode(&request.challenge)
            .expect("b64")
            .len(),
        32
    );

    // A counter that has not moved on is refused, logged, and counted.
    let before = counter_too_low(&pool).await;
    let refused = send(
        &app,
        respond(&jar, &challenge, &answer(&request.challenge, 4)),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        json(refused).await["detail"],
        "U2F Key Authentication error"
    );
    assert_eq!(counter_too_low(&pool).await, before + 1);
    let counted: Option<i64> =
        sqlx::query_scalar("SELECT mfa_fail_counter FROM users_secure WHERE id = 9403")
            .fetch_one(&pool)
            .await
            .expect("counter");
    assert_eq!(counted, Some(1));

    // A good answer signs in, storing the counter as PHP would.
    let good = answer(&request.challenge, 5);
    let ok = send(&app, respond(&jar, &challenge, &good)).await;
    assert_eq!(ok.status(), StatusCode::OK);
    let signed: Signed = serde_json::from_value(json(ok).await).expect("signed");
    assert_eq!(signed.username, "ac67_kim");
    assert_eq!(
        stored(&pool).await,
        Registration {
            counter: 5,
            ..registration()
        }
        .to_php_json()
    );

    // The same answer to a new sign-in is refused: another challenge.
    let (jar, challenge) = held(&app).await;
    let replay = send(&app, respond(&jar, &challenge, &good)).await;
    assert_eq!(replay.status(), StatusCode::UNPROCESSABLE_ENTITY);

    sqlx::raw_sql(CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
}
