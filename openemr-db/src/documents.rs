//! Patient documents' rows (`spec/api` `AP6.92`–`AP6.96`).

use sqlx::PgConnection;
use std::path::{Path, PathBuf};
use uuid::Uuid;

use crate::Error;
use crate::password::comb_uuid;

/// A category's id and its parent's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Category {
    /// The category.
    pub id: i64,
    /// The category it is in.
    pub parent: i64,
}

/// The category whose name, without spaces, is `name`, whatever the case;
/// the lowest id when several are (`AP6.92`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn category(conn: &mut PgConnection, name: &str) -> Result<Option<Category>, Error> {
    let row = sqlx::query!(
        r#"SELECT id::bigint AS "id!", parent::bigint AS "parent!" FROM categories
           WHERE replace(name, ' ', '') COLLATE openemr_ci = $1 ORDER BY id LIMIT 1"#,
        name
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|r| Category {
        id: r.id,
        parent: r.parent,
    }))
}

/// A document as a list shows it.
#[derive(Debug, Clone)]
pub struct Listed {
    /// `documents.id`.
    pub id: i64,
    /// The name.
    pub name: Option<String>,
    /// The digest.
    pub hash: Option<String>,
    /// The media type.
    pub mimetype: Option<String>,
    /// `YYYY-MM-DD`.
    pub docdate: Option<String>,
}

/// The documents of patient `pid` in `category`, those deleted left out.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn list(conn: &mut PgConnection, category: i64, pid: i64) -> Result<Vec<Listed>, Error> {
    let rows = sqlx::query_as!(
        Listed,
        r#"SELECT d.id::bigint AS "id!", d.name, d.hash, d.mimetype,
                  to_char(d.docdate, 'YYYY-MM-DD') AS docdate
           FROM documents d JOIN categories_to_documents c ON c.document_id = d.id
           WHERE c.category_id = $1::bigint AND d.foreign_id = $2 AND d.deleted = 0
           ORDER BY d.id"#,
        category,
        pid
    )
    .fetch_all(conn)
    .await?;
    Ok(rows)
}

/// What reading a document's file needs.
#[derive(Debug, Clone)]
pub struct Stored {
    /// The patient.
    pub pid: Option<i64>,
    /// The name.
    pub name: Option<String>,
    /// The media type.
    pub mimetype: Option<String>,
    /// Where the file was written.
    pub url: Option<String>,
    /// How many of `url`'s directories are below `documents`.
    pub path_depth: Option<i16>,
    /// Whether the content is encrypted.
    pub encrypted: bool,
    /// Whether it is deleted.
    pub deleted: bool,
    /// Whether it is kept in `CouchDB`.
    pub couch: bool,
}

/// The document `id`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn stored(conn: &mut PgConnection, id: i64) -> Result<Option<Stored>, Error> {
    let row = sqlx::query_as!(
        Stored,
        r#"SELECT foreign_id AS pid, name, mimetype, url, path_depth,
                  encrypted <> 0 AS "encrypted!", deleted <> 0 AS "deleted!",
                  (coalesce(couch_docid, '') <> '' AND coalesce(couch_revid, '') <> '') AS "couch!"
           FROM documents WHERE id::bigint = $1"#,
        id
    )
    .fetch_optional(conn)
    .await?;
    Ok(row)
}

/// The `aco_spec` of each category the document `id` is in.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn access_specs(conn: &mut PgConnection, id: i64) -> Result<Vec<String>, Error> {
    let specs = sqlx::query_scalar!(
        r#"SELECT coalesce(c.aco_spec, '') AS "spec!"
           FROM categories c JOIN categories_to_documents d ON d.category_id = c.id
           WHERE d.document_id::bigint = $1"#,
        id
    )
    .fetch_all(conn)
    .await?;
    Ok(specs)
}

/// The sensitivity of the encounter the document `id` was filed under.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn sensitivity(conn: &mut PgConnection, id: i64) -> Result<Option<String>, Error> {
    let found = sqlx::query_scalar!(
        "SELECT e.sensitivity FROM documents d
           JOIN form_encounter e ON e.encounter = d.encounter_id AND e.pid = d.foreign_id
           WHERE d.id::bigint = $1 ORDER BY e.id LIMIT 1",
        id
    )
    .fetch_optional(conn)
    .await?;
    Ok(found.flatten())
}

/// The active entries of `files_white_list`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn white_list(conn: &mut PgConnection) -> Result<Vec<String>, Error> {
    let types = sqlx::query_scalar!(
        "SELECT option_id FROM list_options \
         WHERE list_id COLLATE openemr_ci = 'files_white_list' AND activity = 1"
    )
    .fetch_all(conn)
    .await?;
    Ok(types)
}

/// A new uuid for a document's file or row, recorded in `uuid_registry`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn new_uuid(conn: &mut PgConnection, drive: bool) -> Result<Uuid, Error> {
    let uuid = comb_uuid();
    let table = if drive { "" } else { "documents" };
    sqlx::query!(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, \
           document_drive, mapped, created) \
         VALUES ($1, $2, '', '', '', $3, 0, CURRENT_TIMESTAMP(0))",
        uuid,
        table,
        i16::from(drive)
    )
    .execute(conn)
    .await?;
    Ok(uuid)
}

/// A document to store (`AP6.95`).
#[derive(Debug, Clone)]
pub struct New<'a> {
    /// `documents.id`.
    pub id: i64,
    /// The row's uuid.
    pub uuid: Uuid,
    /// The file's name on disk.
    pub drive_uuid: Uuid,
    /// The patient.
    pub pid: i64,
    /// The name the client gave.
    pub name: &'a str,
    /// The media type.
    pub mimetype: &'a str,
    /// Where the file is.
    pub url: &'a str,
    /// The content's size.
    pub size: i64,
    /// The content's SHA3-512 digest.
    pub hash: &'a str,
    /// The username of the owner.
    pub owner: &'a str,
    /// The encounter, or 0.
    pub encounter: i64,
    /// Whether the file is encrypted.
    pub encrypted: bool,
    /// The category, if any.
    pub category: Option<i64>,
}

/// Store the row of a new document and file it under its category.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn insert(conn: &mut PgConnection, new: &New<'_>) -> Result<(), Error> {
    sqlx::query!(
        "INSERT INTO documents (id, uuid, type, size, date, url, mimetype, owner, revision, \
           foreign_id, docdate, hash, name, drive_uuid, storagemethod, path_depth, \
           encounter_id, encrypted) \
         VALUES ($1::bigint, $2, 'file_url', $3::bigint, LOCALTIMESTAMP(0), $4, $5, \
           (SELECT id FROM users WHERE username = $6 ORDER BY id LIMIT 1), \
           CURRENT_TIMESTAMP(0), $7, CURRENT_DATE, $8, $9, $10, 0, 1, $11, $12)",
        new.id,
        new.uuid,
        new.size,
        new.url,
        new.mimetype,
        new.owner,
        new.pid,
        new.hash,
        new.name,
        new.drive_uuid,
        new.encounter,
        i16::from(new.encrypted)
    )
    .execute(&mut *conn)
    .await?;
    if let Some(category) = new.category {
        sqlx::query!(
            "INSERT INTO categories_to_documents (category_id, document_id) \
             VALUES ($1::bigint, $2::bigint)",
            category,
            new.id
        )
        .execute(conn)
        .await?;
    }
    Ok(())
}

/// Where OpenEMR finds a document's file (`Document::get_filesystem_filepath`):
/// the URL without its scheme (up to the last `://`), then the site's
/// `documents` directory, the URL's last `path_depth` directories, and its
/// file name. `None` for an empty name or a `..` part.
#[must_use]
pub fn file_path(site_dir: &Path, url: &str, path_depth: Option<u32>) -> Option<PathBuf> {
    let path = url.rfind("://").map_or(url, |i| &url[i + 3..]);
    let mut parts: Vec<&str> = path.split('/').collect();
    let name = parts.pop().filter(|n| !n.is_empty())?;
    let depth = usize::try_from(path_depth.unwrap_or(1))
        .ok()?
        .min(parts.len());
    let directories = &parts[parts.len() - depth..];
    if directories
        .iter()
        .chain([&name])
        .any(|p| *p == ".." || *p == ".")
    {
        return None;
    }
    let mut file = site_dir.join("documents");
    for directory in directories.iter().filter(|d| !d.is_empty()) {
        file.push(directory);
    }
    file.push(name);
    let relative = file.strip_prefix(site_dir.join("documents")).ok()?;
    relative
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
        .then_some(file)
}
