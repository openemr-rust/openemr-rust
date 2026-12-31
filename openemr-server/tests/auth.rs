//! Signing in and out through the service (`AC4.41`–`AC4.46`).
//! Uses a private database for each test (W0.46).

mod common;
use common::Database;

use std::net::SocketAddr;

use axa::config::Config;
use axa::{AppContext, Environment};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use openemr_auth::cryptogen::{KeyPair, encrypt};
use openemr_auth::totp::{PERIOD, base32_decode, code};
use openemr_auth::{Algorithm, Policy, hash};
use openemr_db::site_keys::SiteKeys;
use openemr_server::auth::{
    AclAnswer, CODE_REFUSED, CSRF_HEADER, Challenge, Signed, session_options, store,
};
use openemr_server::mfa::{RegistrationView, Registrations, TotpStart};
use tower::ServiceExt as _;

const FIXTURE: &str = "
INSERT INTO users (id, username, active) VALUES (9401, 'ac4_tess', 1);
INSERT INTO groups (name, \"user\") VALUES ('Default', 'ac4_tess');
INSERT INTO gacl_aro (id, section_value, value, name) VALUES (9401, 'users', 'ac4_tess', 'Tess');
INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (13, 9401);
INSERT INTO users_secure (id, username, last_update_password) VALUES (9401, 'ac4_tess', LOCALTIMESTAMP(0));
INSERT INTO users (id, username, active) VALUES (9402, 'ac4_mia', 1);
INSERT INTO groups (name, \"user\") VALUES ('Default', 'ac4_mia');
INSERT INTO users_secure (id, username, last_update_password) VALUES (9402, 'ac4_mia', LOCALTIMESTAMP(0));
INSERT INTO gacl_aro (id, section_value, value, name) VALUES (9402, 'users', 'ac4_mia', 'Mia');
INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (13, 9402);
";

/// Mia's TOTP secret (AC4.60): RFC 6238's test key in base32.
const MIA_SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

fn peer() -> ConnectInfo<SocketAddr> {
    ConnectInfo(SocketAddr::from(([192, 0, 2, 44], 50_000)))
}

fn post_json(path: &str, body: &str, cookies: &str) -> Request<Body> {
    let mut request = Request::post(path)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::COOKIE, cookies)
        .body(Body::from(body.to_owned()))
        .expect("request");
    request.extensions_mut().insert(peer());
    request
}

/// The `name=value` pairs a response sets, as a `Cookie` header.
fn cookies(response: &axum::response::Response) -> String {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|v| v.split(';').next())
        .collect::<Vec<_>>()
        .join("; ")
}

async fn body(response: axum::response::Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("body");
    serde_json::from_slice(&bytes).expect("json")
}

#[test]
fn the_session_migration_is_axas_table() {
    let migration = include_str!("../../openemr-db/migrations/20261205000800_sessions.sql");
    let table = axa_web_session::postgres_table_sql(openemr_server::auth::SESSION_TABLE);
    assert!(migration.contains(&format!("{table};")), "{table}");
}

#[test]
fn production_needs_two_good_keys_and_never_quotes_them() {
    let key = |b: u8| base64::Engine::encode(&base64::engine::general_purpose::STANDARD, [b; 64]);
    let (a, b) = (key(1), key(2));
    let both = |name: &str| match name {
        "OPENEMR_SESSION_SIGNING_KEY" => Some(a.clone()),
        "OPENEMR_SESSION_DATABASE_KEY" => Some(b.clone()),
        _ => None,
    };
    assert!(session_options(&both, true, 7200).is_ok());
    assert!(
        session_options(&|_| None, false, 7200).is_ok(),
        "development without keys"
    );
    let none = session_options(&|_| None, true, 7200).unwrap_err();
    assert!(none.contains("OPENEMR_SESSION_SIGNING_KEY"), "{none}");
    let keys = |value: &str| {
        let value = value.to_owned();
        move |name: &str| {
            matches!(
                name,
                "OPENEMR_SESSION_SIGNING_KEY" | "OPENEMR_SESSION_DATABASE_KEY"
            )
            .then(|| value.clone())
        }
    };
    let same = keys(&a);
    let error = session_options(&same, true, 7200).unwrap_err();
    assert!(!error.contains(&a), "never quotes a key: {error}");
    assert!(
        !error.contains("_FILE"),
        "checked equality, not _FILE: {error}"
    );
    let short = keys("c2hvcnQ=");
    assert!(session_options(&short, true, 7200).is_err());
    let bad = keys("not base64!");
    assert!(
        session_options(&bad, false, 7200)
            .unwrap_err()
            .contains("not base64")
    );
}

/// A physician (group `doc`) may write demographics, may not administer,
/// and must be signed in to ask (AC4.47, AC4.48).
async fn assert_acl(app: &axum::Router, jar: &str) {
    for (path, expected) in [
        ("/auth/acl/patients/demo?return=write", true),
        ("/auth/acl/patients/demo", true),
        ("/auth/acl/admin/super", false),
        ("/auth/acl/admin/users?return=write", false),
    ] {
        let response = send(app, get_with(path, jar)).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let answer: AclAnswer = serde_json::from_value(body(response).await).expect("answer");
        assert_eq!(answer.allowed, expected, "{path}");
    }
    let anonymous = send(app, get_with("/auth/acl/patients/demo", "")).await;
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);
}

/// Changing one's own password needs the token and the current password
/// (AC4.54).
async fn assert_password_change(app: &axum::Router, jar: &str, token: &str) {
    let body_of = |current: &str, new: &str| {
        format!(r#"{{"current_password":"{current}","new_password":"{new}"}}"#)
    };
    let no_token = send(
        app,
        post_json(
            "/auth/password",
            &body_of("correct horse", "Correct-horse-9"),
            jar,
        ),
    )
    .await;
    assert_eq!(no_token.status(), StatusCode::FORBIDDEN);
    let with = |body: String| {
        let mut request = post_json("/auth/password", &body, jar);
        request
            .headers_mut()
            .insert(CSRF_HEADER, token.parse().expect("header"));
        request
    };
    let wrong = send(app, with(body_of("nope", "Correct-horse-9"))).await;
    assert_eq!(wrong.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body(wrong).await["detail"], "Incorrect password!");
    let ok = send(app, with(body_of("correct horse", "Correct-horse-9"))).await;
    assert_eq!(ok.status(), StatusCode::NO_CONTENT);
}

/// A router with sessions over the test database, and the fixture user.
async fn live_app() -> (Database, axum::Router, sqlx::PgPool, tempfile::TempDir) {
    let (database, pool) = Database::create().await;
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
    sqlx::query("UPDATE users_secure SET password = $1 WHERE id IN (9401, 9402)")
        .bind(hash(&policy, "correct horse").expect("hash"))
        .execute(&pool)
        .await
        .expect("password");
    let site = site_with_mias_secret(&pool).await;
    (database, replica(&pool, &site).await, pool, site)
}

/// One server over the database `pool` and the files of `site`.
async fn replica(pool: &sqlx::PgPool, site: &tempfile::TempDir) -> axum::Router {
    let config = Config::from_lookup(&Environment::Test, &openemr_server::defaults(), |_| None)
        .expect("config");
    let options = session_options(&|_| None, false, 7200).expect("options");
    let sessions = store(pool.clone(), options, SiteKeys::new(site.path()))
        .await
        .expect("store");
    openemr_server::router(
        AppContext::new(Environment::Test, pool.clone(), config),
        None,
        Some(&sessions),
    )
    .expect("router")
}

/// A site with version 5 keys, kept apart from the version 7 keys other
/// tests make, and Mia's secret encrypted under them.
async fn site_with_mias_secret(pool: &sqlx::PgPool) -> tempfile::TempDir {
    let site = tempfile::tempdir().expect("tempdir");
    let methods = site.path().join("documents/logs_and_misc/methods");
    std::fs::create_dir_all(&methods).expect("methods");
    let database = KeyPair {
        encryption: vec![0x71; 32],
        authentication: vec![0x72; 32],
    };
    let drive = KeyPair {
        encryption: vec![0x73; 32],
        authentication: vec![0x74; 32],
    };
    let five = |value: String| value.replacen("007", "005", 1);
    for (name, key) in [
        ("fivea", &database.encryption),
        ("fiveb", &database.authentication),
    ] {
        sqlx::query("INSERT INTO keys (name, value) VALUES ($1, $2)")
            .bind(name)
            .bind(base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD,
                key,
            ))
            .execute(pool)
            .await
            .expect("key");
    }
    std::fs::write(
        methods.join("fivea"),
        five(encrypt(&drive.encryption, &database).expect("a")),
    )
    .expect("write");
    std::fs::write(
        methods.join("fiveb"),
        five(encrypt(&drive.authentication, &database).expect("b")),
    )
    .expect("write");
    sqlx::query("INSERT INTO login_mfa_registrations (user_id, name, method, var1) VALUES (9402, 'phone', 'TOTP', $1)")
        .bind(five(encrypt(MIA_SECRET.as_bytes(), &drive).expect("secret")))
        .execute(pool)
        .await
        .expect("registration");
    site
}

/// A page's requests come together, and none of them ends the session
/// (AC4.191).
async fn assert_requests_at_once(app: &axum::Router, jar: &str) {
    for round in 0..5 {
        let sent: Vec<_> = (0..8)
            .map(|_| {
                let (app, request) = (app.clone(), get_with("/auth/session", jar));
                tokio::spawn(async move { send(&app, request).await.status() })
            })
            .collect();
        for one in sent {
            assert_eq!(one.await.expect("task"), StatusCode::OK, "round {round}");
        }
    }
    assert_eq!(
        send(app, get_with("/auth/session", jar)).await.status(),
        StatusCode::OK
    );
}

/// `AC4.191`: a request still running when the same browser signs in again,
/// here or on another replica, leaves the new session's cookies alone.
async fn assert_a_late_answer_keeps_the_new_session(
    app: &axum::Router,
    elsewhere: &axum::Router,
    pool: &sqlx::PgPool,
) {
    sqlx::raw_sql(
        "INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ('rest_api', 0, '1')
         ON CONFLICT (gl_name, gl_index) DO UPDATE SET gl_value = '1'",
    )
    .execute(pool)
    .await
    .expect("rest_api on");
    let (old, _) = tess_signs_in(app, pool).await;
    // The patient list waits for this lock; signing in does not.
    let mut lock = pool.begin().await.expect("begin");
    sqlx::raw_sql("LOCK TABLE patient_data IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *lock)
        .await
        .expect("lock");
    let late = tokio::spawn({
        let (app, request) = (app.clone(), get_with("/apis/default/api/patient", &old));
        async move { send(&app, request).await }
    });
    let waits = async || {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE NOT granted AND relation = 'patient_data'::regclass
               AND database = (SELECT oid FROM pg_database WHERE datname = current_database()))",
        )
        .fetch_one(pool)
        .await
        .expect("locks")
    };
    while !waits().await {
        assert!(!late.is_finished(), "the list did not wait");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let again = post_json(
        "/auth/login",
        r#"{"username":"ac4_tess","password":"Correct-horse-9"}"#,
        &old,
    );
    let signed = send(elsewhere, again).await;
    assert_eq!(signed.status(), StatusCode::OK);
    let new = cookies(&signed);
    lock.rollback().await.expect("rollback");
    let late = late.await.expect("task");
    let cleared: Vec<_> = late
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter(|v| v.contains("Max-Age=0"))
        .collect();
    assert!(cleared.is_empty(), "{cleared:?}");
    assert_eq!(
        send(app, get_with("/auth/session", &new)).await.status(),
        StatusCode::OK
    );
}

async fn listed(app: &axum::Router, jar: &str) -> Vec<RegistrationView> {
    let response = send(app, get_with("/auth/mfa/registrations", jar)).await;
    serde_json::from_value::<Registrations>(body(response).await)
        .expect("list")
        .registrations
}

async fn logouts(pool: &sqlx::PgPool, comment: &str, success: i16) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM log WHERE event = 'logout' AND \"user\" = 'ac4_tess' AND success = $1
         AND convert_from(decode(comments, 'base64'), 'UTF8') = $2",
    )
    .bind(success)
    .bind(comment)
    .fetch_one(pool)
    .await
    .expect("log")
}

/// Tess signs in again: her cookies and her session's tracker row.
async fn tess_signs_in(app: &axum::Router, pool: &sqlx::PgPool) -> (String, uuid::Uuid) {
    let trackers = || async {
        sqlx::query_scalar::<_, uuid::Uuid>("SELECT uuid FROM session_tracker")
            .fetch_all(pool)
            .await
            .expect("trackers")
    };
    let before = trackers().await;
    let again = send(
        app,
        post_json(
            "/auth/login",
            r#"{"username":"ac4_tess","password":"Correct-horse-9"}"#,
            "",
        ),
    )
    .await;
    assert_eq!(again.status(), StatusCode::OK);
    let mine = trackers()
        .await
        .into_iter()
        .find(|u| !before.contains(u))
        .expect("a new tracker row");
    (cookies(&again), mine)
}

/// Seconds since the session was last active.
async fn idle(pool: &sqlx::PgPool, tracker: uuid::Uuid) -> i64 {
    sqlx::query_scalar("SELECT EXTRACT(EPOCH FROM now() - last_updated)::int8 FROM session_tracker WHERE uuid = $1")
        .bind(tracker)
        .fetch_one(pool)
        .await
        .expect("idle")
}

async fn age(pool: &sqlx::PgPool, tracker: uuid::Uuid, seconds: i32) {
    sqlx::query("UPDATE session_tracker SET last_updated = date_trunc('second', now()) - make_interval(secs => $1) WHERE uuid = $2")
        .bind(f64::from(seconds))
        .bind(tracker)
        .execute(pool)
        .await
        .expect("age");
}

/// A sign-out is logged; an idle session ends after `timeout`, unless a
/// request skips the reset; a session whose password changed elsewhere
/// ends on its next request; each forced logout is logged (AC4.63, AC4.64).
async fn assert_forced_logout(app: &axum::Router, pool: &sqlx::PgPool) {
    assert!(logouts(pool, "success", 1).await >= 1);

    let (jar, tracker) = tess_signs_in(app, pool).await;
    age(pool, tracker, 100).await;
    assert_eq!(
        send(app, get_with("/auth/session?skip_timeout_reset=1", &jar))
            .await
            .status(),
        StatusCode::OK
    );
    assert!(
        idle(pool, tracker).await >= 100,
        "a skipped reset leaves the timer"
    );
    assert_eq!(
        send(app, get_with("/auth/session", &jar)).await.status(),
        StatusCode::OK
    );
    assert!(
        idle(pool, tracker).await < 100,
        "a request resets the timer"
    );
    let timeouts = logouts(pool, "timeout, so force logout", 0).await;
    age(pool, tracker, 7201).await;
    assert_eq!(
        send(app, get_with("/auth/session", &jar)).await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        logouts(pool, "timeout, so force logout", 0).await,
        timeouts + 1
    );

    let (jar, _) = tess_signs_in(app, pool).await;
    let forced = logouts(pool, "authCheckSession() check failed, so force logout", 0).await;
    sqlx::query("UPDATE users_secure SET password = password || 'x' WHERE id = 9401")
        .execute(pool)
        .await
        .expect("change elsewhere");
    assert_eq!(
        send(app, get_with("/auth/session", &jar)).await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        logouts(pool, "authCheckSession() check failed, so force logout", 0).await,
        forced + 1
    );
    assert_eq!(
        send(app, get_with("/auth/session", &jar)).await.status(),
        StatusCode::UNAUTHORIZED
    );
}

/// Tess registers a TOTP after her password, confirming it with a code,
/// then deletes it (AC4.62).
async fn assert_totp_enrolment(app: &axum::Router, pool: &sqlx::PgPool, jar: &str, token: &str) {
    let with = |path: &str, body: &str| {
        let mut request = post_json(path, body, jar);
        request
            .headers_mut()
            .insert(CSRF_HEADER, token.parse().expect("header"));
        request
    };
    assert_eq!(listed(app, jar).await, []);
    let password = r#"{"password":"Correct-horse-9"}"#;
    assert_eq!(
        send(app, post_json("/auth/mfa/totp", password, jar))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let wrong = send(app, with("/auth/mfa/totp", r#"{"password":"nope"}"#)).await;
    assert_eq!(wrong.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body(wrong).await["detail"], "Invalid password");

    let started = send(app, with("/auth/mfa/totp", password)).await;
    assert_eq!(started.status(), StatusCode::OK);
    let start: TotpStart = serde_json::from_value(body(started).await).expect("start");
    assert_eq!(start.secret.len(), 32);
    assert!(
        start.uri.starts_with("otpauth://totp/ac4_tess?secret="),
        "{}",
        start.uri
    );
    assert!(start.qr_svg.contains("<svg"));
    let key = base32_decode(&start.secret).expect("key");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("time")
        .as_secs();
    let right = code(&key, now / PERIOD);
    let wrong_code = format!(
        "{:06}",
        (right.parse::<u32>().expect("digits") + 500_000) % 1_000_000
    );
    let refused = send(
        app,
        with(
            "/auth/mfa/totp/confirm",
            &format!(r#"{{"code":"{wrong_code}"}}"#),
        ),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let confirmed = send(
        app,
        with(
            "/auth/mfa/totp/confirm",
            &format!(r#"{{"code":"{right}"}}"#),
        ),
    )
    .await;
    assert_eq!(confirmed.status(), StatusCode::NO_CONTENT);

    let registrations = listed(app, jar).await;
    assert_eq!(
        registrations,
        [RegistrationView {
            method: "TOTP".to_owned(),
            name: "App Based 2FA".to_owned()
        }]
    );
    let stored: String =
        sqlx::query_scalar("SELECT var1 FROM login_mfa_registrations WHERE user_id = 9401")
            .fetch_one(pool)
            .await
            .expect("stored");
    assert!(
        stored.starts_with("007") && !stored.contains(&start.secret),
        "encrypted"
    );
    let again = send(app, with("/auth/mfa/totp", password)).await;
    assert_eq!(again.status(), StatusCode::CONFLICT);

    let delete = |password: &str| {
        with(
            "/auth/mfa/registrations/delete",
            &format!(r#"{{"method":"TOTP","name":"App Based 2FA","password":"{password}"}}"#),
        )
    };
    assert_eq!(
        send(app, delete("nope")).await.status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        send(app, delete("Correct-horse-9")).await.status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(listed(app, jar).await, []);
}

/// With a TOTP registration, a right password holds the sign-in until the
/// code (AC4.60).
async fn assert_mfa_sign_in(app: &axum::Router, pool: &sqlx::PgPool) {
    let held = send(
        app,
        post_json(
            "/auth/login",
            r#"{"username":"ac4_mia","password":"correct horse"}"#,
            "",
        ),
    )
    .await;
    assert_eq!(held.status(), StatusCode::OK);
    let jar = cookies(&held);
    let challenge: Challenge = serde_json::from_value(body(held).await).expect("challenge");
    assert!(challenge.mfa_required);
    assert_eq!(challenge.methods, ["TOTP"]);
    assert_eq!(
        send(app, get_with("/auth/session", &jar)).await.status(),
        StatusCode::UNAUTHORIZED
    );

    let answer = |id: &str, given: &str| {
        post_json(
            "/auth/mfa",
            &format!(r#"{{"challenge_id":"{id}","code":"{given}"}}"#),
            &jar,
        )
    };
    let key = base32_decode(MIA_SECRET).expect("key");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("time")
        .as_secs();
    let right = code(&key, now / PERIOD);
    let wrong = format!(
        "{:06}",
        (right.parse::<u32>().expect("digits") + 500_000) % 1_000_000
    );
    assert_eq!(
        send(app, answer("not-the-id", &right)).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let refused = send(app, answer(&challenge.challenge_id, &wrong)).await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body(refused).await["detail"], CODE_REFUSED);

    let ok = send(app, answer(&challenge.challenge_id, &right)).await;
    assert_eq!(ok.status(), StatusCode::OK);
    let renewed = cookies(&ok);
    let signed: Signed = serde_json::from_value(body(ok).await).expect("signed");
    assert_eq!(signed.username, "ac4_mia");
    let signed_jar = if renewed.is_empty() {
        jar.clone()
    } else {
        renewed
    };
    assert_eq!(
        send(app, get_with("/auth/session", &signed_jar))
            .await
            .status(),
        StatusCode::OK
    );
    // The same code again is a replay, and the held sign-in is gone.
    assert_eq!(
        send(app, answer(&challenge.challenge_id, &right))
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let logged: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM log WHERE event = 'mfa' AND \"user\" = 'ac4_mia' AND success = 0",
    )
    .fetch_one(pool)
    .await
    .expect("log");
    assert!(logged >= 1, "{logged}");
}

/// The signed-in session as a caller of the standard API (`AP6.124`–`AP6.129`).
async fn assert_session_api(app: &axum::Router, pool: &sqlx::PgPool, jar: &str, csrf: &str) {
    sqlx::raw_sql(
        "DELETE FROM globals WHERE gl_name = 'rest_api';
         INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ('rest_api', 0, '1');
         DELETE FROM globals WHERE gl_name = 'rest_fhir_api';
         INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ('rest_fhir_api', 0, '1');",
    )
    .execute(pool)
    .await
    .expect("rest_api on");
    let call = |method: &str, path: &str, jar: &str, token: Option<&str>, bearer: Option<&str>| {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::COOKIE, jar)
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(token) = token {
            request = request.header(CSRF_HEADER, token);
        }
        if let Some(bearer) = bearer {
            request = request.header(header::AUTHORIZATION, bearer);
        }
        let mut request = request.body(Body::from("{}")).expect("request");
        request.extensions_mut().insert(peer());
        request
    };
    let patients = "/apis/default/api/patient";
    // The session reads with no token, as its ACL allows (AP6.124, AP6.127).
    let read = send(app, call("GET", patients, jar, None, None)).await;
    assert_eq!(read.status(), StatusCode::OK);
    // No cookie and no token: the bearer check's refusal.
    let none = send(app, call("GET", patients, "", None, None)).await;
    assert_eq!(none.status(), StatusCode::UNAUTHORIZED);
    // A change needs the session's form token (AP6.126).
    let bare = send(app, call("POST", patients, jar, None, None)).await;
    assert_eq!(bare.status(), StatusCode::FORBIDDEN);
    let wrong = send(app, call("POST", patients, jar, Some("wrong"), None)).await;
    assert_eq!(wrong.status(), StatusCode::FORBIDDEN);
    // With it, the route runs: an empty patient is invalid, not refused.
    let sent = send(app, call("POST", patients, jar, Some(csrf), None)).await;
    assert_eq!(sent.status(), StatusCode::BAD_REQUEST);
    // The ACL still decides (AP6.127): a physician may not write facilities.
    let facility = send(
        app,
        call("POST", "/apis/default/api/facility", jar, Some(csrf), None),
    )
    .await;
    assert_eq!(facility.status(), StatusCode::FORBIDDEN);
    // The FHIR API takes the session too, for reads (AP6.129), by ACL alone.
    let bundle = send(
        app,
        call("GET", "/apis/default/fhir/Patient", jar, None, None),
    )
    .await;
    assert_eq!(bundle.status(), StatusCode::OK);
    assert_eq!(body(bundle).await["resourceType"], "Bundle");
    let none = send(
        app,
        call("GET", "/apis/default/fhir/Patient", "", None, None),
    )
    .await;
    assert_eq!(none.status(), StatusCode::UNAUTHORIZED);
    let admin = send(
        app,
        call("GET", "/apis/default/fhir/Group", jar, None, None),
    )
    .await;
    assert_eq!(admin.status(), StatusCode::FORBIDDEN);
    // It holds no FHIR write scope (AP6.129).
    let write = send(
        app,
        call("POST", "/apis/default/fhir/Patient", jar, Some(csrf), None),
    )
    .await;
    assert_eq!(write.status(), StatusCode::UNAUTHORIZED);
    // An Authorization header is the bearer check's alone (AP6.128).
    let bad = send(
        app,
        call("GET", patients, jar, None, Some("Bearer nonsense")),
    )
    .await;
    assert_eq!(bad.status(), StatusCode::UNAUTHORIZED);
    sqlx::query("DELETE FROM globals WHERE gl_name IN ('rest_api', 'rest_fhir_api')")
        .execute(pool)
        .await
        .expect("rest_api off");
}

async fn send(app: &axum::Router, request: Request<Body>) -> axum::response::Response {
    app.clone().oneshot(request).await.expect("response")
}

fn get_with(path: &str, jar: &str) -> Request<Body> {
    let mut request = Request::get(path)
        .header(header::COOKIE, jar)
        .body(Body::empty())
        .expect("request");
    request.extensions_mut().insert(peer());
    request
}

/// One answer for every refusal; form posts refused; attempts logged.
async fn refusals_all_read_the_same_and_form_posts_are_refused(
    app: &axum::Router,
    pool: &sqlx::PgPool,
) {
    let app = app.clone();
    let wrong = send(
        &app,
        post_json(
            "/auth/login",
            r#"{"username":"ac4_tess","password":"nope"}"#,
            "",
        ),
    )
    .await;
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
    let problem = body(wrong).await;
    assert_eq!(
        problem["detail"], "Invalid username or password",
        "{problem}"
    );
    let unknown = send(
        &app,
        post_json(
            "/auth/login",
            r#"{"username":"nobody_ac4","password":"nope"}"#,
            "",
        ),
    )
    .await;
    assert_eq!(
        body(unknown).await,
        problem,
        "an unknown user reads the same"
    );
    // So does a name no user can have (AC4.193).
    let nul = serde_json::json!({ "username": "ac4_tess\0", "password": "nope" }).to_string();
    let nul = send(&app, post_json("/auth/login", &nul, "")).await;
    assert_eq!(nul.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body(nul).await, problem, "a name with a NUL reads the same");

    // A form post from another site cannot sign in (AC4.44).
    let mut form = Request::post("/auth/login")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from("username=ac4_tess&password=correct+horse"))
        .expect("request");
    form.extensions_mut().insert(peer());
    assert_eq!(
        send(&app, form).await.status(),
        StatusCode::UNSUPPORTED_MEDIA_TYPE
    );

    let logged: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM log WHERE \"user\" IN ('ac4_tess', 'nobody_ac4') AND date > LOCALTIMESTAMP(0) - interval '1 minute'",
    )
    .fetch_one(pool)
    .await
    .expect("count");
    assert!(logged >= 2, "{logged}");
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn sign_in_session_and_sign_out() {
    let (_database, app, pool, site) = live_app().await;
    let other = replica(&pool, &site).await;
    refusals_all_read_the_same_and_form_posts_are_refused(&app, &pool).await;
    let ok = send(
        &app,
        post_json(
            "/auth/login",
            r#"{"username":"ac4_tess","password":"correct horse"}"#,
            "",
        ),
    )
    .await;
    assert_eq!(ok.status(), StatusCode::OK);
    let set = ok
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with("openemr_session="))
        .expect("a session cookie")
        .to_owned();
    assert!(set.contains("HttpOnly"), "{set}");
    let jar = cookies(&ok);
    let signed: Signed = serde_json::from_value(body(ok).await).expect("signed");
    assert_eq!(
        (signed.username.as_str(), signed.group.as_str()),
        ("ac4_tess", "Default")
    );
    assert_eq!(
        send(&app, get_with("/auth/session", &jar)).await.status(),
        StatusCode::OK
    );

    assert_requests_at_once(&app, &jar).await;
    assert_acl(&app, &jar).await;
    assert_password_change(&app, &jar, &signed.csrf_token).await;
    assert_mfa_sign_in(&app, &pool).await;
    assert_totp_enrolment(&app, &pool, &jar, &signed.csrf_token).await;
    assert_session_api(&app, &pool, &jar, &signed.csrf_token).await;
    assert_a_late_answer_keeps_the_new_session(&app, &app, &pool).await;
    assert_a_late_answer_keeps_the_new_session(&app, &other, &pool).await;

    // Another replica knows the session, and its end (AC4.45).
    let elsewhere = async || send(&other, get_with("/auth/session", &jar)).await.status();
    assert_eq!(elsewhere().await, StatusCode::OK);

    // Signing out needs the token (AC4.45).
    let refused = send(&app, post_json("/auth/logout", "{}", &jar)).await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let mut out = post_json("/auth/logout", "{}", &jar);
    out.headers_mut()
        .insert(CSRF_HEADER, signed.csrf_token.parse().expect("header"));
    assert_eq!(send(&app, out).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        send(&app, get_with("/auth/session", &jar)).await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(elsewhere().await, StatusCode::UNAUTHORIZED);
    assert_forced_logout(&app, &pool).await;
}
