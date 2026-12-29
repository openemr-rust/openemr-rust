//! The document routes' handlers against PostgreSQL and a temporary site
//! (`AP6.94`–`AP6.96`, `AP6.137`), with synthetic rows in a transaction that is rolled
//! back. The recorded answers cannot show the file on disk or a user the
//! category refuses.

use axum::response::Response;
use openemr_db::site_keys::SiteKeys;
use openemr_server::api_documents::{Failure, NewFile, Upload, create, one};
use sqlx::{Connection as _, PgConnection};

async fn read(response: Response) -> (u16, Vec<u8>) {
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("body");
    (status, bytes.to_vec())
}

/// Synthetic bytes that are not text, with a PNG's signature.
const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x01\xfe\xffsynthetic";

fn multipart(name: &str, content: &[u8]) -> Vec<u8> {
    let mut body = format!(
        "--b\r\nContent-Disposition: form-data; name=\"document\"; filename=\"{name}\"\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(content);
    body.extend_from_slice(b"\r\n--b--\r\n");
    body
}

async fn send(conn: &mut PgConnection, site: &SiteKeys, name: &str) -> Result<Response, Failure> {
    let body = multipart(name, PICTURE);
    let upload = Upload {
        query: Some("path=/lab_report"),
        content_type: Some("multipart/form-data; boundary=b"),
        body: &body,
        username: "synthetic-nobody",
    };
    create(conn, site, "9971", &upload).await
}

/// An upload whose file is kept, as after a commit.
async fn upload(conn: &mut PgConnection, site: &SiteKeys, name: &str) -> (u16, Vec<u8>) {
    let mut response = send(conn, site, name).await.expect("create");
    if let Some(file) = response.extensions_mut().remove::<NewFile>() {
        file.keep();
    }
    read(response).await
}

/// How many files the patient has.
fn files(site: &SiteKeys) -> usize {
    std::fs::read_dir(site.site_dir().join("documents/9971")).map_or(0, Iterator::count)
}

/// `AP6.137`: no file is left by an upload that fails once it is written, or
/// whose answer is not kept.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_upload_that_is_not_kept_leaves_no_file() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = PgConnection::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&mut conn).await.expect("migrate");
    let mut tx = conn.begin().await.expect("begin");
    sqlx::query(
        "INSERT INTO patient_data (pid, fname, lname) VALUES (9971, 'Synthetic', 'Documents')",
    )
    .execute(&mut *tx)
    .await
    .expect("patient");
    let dir = tempfile::tempdir().expect("site");
    let site = SiteKeys::new(dir.path());

    let response = send(&mut tx, &site, "dropped.png").await.expect("create");
    assert_eq!((response.status().as_u16(), files(&site)), (200, 1));
    drop(response);
    assert_eq!(files(&site), 0, "not kept");

    // This connection's own `sequences`, in front of the real one, has no
    // next number: the step after the file is written fails.
    sqlx::raw_sql(
        "CREATE TEMP TABLE sequences (id bigint CHECK (id < 2)) ON COMMIT DROP; \
         INSERT INTO pg_temp.sequences (id) VALUES (1);",
    )
    .execute(&mut *tx)
    .await
    .expect("sequences");
    let failed = send(&mut tx, &site, "unnumbered.png").await;
    assert!(matches!(failed, Err(Failure::Db(_))), "no number");
    assert!(dir.path().join("documents/9971").is_dir(), "it was written");
    assert_eq!(files(&site), 0, "no number");
    tx.rollback().await.expect("rollback");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_upload_is_kept_encrypted_and_read_back_where_the_category_allows() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = PgConnection::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&mut conn).await.expect("migrate");
    let mut tx = conn.begin().await.expect("begin");
    sqlx::raw_sql(
        "INSERT INTO patient_data (pid, fname, lname) VALUES (9971, 'Synthetic', 'Documents'); \
         UPDATE categories SET aco_spec = '' WHERE name = 'Lab Report';",
    )
    .execute(&mut *tx)
    .await
    .expect("rows");
    let dir = tempfile::tempdir().expect("site");
    let site = SiteKeys::new(dir.path());

    // AP6.95: a directory in the name is dropped.
    let (status, body) = upload(&mut tx, &site, "../../escape.png").await;
    assert_eq!((status, body.as_slice()), (200, &b"true"[..]));
    let (id, name, mimetype, length): (i32, String, String, i32) =
        sqlx::query_as("SELECT id, name, mimetype, size FROM documents WHERE foreign_id = 9971")
            .fetch_one(&mut *tx)
            .await
            .expect("row");
    assert_eq!(
        (name.as_str(), mimetype.as_str()),
        ("escape.png", "image/png")
    );
    assert_eq!(usize::try_from(length).expect("size"), PICTURE.len());

    // AP6.96: one file, encrypted, for its owner only.
    let files: Vec<_> = std::fs::read_dir(dir.path().join("documents/9971"))
        .expect("directory")
        .map(|entry| entry.expect("entry").path())
        .collect();
    assert_eq!(files.len(), 1);
    assert!(std::fs::read(&files[0]).expect("file").starts_with(b"007"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&files[0])
            .expect("metadata")
            .permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
    }

    // AP6.94: the same bytes come back.
    let id = id.to_string();
    let answer = one(&mut tx, &site, "synthetic-nobody", ("9971", &id))
        .await
        .expect("one");
    assert_eq!(read(answer).await, (200, PICTURE.to_vec()));

    // A category the user does not pass refuses the file.
    sqlx::query("UPDATE categories SET aco_spec = 'admin|super' WHERE name = 'Lab Report'")
        .execute(&mut *tx)
        .await
        .expect("restrict");
    let answer = one(&mut tx, &site, "synthetic-nobody", ("9971", &id))
        .await
        .expect("one");
    assert_eq!(read(answer).await, (403, b"Access denied".to_vec()));

    // CouchDB storage is not supported yet.
    sqlx::query(
        "INSERT INTO globals (gl_name, gl_index, gl_value) \
         VALUES ('document_storage_method', 0, '1') \
         ON CONFLICT (gl_name, gl_index) DO UPDATE SET gl_value = '1'",
    )
    .execute(&mut *tx)
    .await
    .expect("global");
    assert_eq!(upload(&mut tx, &site, "couch.png").await.0, 501);
    tx.rollback().await.expect("rollback");
}

/// `AP6.92`, `AP6.95` (`W-04`): category paths ignore case and accents,
/// `files_white_list` matches `list_id` under `openemr_ci` while the media
/// type check remains byte-exact (`in_array` in PHP `isWhiteFile`).
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn upload_uses_accent_insensitive_category_and_collated_white_list_with_exact_media_type() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = PgConnection::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&mut conn).await.expect("migrate");
    let mut tx = conn.begin().await.expect("begin");
    sqlx::raw_sql(
        "CREATE TEMP TABLE list_options (LIKE public.list_options INCLUDING ALL) ON COMMIT DROP; \
         INSERT INTO patient_data (pid, fname, lname) VALUES (9972, 'Synthetic', 'Documents'); \
         INSERT INTO categories (id, name, parent, lft, rght, aco_spec) \
           VALUES (99720, 'Synthetic Lab Réport', 1, 99720, 99721, ''); \
         INSERT INTO globals (gl_name, gl_index, gl_value) \
           VALUES ('secure_upload', 0, '1') \
           ON CONFLICT (gl_name, gl_index) DO UPDATE SET gl_value = '1'; \
         INSERT INTO list_options (list_id, option_id, title, seq, activity) VALUES \
           ('FÍLES_WHITE_LIST', 'IMAGE/PNG', 'Wrong case', 1, 1), \
           ('FÍLES_WHITE_LIST', 'image/png', 'Inactive', 2, 0);",
    )
    .execute(&mut *tx)
    .await
    .expect("fixture");
    let dir = tempfile::tempdir().expect("site");
    let site = SiteKeys::new(dir.path());
    let body = multipart("check.png", PICTURE);
    let req = Upload {
        query: Some("path=/synthetic_lab_report"),
        content_type: Some("multipart/form-data; boundary=b"),
        body: &body,
        username: "synthetic-nobody",
    };

    // Wrong case in option_id and inactive option must both be refused.
    let refused = create(&mut tx, &site, "9972", &req).await.expect("create");
    assert_eq!(refused.status().as_u16(), 404);

    // Activating the exact media type under the accented list_id admits it.
    sqlx::query("UPDATE list_options SET activity = 1 WHERE option_id = 'image/png'")
        .execute(&mut *tx)
        .await
        .expect("activate");
    let admitted = create(&mut tx, &site, "9972", &req).await.expect("create");
    assert_eq!(read(admitted).await, (200, b"true".to_vec()));
    tx.rollback().await.expect("rollback");
}
