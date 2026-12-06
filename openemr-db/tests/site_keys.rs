//! The site's keys, laid out as OpenEMR's `CryptoGen` lays them out
//! (AC4.57).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use openemr_auth::cryptogen::{CryptoError, KeyPair, encrypt};
use openemr_db::site_keys::{KeyError, SiteKeys, version_word};
use sqlx::Connection as _;

fn pair(a: u8, b: u8) -> KeyPair {
    KeyPair {
        encryption: vec![a; 32],
        authentication: vec![b; 32],
    }
}

/// What OpenEMR's own `CryptoGen` made: the `keys` rows, and
/// `encryptForDatabase("JBSWY3DPEHPK3PXP")` under the drive keys in
/// `tests/fixtures/cryptogen-site`.
const OPENEMR_SITE: ([(&str, &str); 2], &str) = (
    [
        ("sevena", "BIKfiEk39w3+CH2OH2brsI6KmXeLmQMv/6SwqvzMNnk="),
        ("sevenb", "NYOTrdAV5UiEzORhhbR4Gq9SkALKcROPGTppUQxT9nM="),
    ],
    "007XQ1//o3vUcwa/5L0hX0njPKfxfAveJiCMa+u3ED0F6O0MMK/d71no7Ns0jv8XbnJnjEO406Nx/ICqoiVsSF4uj0JKDkdyiRl0FRnThTOudZeklz5NEolO5BJXOnzlw+N",
);

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_value_openemr_encrypted_reads() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = sqlx::PgConnection::connect(&url).await.expect("connect");
    let mut tx = conn.begin().await.expect("begin");
    let (rows, value) = OPENEMR_SITE;
    for (name, key) in rows {
        sqlx::query!(
            r#"INSERT INTO "keys" ("name", "value") VALUES ($1, $2)"#,
            name,
            key
        )
        .execute(&mut *tx)
        .await
        .expect("insert key");
    }
    let site =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cryptogen-site");
    let read = SiteKeys::new(&site)
        .decrypt_from_database(&mut tx, value)
        .await
        .expect("read");
    assert_eq!(read, b"JBSWY3DPEHPK3PXP");
    tx.rollback().await.expect("rollback");
}

#[test]
fn versions_are_named_as_keyversion_names_them() {
    assert_eq!(version_word(7), Some("seven"));
    assert_eq!(version_word(1), Some("one"));
    assert_eq!(version_word(0), None);
    assert_eq!(version_word(8), None);
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn database_values_read_through_drive_and_database_keys() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = sqlx::PgConnection::connect(&url).await.expect("connect");
    let mut tx = conn.begin().await.expect("begin");
    let site = tempfile::tempdir().expect("tempdir");
    let methods = site.path().join("documents/logs_and_misc/methods");
    std::fs::create_dir_all(&methods).expect("methods");
    let keys = SiteKeys::new(site.path());

    // Version 7: the drive keys are files encrypted under database keys.
    let (database, drive) = (pair(0x41, 0x42), pair(0x51, 0x52));
    for (name, key) in [
        ("sevena", &database.encryption),
        ("sevenb", &database.authentication),
    ] {
        sqlx::query!(
            r#"INSERT INTO "keys" ("name", "value") VALUES ($1, $2)"#,
            name,
            STANDARD.encode(key)
        )
        .execute(&mut *tx)
        .await
        .expect("insert key");
    }
    std::fs::write(
        methods.join("sevena"),
        encrypt(&drive.encryption, &database).expect("a"),
    )
    .expect("write");
    std::fs::write(
        methods.join("sevenb"),
        encrypt(&drive.authentication, &database).expect("b"),
    )
    .expect("write");
    let secret = encrypt(b"JBSWY3DPEHPK3PXP", &drive).expect("secret");
    assert_eq!(
        keys.decrypt_from_database(&mut tx, &secret)
            .await
            .expect("read"),
        b"JBSWY3DPEHPK3PXP"
    );

    // A value made with other keys does not authenticate.
    let foreign = encrypt(b"x", &pair(1, 2)).expect("foreign");
    assert!(matches!(
        keys.decrypt_from_database(&mut tx, &foreign).await,
        Err(KeyError::Crypto {
            source: CryptoError::Authentication,
            ..
        })
    ));

    // Version 4: the files hold the keys in base64, with a newline.
    let four = pair(0x61, 0x62);
    std::fs::write(
        methods.join("foura"),
        format!("{}\n", STANDARD.encode(&four.encryption)),
    )
    .expect("write");
    std::fs::write(methods.join("fourb"), STANDARD.encode(&four.authentication)).expect("write");
    let old = encrypt(b"old secret", &four)
        .expect("encrypt")
        .replacen("007", "004", 1);
    assert_eq!(
        keys.decrypt_from_database(&mut tx, &old)
            .await
            .expect("read"),
        b"old secret"
    );

    // In the clear, and missing keys.
    assert_eq!(
        keys.decrypt_from_database(&mut tx, "JBSWY3DPEHPK3PXP")
            .await
            .expect("clear"),
        b"JBSWY3DPEHPK3PXP"
    );
    assert_eq!(
        keys.decrypt_from_database(&mut tx, "")
            .await
            .expect("empty"),
        b""
    );
    let six = encrypt(b"x", &drive)
        .expect("six")
        .replacen("007", "006", 1);
    let missing = keys.decrypt_from_database(&mut tx, &six).await.unwrap_err();
    assert!(
        matches!(&missing, KeyError::Missing(label) if label == "sixa"),
        "{missing}"
    );
    std::fs::remove_file(methods.join("sevena")).expect("remove");
    std::fs::write(
        methods.join("sevena"),
        encrypt(&drive.encryption, &pair(9, 9)).expect("a"),
    )
    .expect("write");
    let error = keys
        .decrypt_from_database(&mut tx, &secret)
        .await
        .unwrap_err();
    assert!(!error.to_string().contains("QUFB"), "{error}");
    tx.rollback().await.expect("rollback");
}

/// Missing keys are made, once, and a value written then reads back. With
/// `OPENEMR_KEEP_SITE` set to an empty directory, the site is made there and
/// its `keys` rows and value printed, for OpenEMR's `CryptoGen` to read.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn missing_keys_are_made_as_openemr_makes_them() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = sqlx::PgConnection::connect(&url).await.expect("connect");
    let mut tx = conn.begin().await.expect("begin");
    let temp = tempfile::tempdir().expect("tempdir");
    let site = std::env::var_os("OPENEMR_KEEP_SITE")
        .map_or_else(|| temp.path().to_owned(), std::path::PathBuf::from);
    let keys = SiteKeys::new(&site);
    sqlx::query!(r#"DELETE FROM "keys" WHERE "name" IN ('sevena', 'sevenb')"#)
        .execute(&mut *tx)
        .await
        .expect("clear");

    assert_eq!(
        keys.encrypt_for_database(&mut tx, "", true)
            .await
            .expect("empty"),
        ""
    );
    assert_eq!(
        keys.encrypt_for_database(&mut tx, "JBSWY3DPEHPK3PXP", false)
            .await
            .expect("off"),
        "JBSWY3DPEHPK3PXP"
    );
    let value = keys
        .encrypt_for_database(&mut tx, "JBSWY3DPEHPK3PXP", true)
        .await
        .expect("encrypt");
    assert!(value.starts_with("007"), "{value}");
    assert_eq!(
        keys.decrypt_from_database(&mut tx, &value)
            .await
            .expect("read"),
        b"JBSWY3DPEHPK3PXP"
    );

    let methods = site.join("documents/logs_and_misc/methods");
    let file_a = std::fs::read_to_string(methods.join("sevena")).expect("sevena");
    assert!(file_a.starts_with("007"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(methods.join("sevena"))
            .expect("meta")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let again = keys
        .encrypt_for_database(&mut tx, "x", true)
        .await
        .expect("again");
    assert_eq!(
        keys.decrypt_from_database(&mut tx, &again)
            .await
            .expect("read"),
        b"x"
    );
    assert_eq!(
        std::fs::read_to_string(methods.join("sevena")).expect("sevena"),
        file_a,
        "kept"
    );
    let rows: Vec<(String, Option<String>)> = sqlx::query_as(
        r#"SELECT "name", "value" FROM "keys" WHERE "name" IN ('sevena', 'sevenb') ORDER BY 1"#,
    )
    .fetch_all(&mut *tx)
    .await
    .expect("rows");
    assert_eq!(rows.len(), 2);
    if std::env::var_os("OPENEMR_KEEP_SITE").is_some() {
        println!("KEEP {}", serde_json::json!({"keys": rows, "value": value}));
    }
    tx.rollback().await.expect("rollback");
}
