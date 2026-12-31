//! The standard API's patient documents (`spec/api` `AP6.92`–`AP6.97`), as
//! `DocumentRestController` and `DocumentService` answer them.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::Json;
use axum::body::Body;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use openemr_db::login::{global, php_bool};
use openemr_db::records::{Table, fill_missing_uuids};
use openemr_db::site_keys::SiteKeys;
use openemr_db::{access, documents, encounters, export_jobs};
use serde_json::json;
use sha3::{Digest as _, Sha3_512};
use sqlx::PgConnection;
use tokio::io::AsyncReadExt as _;

use crate::api_sensitivity::Sight;
use crate::api_soap::nothing;
use crate::api_validate::mysql_number;

/// Why a route could not answer; the caller answers `500`.
#[derive(Debug, thiserror::Error)]
pub enum Failure {
    /// The database failed.
    #[error(transparent)]
    Db(#[from] openemr_db::Error),
    /// The database failed.
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    /// A key could not be had, or a file does not authenticate.
    #[error(transparent)]
    Key(#[from] openemr_db::site_keys::KeyError),
    /// A file could not be written. The path is not given, as it names the
    /// patient.
    #[error("a document file could not be written: {0}")]
    File(std::io::ErrorKind),
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self::File(error.kind())
    }
}

/// An upload as the request gives it.
#[derive(Debug, Clone, Copy)]
pub struct Upload<'a> {
    /// The raw query string.
    pub query: Option<&'a str>,
    /// The `Content-Type` header.
    pub content_type: Option<&'a str>,
    /// The body.
    pub body: &'a [u8],
    /// The token's user.
    pub username: &'a str,
}

fn refused(field: &str, message: &str) -> Response {
    let body = json!({ "validationErrors": { field: [message] } });
    (StatusCode::BAD_REQUEST, Json(body)).into_response()
}

/// The patient `pid` begins with the number of, if there is one.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "whole and within i64, as checked; i64::MAX as f64 is the bound PHP's float has"
)]
async fn patient(conn: &mut PgConnection, pid: &str) -> Result<Option<i64>, Failure> {
    let number = mysql_number(pid);
    if number.fract() != 0.0 || number < 1.0 || number > i64::MAX as f64 {
        return Ok(None);
    }
    let found: Option<i64> =
        sqlx::query_scalar("SELECT pid FROM patient_data WHERE pid = $1 LIMIT 1")
            .bind(number as i64)
            .fetch_optional(conn)
            .await?;
    Ok(found)
}

fn parameter(query: Option<&str>, name: &str) -> String {
    form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .filter(|(key, _)| key == name)
        .last()
        .map_or_else(String::new, |(_, value)| value.into_owned())
}

/// The category `path` names, or `Err` when its parts do not follow one
/// another (`AP6.92`).
async fn category(conn: &mut PgConnection, path: &str) -> Result<Result<Option<i64>, ()>, Failure> {
    let mut found = None;
    let mut parent = None;
    for (index, part) in path.split('/').enumerate() {
        let name = part.replace('_', "");
        found = documents::category(conn, name.trim_end_matches(' ')).await?;
        if index > 1 && found.map(|c| c.parent) != parent {
            return Ok(Err(()));
        }
        if index > 0 {
            parent = found.map(|c| c.id);
        }
    }
    Ok(Ok(found.map(|c| c.id)))
}

/// `GET /api/patient/:pid/document` (`AP6.93`).
///
/// # Errors
///
/// A [`Failure`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    username: &str,
    pid: &str,
    query: Option<&str>,
) -> Result<Response, Failure> {
    fill_missing_uuids(conn, Table::Documents).await?;
    let Some(pid) = patient(conn, pid).await? else {
        return Ok(refused("pid", "Invalid pid"));
    };
    let Ok(Some(category)) = category(conn, &parameter(query, "path")).await? else {
        return Ok(nothing());
    };
    let rows = documents::list(conn, category, pid).await?;
    // Which documents there are says as much as their names.
    let mut visible = Vec::with_capacity(rows.len());
    let mut allowed = std::collections::HashMap::new();
    let mut sight = Sight::of(username);
    for row in rows {
        // Nor may one filed under a visit the user may not see (AP6.138).
        let marked = documents::sensitivity(conn, row.id).await?;
        let mut may = sight.sees(conn, marked.as_deref()).await?;
        for spec in documents::access_specs(conn, row.id).await? {
            let known = match allowed.get(&spec) {
                Some(&known) => known,
                None => access::check_aco_spec(conn, username, &spec, &[]).await?,
            };
            allowed.insert(spec, known);
            may &= known;
        }
        if may {
            visible.push(row);
        }
    }
    let rows = visible;
    if rows.is_empty() {
        return Ok(nothing());
    }
    let rows: Vec<_> = rows
        .into_iter()
        .map(|d| {
            json!({
                "filename": d.name,
                "hash": d.hash,
                "id": d.id,
                "mimetype": d.mimetype,
                "docdate": d.docdate,
            })
        })
        .collect();
    Ok(Json(rows).into_response())
}

/// An empty `400`, as for a document with no file.
fn no_file() -> Response {
    (
        StatusCode::BAD_REQUEST,
        [(header::CONTENT_TYPE, "text/html;charset=utf-8")],
        "",
    )
        .into_response()
}

/// `AccessDeniedHelper::deny`'s answer; plain words, not a page (`W0.42`).
fn denied() -> Response {
    (
        StatusCode::FORBIDDEN,
        [
            (header::CONTENT_TYPE, "text/html;charset=utf-8"),
            (header::CACHE_CONTROL, "max-age=0, private, must-revalidate"),
        ],
        "Access denied",
    )
        .into_response()
}

/// The file under `<site>/documents` that `url` names with `depth`
/// directories; nothing for a name that would leave it.
pub(crate) fn file_of(site_dir: &Path, url: &str, depth: Option<i16>) -> Option<PathBuf> {
    documents::file_path(site_dir, url, depth.map(|d| u32::try_from(d).unwrap_or(0)))
}

/// `HeaderUtils::makeDisposition` for an attachment, with a stand-in for a
/// name it would refuse.
fn attachment(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = match name {
        "" | "." | ".." => "document",
        other => other,
    };
    let plain = |c: char| (' '..='~').contains(&c) && c != '%';
    let stand_in: String = name
        .chars()
        .map(|c| if plain(c) { c } else { '_' })
        .collect();
    let token = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
    let quoted = if stand_in.chars().all(token) {
        stand_in.clone()
    } else {
        format!(
            "\"{}\"",
            stand_in.replace('\\', "\\\\").replace('"', "\\\"")
        )
    };
    if stand_in == name {
        return format!("attachment; filename={quoted}");
    }
    let mut encoded = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    format!("attachment; filename={quoted}; filename*=utf-8''{encoded}")
}

pub(crate) fn download(name: Option<&str>, mimetype: Option<&str>, content: Body) -> Response {
    let mimetype = mimetype
        .filter(|m| !m.is_empty())
        .unwrap_or("application/octet-stream");
    let mimetype = if mimetype.starts_with("text/") {
        format!("{mimetype}; charset=UTF-8")
    } else {
        mimetype.to_owned()
    };
    let name = name.filter(|n| !n.is_empty()).unwrap_or("unknownName");
    let expires = "Thu, 01 Jan 1970 00:00:00 GMT";
    let headers = [
        (header::CONTENT_TYPE, mimetype),
        (header::CONTENT_DISPOSITION, attachment(name)),
        (
            header::CACHE_CONTROL,
            "must-revalidate, no-store, private".to_owned(),
        ),
        (header::EXPIRES, expires.to_owned()),
    ];
    (headers, content).into_response()
}

/// AP6.94, FH7.138. Plain files stream with backpressure. Decrypting an
/// authenticated document requires its complete contents. Serialize decryption
/// so concurrent requests do not each allocate a full ciphertext buffer.
pub(crate) async fn content(
    conn: &mut PgConnection,
    site: &SiteKeys,
    document: &documents::Stored,
) -> Result<Option<Body>, openemr_db::site_keys::KeyError> {
    static DECRYPT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let Some(path) = file_of(
        site.site_dir(),
        document.url.as_deref().unwrap_or_default(),
        document.path_depth,
    ) else {
        return Ok(None);
    };
    let Ok(file) = tokio::fs::File::open(path).await else {
        return Ok(None);
    };
    if !file
        .metadata()
        .await
        .is_ok_and(|m| m.is_file() && m.len() > 0)
    {
        return Ok(None);
    }
    if !document.encrypted {
        return Ok(Some(Body::from_stream(tokio_util::io::ReaderStream::new(
            file,
        ))));
    }
    let Ok(_permit) = DECRYPT.acquire().await else {
        return Ok(None);
    };
    let mut file = file;
    let mut encrypted = Vec::new();
    if file.read_to_end(&mut encrypted).await.is_err() {
        return Ok(None);
    }
    let plain = site.decrypt_from_filesystem(conn, &encrypted).await?;
    if plain.is_empty() {
        return Ok(None);
    }
    Ok(Some(Body::from(plain)))
}

/// `GET /api/patient/:pid/document/:did` (`AP6.94`).
///
/// # Errors
///
/// A [`Failure`] when the database or a key fails.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a whole `did`; one out of range saturates and names no document"
)]
pub async fn one(
    conn: &mut PgConnection,
    site: &SiteKeys,
    username: &str,
    (pid, did): (&str, &str),
) -> Result<Response, Failure> {
    fill_missing_uuids(conn, Table::Documents).await?;
    let Some(pid) = patient(conn, pid).await? else {
        return Ok(refused("pid", "Invalid pid"));
    };
    let did = mysql_number(did);
    let document = if did.fract() == 0.0 {
        documents::stored(conn, did as i64).await?
    } else {
        None
    };
    let Some(document) = document.filter(|d| d.pid == Some(pid)) else {
        return Ok(denied());
    };
    for spec in documents::access_specs(conn, did as i64).await? {
        if !access::check_aco_spec(conn, username, &spec, &[]).await? {
            return Ok(denied());
        }
    }
    let marked = documents::sensitivity(conn, did as i64).await?;
    if !Sight::of(username).sees(conn, marked.as_deref()).await? {
        return Ok(denied());
    }
    if document.deleted {
        return Ok(no_file());
    }
    if document.couch {
        let message = "CouchDB documents are not supported";
        return Ok(crate::api::failure(StatusCode::NOT_IMPLEMENTED, message, 0));
    }
    let Some(content) = content(conn, site, &document).await? else {
        return Ok(no_file());
    };
    let (name, mimetype) = (document.name.as_deref(), document.mimetype.as_deref());
    Ok(download(name, mimetype, content))
}

/// The name and content of the file part `document`, if there is one.
async fn file_part(content_type: Option<&str>, body: &[u8]) -> Option<(String, Vec<u8>)> {
    let boundary = multer::parse_boundary(content_type?).ok()?;
    let body = axum::body::Bytes::copy_from_slice(body);
    let stream = futures_util::stream::once(std::future::ready(Ok::<_, std::io::Error>(body)));
    let mut form = multer::Multipart::new(stream, boundary);
    while let Ok(Some(field)) = form.next_field().await {
        if field.name() != Some("document") {
            continue;
        }
        let name = field.file_name()?.rsplit(['/', '\\']).next()?.to_owned();
        let content = field.bytes().await.ok()?;
        return (!name.is_empty()).then(|| (name, content.to_vec()));
    }
    None
}

/// Whether `white_list` admits `kind` (`isWhiteFile`).
fn admitted(white_list: &[String], kind: &str) -> bool {
    let all = kind.split_once('/').map(|(first, _)| format!("{first}/*"));
    white_list
        .iter()
        .any(|entry| entry == kind || Some(entry) == all.as_ref())
}

/// A file whose row is not committed yet (`AP6.137`). The answer carries it
/// among its extensions; it is removed when the last copy is dropped, unless
/// [`NewFile::keep`] was called.
#[derive(Clone)]
pub struct NewFile(Arc<Unkept>);

struct Unkept {
    path: PathBuf,
    kept: AtomicBool,
}

impl NewFile {
    fn new(path: PathBuf) -> Self {
        let kept = AtomicBool::new(false);
        Self(Arc::new(Unkept { path, kept }))
    }

    /// Leave the file where it is: its row is committed.
    pub fn keep(self) {
        self.0.kept.store(true, Ordering::Release);
    }

    /// The file's own name, a uuid; its directory may name the patient.
    pub(crate) fn name(&self) -> String {
        let name = self.0.path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }
}

impl Drop for Unkept {
    fn drop(&mut self) {
        if *self.kept.get_mut() {
            return;
        }
        if let Err(error) = std::fs::remove_file(&self.path) {
            tracing::error!(cause = %error.kind(), "a file with no document was not removed");
        }
    }
}

/// Write a new file that only its owner can read.
fn write_private(dir: &Path, name: &str, content: &[u8]) -> std::io::Result<NewFile> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
        builder.mode(0o700);
        options.mode(0o600);
    }
    builder.create(dir)?;
    let path = dir.join(name);
    let mut opened = options.open(&path)?;
    // From here the file is this request's to remove, half-written or whole.
    let file = NewFile::new(path);
    opened.write_all(content)?;
    Ok(file)
}

/// A file accepted for storing.
struct Accepted<'a> {
    pid: i64,
    name: &'a str,
    content: &'a [u8],
    mimetype: &'a str,
    category: Option<i64>,
}

/// An export's file, to store as a document of no patient (`fhir:FH7.338`).
pub(crate) struct ExportFile<'a> {
    /// The job's number.
    pub(crate) job: i64,
    /// The category exports are filed in.
    pub(crate) category: i64,
    /// The name it is downloaded by.
    pub(crate) name: &'a str,
    /// The username of the owner.
    pub(crate) owner: &'a str,
    /// The resources, a line each.
    pub(crate) content: &'a [u8],
}

/// Write an export's file and its row, encrypted as any document is; the
/// document's uuid, and the file, to keep once `conn`'s transaction is
/// committed.
///
/// # Errors
///
/// A [`Failure`] when the database, a key, or the disk fails.
pub(crate) async fn store_export(
    conn: &mut PgConnection,
    site: &SiteKeys,
    file: &ExportFile<'_>,
) -> Result<(uuid::Uuid, NewFile), Failure> {
    let encrypted = php_bool(&global(conn, "drive_encryption", "1").await?);
    let written = site
        .encrypt_for_filesystem(conn, file.content, encrypted)
        .await?;
    let drive_uuid = documents::new_uuid(conn, true).await?;
    let uuid = documents::new_uuid(conn, false).await?;
    let disk_name = drive_uuid.to_string();
    let dir = std::path::absolute(site.site_dir())?
        .join("documents")
        .join("system-fhir-export")
        .join(file.job.to_string());
    let on_disk = write_private(&dir, &disk_name, &written)?;
    let url = format!("file://{}", dir.join(&disk_name).display());
    let new = documents::New {
        id: encounters::next_number(conn).await?,
        uuid,
        drive_uuid,
        pid: 0,
        name: file.name,
        mimetype: "application/fhir+ndjson",
        url: &url,
        size: i64::try_from(file.content.len()).unwrap_or(i64::MAX),
        hash: &digest(file.content),
        owner: file.owner,
        encounter: 0,
        encrypted,
        category: Some(file.category),
    };
    documents::insert(conn, &new).await?;
    export_jobs::attach(conn, new.id, file.job).await?;
    Ok((uuid, on_disk))
}

/// A content's SHA3-512 digest, in hexadecimal.
fn digest(content: &[u8]) -> String {
    Sha3_512::digest(content)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// Write the file and its row (`AP6.95`, `AP6.96`); the file is removed
/// unless what this answers is kept (`AP6.137`).
#[allow(
    clippy::cast_possible_truncation,
    reason = "the encounter saturates at the column's limit, as MySQL stores it"
)]
async fn store(
    conn: &mut PgConnection,
    site: &SiteKeys,
    upload: &Upload<'_>,
    file: &Accepted<'_>,
) -> Result<NewFile, Failure> {
    let encrypted = php_bool(&global(conn, "drive_encryption", "1").await?);
    let written = site
        .encrypt_for_filesystem(conn, file.content, encrypted)
        .await?;
    let drive_uuid = documents::new_uuid(conn, true).await?;
    let uuid = documents::new_uuid(conn, false).await?;
    let dir = std::path::absolute(site.site_dir())?
        .join("documents")
        .join(file.pid.to_string());
    let disk_name = drive_uuid.to_string();
    let on_disk = write_private(&dir, &disk_name, &written)?;
    let url = format!("file://{}", dir.join(&disk_name).display());
    let hash = digest(file.content);
    let encounter = mysql_number(&parameter(upload.query, "eid"));
    let new = documents::New {
        id: encounters::next_number(conn).await?,
        uuid,
        drive_uuid,
        pid: file.pid,
        name: &file.name.chars().take(255).collect::<String>(),
        mimetype: file.mimetype,
        url: &url,
        size: i64::try_from(file.content.len()).unwrap_or(i64::MAX),
        hash: &hash,
        owner: upload.username,
        encounter: encounter.round() as i64,
        encrypted,
        category: file.category,
    };
    documents::insert(conn, &new).await?;
    Ok(on_disk)
}

/// `POST /api/patient/:pid/document` (`AP6.95`). An answer that stored a
/// document carries its [`NewFile`], to keep once `conn`'s transaction is
/// committed.
///
/// # Errors
///
/// A [`Failure`] when the database, a key, or the disk fails.
pub async fn create(
    conn: &mut PgConnection,
    site: &SiteKeys,
    pid_text: &str,
    upload: &Upload<'_>,
) -> Result<Response, Failure> {
    fill_missing_uuids(conn, Table::Documents).await?;
    let digits = !pid_text.is_empty() && pid_text.bytes().all(|b| b.is_ascii_digit());
    let pid = if digits {
        patient(conn, pid_text).await?
    } else {
        None
    };
    let Some(pid) = pid else {
        return Ok(refused("pid", "Invalid pid"));
    };
    let Some((name, content)) = file_part(upload.content_type, upload.body).await else {
        return Ok(refused("document", "A valid document file is required"));
    };
    let method = global(conn, "document_storage_method", "0").await?;
    if method != "0" {
        let message = "CouchDB documents are not supported";
        return Ok(crate::api::failure(StatusCode::NOT_IMPLEMENTED, message, 0));
    }
    let mimetype = crate::media_type::of(&content);
    let secure = global(conn, "secure_upload", "1").await?;
    if php_bool(&secure) && !admitted(&documents::white_list(conn).await?, mimetype) {
        return Ok(nothing());
    }
    let Ok(category) = category(conn, &parameter(upload.query, "path")).await? else {
        return Ok(nothing());
    };
    if content.is_empty() {
        return Ok(nothing());
    }
    let file = Accepted {
        pid,
        name: &name,
        content: &content,
        mimetype,
        category,
    };
    let on_disk = store(conn, site, upload, &file).await?;
    let mut answer = Json(true).into_response();
    answer.extensions_mut().insert(on_disk);
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{admitted, attachment, file_of, write_private};

    /// `AP6.137`: a file stays only when it is kept, and one that was there
    /// before is not removed.
    #[test]
    fn a_new_file_is_removed_unless_kept() {
        let dir = tempfile::tempdir().expect("directory");
        let path = dir.path().join("a");
        let file = write_private(dir.path(), "a", b"one").expect("write");
        let copy = file.clone();
        drop(file);
        assert!(path.exists(), "a copy is left");
        drop(copy);
        assert!(!path.exists(), "removed");
        let file = write_private(dir.path(), "a", b"two").expect("write");
        assert_eq!(file.name(), "a");
        file.keep();
        assert!(write_private(dir.path(), "a", b"three").is_err());
        assert_eq!(std::fs::read(&path).expect("kept"), b"two");
    }

    #[test]
    fn a_name_is_given_as_symfony_gives_it() {
        assert_eq!(attachment("note.txt"), "attachment; filename=note.txt");
        assert_eq!(
            attachment("a card.pdf"),
            "attachment; filename=\"a card.pdf\""
        );
        assert_eq!(attachment("../x"), "attachment; filename=x");
        assert_eq!(attachment(".."), "attachment; filename=document");
        assert_eq!(
            attachment("é 1%.txt"),
            "attachment; filename=\"_ 1_.txt\"; filename*=utf-8''%C3%A9%201%25.txt"
        );
        assert!(!attachment("a\r\nSet-Cookie: x").contains('\n'));
    }

    #[test]
    fn a_stored_url_cannot_leave_the_documents() {
        let site = Path::new("/site");
        assert_eq!(
            file_of(site, "file:///old/documents/7/abc", Some(1)).as_deref(),
            Some(Path::new("/site/documents/7/abc"))
        );
        assert_eq!(
            file_of(site, "file:///etc/passwd", Some(1)).as_deref(),
            Some(Path::new("/site/documents/etc/passwd"))
        );
        assert_eq!(file_of(site, "file:///a/../x", Some(1)), None);
        assert_eq!(file_of(site, "file:///a/..", Some(1)), None);
        assert_eq!(file_of(site, "", Some(1)), None);
        // AP6.94, MG3.14. A null depth differs from an explicit zero.
        let url = "file:///old/documents/7/abc";
        assert_eq!(file_of(site, url, None), Some(site.join("documents/7/abc")));
        assert_eq!(
            file_of(site, url, Some(0)),
            Some(site.join("documents/abc"))
        );
    }

    #[test]
    fn the_white_list_admits_a_type_or_its_family() {
        let list = ["application/pdf".to_owned(), "image/*".to_owned()];
        assert!(admitted(&list, "application/pdf"));
        assert!(admitted(&list, "image/png"));
        assert!(!admitted(&list, "text/plain"));
    }
}

/// Properties over random input (the `tasks.md` "Fuzzing" item, uploads):
/// a stored path, a file's name and an upload's body come from outside, so
/// none may panic, leave the documents, or break a header.
#[cfg(test)]
mod properties {
    use std::path::{Component, Path};

    use axum::http::HeaderValue;
    use proptest::prelude::*;

    use super::{admitted, attachment, file_of, file_part};

    /// A path-like text: separators, dots and names, or anything.
    fn path_text() -> impl Strategy<Value = String> {
        prop_oneof![
            prop::collection::vec(
                prop_oneof![
                    Just("..".to_owned()),
                    Just(".".to_owned()),
                    Just(String::new()),
                    "[a-z0-9]{1,6}",
                    ".{1,4}",
                ],
                0..6
            )
            .prop_map(|parts| format!("file:///{}", parts.join("/"))),
            ".{0,40}",
        ]
    }

    /// A multipart body with one part, its name and file name chosen.
    fn upload() -> impl Strategy<Value = (String, Vec<u8>)> {
        (
            prop_oneof![Just("document".to_owned()), "[a-z]{0,8}"],
            prop_oneof!["[a-zA-Z0-9 ._/\\\\-]{0,16}", ".{0,16}"],
            prop::collection::vec(any::<u8>(), 0..64),
        )
            .prop_map(|(field, name, content)| {
                let mut body = format!(
                    "--b\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\n\r\n"
                )
                .into_bytes();
                body.extend(content);
                body.extend(b"\r\n--b--\r\n");
                ("multipart/form-data; boundary=b".to_owned(), body)
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn a_stored_path_stays_in_the_documents(url in path_text(), depth in any::<i16>()) {
            let site = Path::new("/site");
            if let Some(path) = file_of(site, &url, Some(depth)) {
                prop_assert!(path.starts_with("/site/documents"), "{}", path.display());
                let below = path.strip_prefix("/site/documents").unwrap();
                prop_assert!(below.components().all(|c| matches!(c, Component::Normal(_))));
            }
        }

        #[test]
        fn any_name_is_a_valid_disposition(name in ".{0,40}") {
            let disposition = attachment(&name);
            prop_assert!(disposition.starts_with("attachment; filename="));
            prop_assert!(HeaderValue::from_str(&disposition).is_ok(), "{disposition:?}");
            prop_assert!(disposition.is_ascii());
        }

        #[test]
        fn any_upload_gives_a_bare_name_or_none((content_type, body) in upload()) {
            let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
            if let Some((name, _)) = runtime.block_on(file_part(Some(&content_type), &body)) {
                prop_assert!(!name.is_empty());
                prop_assert!(!name.contains('/') && !name.contains('\\'), "{name:?}");
            }
        }

        #[test]
        fn any_body_or_type_is_read_without_a_panic(
            content_type in prop::option::of(".{0,40}"),
            body in prop::collection::vec(any::<u8>(), 0..128),
        ) {
            let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
            let _ = runtime.block_on(file_part(content_type.as_deref(), &body));
        }

        #[test]
        fn the_white_list_reads_any_type(kind in ".{0,20}", list in prop::collection::vec(".{0,12}", 0..4)) {
            let _ = admitted(&list, &kind);
            prop_assert!(admitted(std::slice::from_ref(&kind), &kind));
        }
    }
}
