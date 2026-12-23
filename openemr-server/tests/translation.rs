//! `/auth/translations` (`TR13.6`), live: it commits its own languages
//! and removes them again.

use axa::config::Config;
use axa::{AppContext, Environment};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use openemr_auth::{Algorithm, Policy, hash};
use openemr_db::site_keys::SiteKeys;
use openemr_db::translation::Dictionary;
use openemr_server::auth::{session_options, store};
use tower::ServiceExt as _;

const CLEANUP: &str = "
DELETE FROM user_settings WHERE setting_user = 9416;
DELETE FROM users_secure WHERE id = 9416;
DELETE FROM users WHERE id = 9416;
DELETE FROM groups WHERE \"user\" = 'tr13_lee';
DELETE FROM gacl_groups_aro_map WHERE aro_id = 9416;
DELETE FROM gacl_aro WHERE id = 9416;
DELETE FROM ip_tracking WHERE ip_string = '192.0.2.16';
DELETE FROM lang_definitions WHERE def_id BETWEEN 9161 AND 9169;
DELETE FROM lang_constants WHERE cons_id BETWEEN 9161 AND 9169;
DELETE FROM lang_languages WHERE lang_id IN (9161, 9162);
";

const FIXTURE: &str = "
INSERT INTO users (id, username, active) VALUES (9416, 'tr13_lee', 1);
INSERT INTO groups (name, \"user\") VALUES ('Default', 'tr13_lee');
INSERT INTO gacl_aro (id, section_value, value, name) VALUES (9416, 'users', 'tr13_lee', 'Lee');
INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (13, 9416);
INSERT INTO users_secure (id, username, last_update_password) VALUES (9416, 'tr13_lee', LOCALTIMESTAMP(0));
INSERT INTO user_settings (setting_user, setting_label, setting_value) VALUES (9416, 'global:language_default', 'Test B');
INSERT INTO lang_languages (lang_id, lang_code, lang_description, lang_is_rtl) VALUES (9161, 'xa', 'Test A', 0), (9162, 'xb', 'Test B', 1);
INSERT INTO lang_constants (cons_id, constant_name) VALUES (9161, 'tr136 Save'), (9162, 'tr136 Blank'), (9163, 'tr136 Quote');
INSERT INTO lang_definitions (def_id, cons_id, lang_id, definition) VALUES
  (9162, 9161, 9161, 'Speichern'), (9161, 9161, 9161, 'Sichern'),
  (9163, 9162, 9161, ''), (9164, 9163, 9161, 'Sag \"ja\"{{x}}'),
  (9165, 9161, 9162, 'Hifadhi');
";

async fn get(app: &axum::Router, path: &str) -> (StatusCode, serde_json::Value) {
    get_with(app, path, "").await
}

async fn get_with(app: &axum::Router, path: &str, jar: &str) -> (StatusCode, serde_json::Value) {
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
    (status, serde_json::from_slice(&bytes).expect("json"))
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_languages_translations_are_served_cleaned_up() {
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

    let (status, json) = get(&app, "/auth/translations?lang=9161").await;
    assert_eq!(status, StatusCode::OK);
    let a: Dictionary = serde_json::from_value(json).expect("dictionary");
    assert_eq!(a.lang_id, 9161);
    assert_eq!(a.direction, "ltr");
    assert!(!a.disabled);
    assert!(a.safe_apostrophe);
    assert_eq!(
        a.definitions.get("tr136 Save").map(String::as_str),
        Some("Sichern")
    );
    assert_eq!(
        a.definitions.get("tr136 Quote").map(String::as_str),
        Some("Sag `ja`")
    );
    assert!(
        !a.definitions.contains_key("tr136 Blank"),
        "empty definitions are left out"
    );

    let (_, json) = get(&app, "/auth/translations?lang=9162").await;
    let b: Dictionary = serde_json::from_value(json).expect("dictionary");
    assert_eq!(b.direction, "rtl");
    assert_eq!(
        b.definitions.get("tr136 Save").map(String::as_str),
        Some("Hifadhi")
    );

    // No language, or one that is not positive: English.
    for path in [
        "/auth/translations",
        "/auth/translations?lang=0",
        "/auth/translations?lang=-2",
    ] {
        let (status, json) = get(&app, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(json["lang_id"], 1, "{path}");
        assert!(json["definitions"].get("tr136 Save").is_none(), "{path}");
    }
    // Not a number: refused, as a query that does not parse.
    let (status, _) = get(&app, "/auth/translations?lang=de").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    assert_signing_in_sets_the_language(&app, &pool).await;

    sqlx::raw_sql(CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
}

/// Sign in as Lee naming `language`; the session's cookies and answer.
async fn sign_in(app: &axum::Router, language: &str) -> (String, serde_json::Value) {
    let mut request = Request::post("/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(format!(
            r#"{{"username":"tr13_lee","password":"correct horse"{language}}}"#
        )))
        .expect("request");
    request
        .extensions_mut()
        .insert(ConnectInfo(std::net::SocketAddr::from((
            [192, 0, 2, 16],
            50_000,
        ))));
    let response = app.clone().oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::OK, "{language}");
    let jar = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|v| v.split(';').next())
        .collect::<Vec<_>>()
        .join("; ");
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("body");
    (jar, serde_json::from_slice(&bytes).expect("json"))
}

async fn assert_signing_in_sets_the_language(app: &axum::Router, pool: &sqlx::PgPool) {
    let policy = Policy {
        algorithm: Algorithm::Bcrypt,
        bcrypt_cost: Some(4),
        argon2_memory: None,
        argon2_time: None,
        argon2_threads: None,
        sha512_rounds: 100_000,
    };
    sqlx::query("UPDATE users_secure SET password = $1 WHERE id = 9416")
        .bind(hash(&policy, "correct horse").expect("hash"))
        .execute(pool)
        .await
        .expect("password");
    // As a string or a number; the session's translations follow it.
    for language in [r#","language":"9162""#, r#","language":9162"#] {
        let (jar, signed) = sign_in(app, language).await;
        assert_eq!(signed["lang_id"], 9162, "{language}");
        let (_, json) = get_with(app, "/auth/translations", &jar).await;
        assert_eq!(json["lang_id"], 9162);
        assert_eq!(json["direction"], "rtl");
        let (_, json) = get_with(app, "/auth/session", &jar).await;
        assert_eq!(json["lang_id"], 9162);
    }
    // Absent, empty, zero, or not digits: English, though Lee's own
    // `global:language_default` names Test B (TR13.12).
    for language in [
        "",
        r#","language":"""#,
        r#","language":"0""#,
        r#","language":"x9""#,
        r#","language":null"#,
    ] {
        let (jar, signed) = sign_in(app, language).await;
        assert_eq!(signed["lang_id"], 1, "{language}");
        let (_, json) = get_with(app, "/auth/translations", &jar).await;
        assert_eq!(json["lang_id"], 1, "{language}");
    }
    // The menu is served, labelled in the language asked for.
    let (status, json) = get(app, "/auth/languages?lang=9161").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        json["languages"]
            .as_array()
            .is_some_and(|l| l.iter().any(|o| o["lang_id"] == 9162))
    );
}
