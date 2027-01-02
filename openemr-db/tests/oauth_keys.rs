//! The OAuth 2 server's keys when they cannot be had (`AC4.148`): each
//! refusal is audited, in words that hold no key. Uses a private database
//! for each test (W0.46).
#![cfg(unix)]

mod common;
use common::Database;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use openemr_db::oauth_keys::{OauthKeyError, ensure};
use openemr_db::site_keys::SiteKeys;
use sqlx::{PgConnection, PgPool};

/// The refusal, which is also what the audit log last said, unsuccessfully.
async fn refused(pool: &PgPool, conn: &mut PgConnection, site: &SiteKeys) -> String {
    let Err(OauthKeyError::Key(said)) = ensure(conn, site).await else {
        panic!("the keys should be refused");
    };
    let (success, comment): (i16, String) = sqlx::query_as(
        "SELECT success::smallint, comments FROM log WHERE event = 'oauth2' \
         ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(pool)
    .await
    .expect("audit row");
    let comment = STANDARD.decode(comment).expect("base64");
    assert_eq!((success, comment), (0, said.clone().into_bytes()));
    said
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn keys_that_cannot_be_made_or_read_are_refused_and_audited() {
    let (_database, pool) = Database::create().await;
    let mut conn = pool.acquire().await.expect("connection").detach();
    let temp = tempfile::tempdir().expect("site");
    let site = SiteKeys::new(temp.path());
    let first = "Attempt create the first oauth2 keys: ";

    // A file where a directory belongs: nothing under it can be removed.
    let documents = temp.path().join("documents");
    std::fs::write(&documents, "").expect("a file");
    assert_eq!(
        refused(&pool, &mut conn, &site).await,
        format!("{first}an old key file could not be removed")
    );
    std::fs::remove_file(&documents).expect("removed");

    ensure(&mut conn, &site).await.expect("made");
    let value = |name: &'static str| {
        sqlx::query_scalar::<_, String>("SELECT value FROM keys WHERE name = $1")
            .bind(name)
            .fetch_one(&pool)
    };
    let good = value("oauth2key").await.expect("stored");
    let put = |text: String| {
        sqlx::query("UPDATE keys SET value = $1 WHERE name = 'oauth2key'")
            .bind(text)
            .execute(&pool)
    };
    put(String::new()).await.expect("blank");
    assert_eq!(
        refused(&pool, &mut conn, &site).await,
        "oauth2 ConfigKeyPairs: oauth2 encryption key was blank after it was decrypted"
    );
    put(good).await.expect("restored");

    // A directory where the private key belongs: it is there, and unread.
    let private = temp.path().join("documents/certificates/oaprivate.key");
    std::fs::remove_file(&private).expect("removed");
    std::fs::create_dir(&private).expect("a directory");
    assert_eq!(
        refused(&pool, &mut conn, &site).await,
        "oauth2 ConfigKeyPairs: oauth2 keypair is missing"
    );
}
