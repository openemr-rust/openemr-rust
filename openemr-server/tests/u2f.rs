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

/// The live tests share the user and its key, so they take turns.
static USER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The user with one security key, and a server over them.
async fn fixture() -> (sqlx::PgPool, axum::Router, tempfile::TempDir) {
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

    (pool, app, site)
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_u2f_key_signs_in_through_webauthn() {
    let _turn = USER.lock().await;
    let (pool, app, _site) = fixture().await;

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

/// A form post to the authorization server from the same host and address.
fn form(path: &str, body: &str, cookies: &str) -> Request<Body> {
    let mut request = post(path, body, cookies);
    request.headers_mut().insert(
        header::CONTENT_TYPE,
        "application/x-www-form-urlencoded".parse().expect("value"),
    );
    request
}

async fn get(app: &axum::Router, path: &str, jar: &str) -> axum::response::Response {
    let request = Request::get(path)
        .header(header::HOST, HOST)
        .header(header::COOKIE, jar)
        .body(Body::empty())
        .expect("request");
    send(app, request).await
}

/// `jar` with the cookies `response` sets.
fn kept(jar: &str, response: &axum::response::Response) -> String {
    let new = cookies(response);
    if new.is_empty() { jar.to_owned() } else { new }
}

/// An application's request, signed in to with the password: the cookies and
/// what the sign-in page then reads.
async fn asked_for_the_key(app: &axum::Router) -> (String, serde_json::Value) {
    let registration = serde_json::json!({
        "client_name": "AC4 key test",
        "redirect_uris": ["https://app.example/cb"],
        "scope": "openid",
    });
    let registered = send(
        app,
        post(
            "/oauth2/default/registration",
            &registration.to_string(),
            "",
        ),
    )
    .await;
    let id = json(registered).await["client_id"]
        .as_str()
        .expect("id")
        .to_owned();
    let authorized = get(app, &format!("/oauth2/default/authorize?response_type=code&client_id={id}&scope=openid&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256"), "").await;
    let jar = cookies(&authorized);
    let state = get(app, "/oauth2/default/login/state", &jar).await;
    let jar = kept(&jar, &state);
    let token = json(state).await["csrf_token"]
        .as_str()
        .expect("token")
        .to_owned();
    let signed = send(
        app,
        form(
            "/oauth2/default/login",
            &format!(
                "username=ac67_kim&password=correct+horse&user_role=api&csrf_token_form={token}"
            ),
            &jar,
        ),
    )
    .await;
    assert_eq!(signed.status(), StatusCode::SEE_OTHER);
    let jar = kept(&jar, &signed);
    let state = get(app, "/oauth2/default/login/state", &jar).await;
    let jar = kept(&jar, &state);
    (jar, json(state).await)
}

/// The page's post of a key's answer.
fn key_post(jar: &str, page: &serde_json::Value, answered: &str) -> Request<Body> {
    let token = page["csrf_token"].as_str().expect("token");
    let answered = openemr_server::authorize::form_encode(answered);
    form(
        "/oauth2/default/login",
        &format!("user_role=api&mfa_type=U2F&mfa_token={answered}&csrf_token_form={token}"),
        jar,
    )
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_applications_sign_in_takes_a_security_key() {
    let _turn = USER.lock().await;
    let (pool, app, _site) = fixture().await;
    sqlx::query("DELETE FROM globals WHERE gl_name IN ('rest_api', 'site_addr_oath')")
        .execute(&pool)
        .await
        .expect("clear");
    sqlx::query("INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ('rest_api', 0, '1'), ('site_addr_oath', 0, $1)")
        .bind(APP_ID)
        .execute(&pool)
        .await
        .expect("globals");

    let (jar, page) = asked_for_the_key(&app).await;
    assert_eq!(
        (page["step"].as_str(), &page["totp"]),
        (Some("code"), &serde_json::json!(false)),
        "AC4.183: {page}"
    );
    assert_eq!(page["u2f"]["app_id"], APP_ID);
    let challenge = page["u2f"]["challenge"].as_str().expect("challenge");

    // Refused: not JSON, and a counter that has not moved on (AC4.103).
    let mut jar = jar;
    for answered in [
        "not json".to_owned(),
        serde_json::to_string(&answer(challenge, 4)).expect("json"),
    ] {
        let refused = send(&app, key_post(&jar, &page, &answered)).await;
        assert_eq!(refused.status(), StatusCode::SEE_OTHER);
        jar = kept(&jar, &refused);
        let state = get(&app, "/oauth2/default/login/state", &jar).await;
        jar = kept(&jar, &state);
        let again = json(state).await;
        assert_eq!(again["message"], "Sorry, Invalid code!", "{answered}");
        assert_eq!(again["step"], "code");
    }
    let counted: Option<i64> =
        sqlx::query_scalar("SELECT mfa_fail_counter FROM users_secure WHERE id = 9403")
            .fetch_one(&pool)
            .await
            .expect("counter");
    assert_eq!(counted, Some(2), "each refusal counts");

    let good = serde_json::to_string(&answer(challenge, 5)).expect("json");
    let ok = send(&app, key_post(&jar, &page, &good)).await;
    assert_eq!(ok.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        ok.headers()["location"],
        "https://emr.example.test/oauth2/default/scope-authorize-confirm",
        "AC4.106"
    );

    for sql in [
        "DELETE FROM oauth_clients WHERE client_name = 'AC4 key test'",
        "DELETE FROM globals WHERE gl_name IN ('rest_api', 'site_addr_oath')",
    ] {
        sqlx::query(sql).execute(&pool).await.expect("cleanup");
    }
    sqlx::raw_sql(CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
}
