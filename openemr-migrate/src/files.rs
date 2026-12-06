//! The document file checks (`MG3.14`): each `documents` row kept on disk
//! has its file under the site directory, with the stored digest.

use std::path::{Path, PathBuf};

use sha1::Sha1;
use sha3::Sha3_512;
use sqlx::{PgConnection, Row as _};

use crate::run::Error;
use crate::verify::LISTED;

/// The file checks' part of the verifier's report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileCheck {
    /// Files found, with their digest checked where there was one.
    pub checked: u64,
    /// Encrypted files found but not digested: the stored hash is of the
    /// plain text.
    pub encrypted_unchecked: u64,
    /// Deleted documents, not looked for.
    pub deleted: u64,
    /// Expired documents, not looked for.
    pub expired: u64,
    /// Documents in `CouchDB`, which the verifier cannot yet check; any fails
    /// verification.
    pub in_couchdb: u64,
    /// Files missing, unreadable, at an unsafe path, or with another digest.
    pub failed: u64,
    /// The first [`LISTED`] failures.
    pub failures: Vec<String>,
}

impl FileCheck {
    /// Every document checked and found as stored.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.failed == 0 && self.in_couchdb == 0
    }

    fn fail(&mut self, id: i64, why: &str) {
        self.failed += 1;
        if self.failures.len() < LISTED {
            self.failures.push(format!("document {id}: {why}"));
        }
    }
}

/// Where OpenEMR finds a document's file (`Document::get_filesystem_filepath`):
/// the URL without its scheme (up to the last `://`), then the site's
/// `documents` directory, the URL's last `path_depth` directories, and its
/// file name. `None` for an empty name or a `..` part.
#[must_use]
pub fn file_path(site_dir: &Path, url: &str, path_depth: u32) -> Option<PathBuf> {
    let path = url.rfind("://").map_or(url, |i| &url[i + 3..]);
    let mut parts: Vec<&str> = path.split('/').collect();
    let name = parts.pop().filter(|n| !n.is_empty())?;
    let depth = usize::try_from(path_depth).ok()?.min(parts.len());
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
    Some(file)
}

/// The digest OpenEMR stored, by its length
/// (`Document::get_hash_algo_title`): SHA-1 hex when shorter than 50
/// characters, otherwise SHA3-512 hex.
///
/// # Errors
///
/// The file's read error.
pub fn digest(file: &Path, stored: &str) -> std::io::Result<String> {
    fn hash<D: sha1::Digest>(mut reader: impl std::io::Read) -> std::io::Result<String> {
        let mut digest = D::new();
        let mut buffer = vec![0; 1 << 16];
        loop {
            let n = reader.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            digest.update(&buffer[..n]);
        }
        Ok(digest.finalize().iter().fold(String::new(), |mut s, b| {
            use std::fmt::Write as _;
            let _ = write!(s, "{b:02x}");
            s
        }))
    }
    let reader = std::fs::File::open(file)?;
    if stored.len() < 50 {
        hash::<Sha1>(reader)
    } else {
        hash::<Sha3_512>(reader)
    }
}

/// Check every `documents` row of `pg` against `site_dir`.
///
/// # Errors
///
/// [`Error::Target`] when the rows cannot be read.
pub async fn check(pg: &mut PgConnection, site_dir: &Path) -> Result<FileCheck, Error> {
    let rows = sqlx::query(
        "SELECT id::int8, url, hash, encrypted::int4, coalesce(path_depth, 0)::int4, deleted::int4,
                coalesce(date_expires <= localtimestamp, false), storagemethod::int4
           FROM documents WHERE type = 'file_url' ORDER BY id",
    )
    .fetch_all(&mut *pg)
    .await?;
    let mut report = FileCheck::default();
    for row in rows {
        let id: i64 = row.try_get(0)?;
        let url: Option<String> = row.try_get(1)?;
        let hash: Option<String> = row.try_get(2)?;
        let encrypted: i32 = row.try_get(3)?;
        let depth: i32 = row.try_get(4)?;
        let (deleted, expired): (i32, bool) = (row.try_get(5)?, row.try_get(6)?);
        let storage: i32 = row.try_get(7)?;
        if deleted != 0 {
            report.deleted += 1;
            continue;
        }
        if expired {
            report.expired += 1;
            continue;
        }
        if storage == 1 {
            report.in_couchdb += 1;
            continue;
        }
        let depth = u32::try_from(depth).unwrap_or(0);
        let Some(file) = file_path(site_dir, url.as_deref().unwrap_or_default(), depth) else {
            report.fail(id, "its url gives no safe file name");
            continue;
        };
        if !file.is_file() {
            report.fail(id, "its file is missing");
            continue;
        }
        let stored = hash.unwrap_or_default();
        if encrypted != 0 {
            report.encrypted_unchecked += 1;
            continue;
        }
        if !stored.is_empty() {
            match digest(&file, &stored) {
                Ok(found) if found.eq_ignore_ascii_case(&stored) => {}
                Ok(_) => {
                    report.fail(id, "its file's digest differs from the stored hash");
                    continue;
                }
                Err(e) => {
                    report.fail(id, &format!("its file cannot be read: {e}"));
                    continue;
                }
            }
        }
        report.checked += 1;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_found_as_openemr_finds_them() {
        let site = Path::new("/srv/site");
        let at = |url, depth| file_path(site, url, depth).map(|p| p.display().to_string());
        assert_eq!(
            at("file:///var/www/openemr/sites/default/documents/7/a.pdf", 1).as_deref(),
            Some("/srv/site/documents/7/a.pdf")
        );
        assert_eq!(
            at("file:///old/host/documents/encounters/7/b.pdf", 2).as_deref(),
            Some("/srv/site/documents/encounters/7/b.pdf")
        );
        assert_eq!(
            at("x://y://documents/7/c.pdf", 1).as_deref(),
            Some("/srv/site/documents/7/c.pdf")
        );
        assert_eq!(
            at("file:///a/b/c.pdf", 0).as_deref(),
            Some("/srv/site/documents/c.pdf")
        );
        assert_eq!(at("c.pdf", 3).as_deref(), Some("/srv/site/documents/c.pdf"));
        assert_eq!(at("file:///a/../c.pdf", 1), None);
        assert_eq!(at("file:///a/b/", 1), None);
    }

    #[test]
    fn the_digest_is_chosen_by_the_stored_length() {
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join("hello");
        std::fs::write(&file, "hello").expect("write");
        assert_eq!(
            digest(&file, "short").expect("sha1"),
            "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d"
        );
        let sha3 = digest(&file, &"x".repeat(128)).expect("sha3");
        assert_eq!(sha3.len(), 128);
        assert!(
            sha3.starts_with("75d527c368f2efe848ecf6b073a36767800805e9eef2b1857d5f984f036eb6df")
        );
    }
}
