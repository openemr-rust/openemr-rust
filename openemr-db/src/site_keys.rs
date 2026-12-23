//! The site's encryption keys, found where OpenEMR's `CryptoGen` keeps
//! them (AC4.57): a key pair per key version, `<word>a` and `<word>b`.
//!
//! Database values use the drive keys, files in the site's
//! `documents/logs_and_misc/methods` directory. From version 5 each file
//! holds its key encrypted under the database keys of the same name, rows of
//! the `keys` table; up to version 4 a file holds the key in base64.
//! Keeping the two apart means neither a database dump nor a copy of the
//! site directory alone reads the data.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use openemr_auth::cryptogen::{self, CURRENT_VERSION, CryptoError, KeyPair};
use sqlx::{Connection as _, PgConnection};

/// Why a key or a value could not be had. The messages name the key's label,
/// never its bytes.
#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    /// A key is missing, and was not to be made here.
    #[error("site key {0} is missing")]
    Missing(String),
    /// A drive key file could not be read or written.
    #[error("site key file {0} could not be read")]
    Unreadable(String),
    /// A stored key or value is not readable.
    #[error("site key {label}: {source}")]
    Crypto {
        /// The key, or the value's version.
        label: String,
        /// What failed.
        source: CryptoError,
    },
    /// The database failed.
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
}

/// The word OpenEMR names a key version by (`KeyVersion::toString`).
#[must_use]
pub fn version_word(version: u8) -> Option<&'static str> {
    const WORDS: [&str; 7] = ["one", "two", "three", "four", "five", "six", "seven"];
    WORDS.get(usize::from(version).checked_sub(1)?).copied()
}

/// The keys of one site.
#[derive(Debug, Clone)]
pub struct SiteKeys {
    site_dir: PathBuf,
    methods: PathBuf,
}

impl SiteKeys {
    /// The keys of the site whose directory is `site_dir`
    /// (`OE_SITE_DIR`, such as `sites/default`).
    #[must_use]
    pub fn new(site_dir: &Path) -> Self {
        Self {
            site_dir: site_dir.to_path_buf(),
            methods: site_dir.join("documents/logs_and_misc/methods"),
        }
    }

    /// The site's directory.
    #[must_use]
    pub fn site_dir(&self) -> &Path {
        &self.site_dir
    }

    /// Read a database value (`decryptFromDatabase`): empty stays empty, a
    /// value with no version prefix is in the clear, any other is decrypted
    /// with the drive keys of its version.
    ///
    /// # Errors
    ///
    /// A [`KeyError`] when the keys cannot be had or the value does not
    /// authenticate.
    pub async fn decrypt_from_database(
        &self,
        conn: &mut PgConnection,
        value: &str,
    ) -> Result<Vec<u8>, KeyError> {
        let Ok(version) = cryptogen::version_of(value) else {
            return Ok(value.as_bytes().to_vec());
        };
        let keys = self.drive_pair(conn, version).await?;
        cryptogen::decrypt(value, &keys).map_err(|source| KeyError::Crypto {
            label: format!("{version:03}"),
            source,
        })
    }

    /// The drive key pair that reads values of `version`. Versions 2 and 3
    /// share the version 2 keys, as `aes256DecryptTwo` does.
    ///
    /// # Errors
    ///
    /// A [`KeyError`] when a file or a database key is missing or unreadable.
    pub async fn drive_pair(
        &self,
        conn: &mut PgConnection,
        version: u8,
    ) -> Result<KeyPair, KeyError> {
        let version = if version == 3 { 2 } else { version };
        let word =
            version_word(version).ok_or_else(|| KeyError::Missing(format!("{version:03}")))?;
        Ok(KeyPair {
            encryption: self.drive_key(conn, &format!("{word}a"), version).await?,
            authentication: self.drive_key(conn, &format!("{word}b"), version).await?,
        })
    }

    async fn drive_key(
        &self,
        conn: &mut PgConnection,
        label: &str,
        version: u8,
    ) -> Result<Vec<u8>, KeyError> {
        let path = self.methods.join(label);
        let contents = match std::fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(KeyError::Missing(label.to_owned()));
            }
            Err(_) => return Err(KeyError::Unreadable(label.to_owned())),
        };
        let crypto = |source| KeyError::Crypto {
            label: label.to_owned(),
            source,
        };
        let key = if version <= 4 {
            STANDARD
                .decode(contents.trim_end())
                .map_err(|_| crypto(CryptoError::Malformed))?
        } else {
            let file_version = cryptogen::version_of(&contents).map_err(crypto)?;
            let word =
                version_word(file_version).ok_or_else(|| crypto(CryptoError::NotStandard))?;
            let database = KeyPair {
                encryption: database_key(conn, &format!("{word}a")).await?,
                authentication: database_key(conn, &format!("{word}b")).await?,
            };
            cryptogen::decrypt(&contents, &database).map_err(crypto)?
        };
        if key.is_empty() {
            return Err(KeyError::Missing(label.to_owned()));
        }
        Ok(key)
    }
}

impl SiteKeys {
    /// Write a database value (`encryptForDatabase`): empty stays empty;
    /// with `database_encryption` off the value is stored as it is;
    /// otherwise it is encrypted under the current version's drive keys,
    /// which are made first if missing (AC4.61).
    ///
    /// # Errors
    ///
    /// A [`KeyError`] when a key cannot be read, made, or stored.
    pub async fn encrypt_for_database(
        &self,
        conn: &mut PgConnection,
        value: &str,
        database_encryption: bool,
    ) -> Result<String, KeyError> {
        if value.is_empty() || !database_encryption {
            return Ok(value.to_owned());
        }
        let keys = self.current_pair(conn).await?;
        cryptogen::encrypt(value.as_bytes(), &keys).map_err(|source| KeyError::Crypto {
            label: format!("{CURRENT_VERSION:03}"),
            source,
        })
    }

    /// Write a file's content (`encryptForFilesystem`, `AP6.96`): empty
    /// stays empty; with `drive_encryption` off it is stored as it is;
    /// otherwise it is encrypted under the current version's database keys,
    /// which are made first if missing.
    ///
    /// # Errors
    ///
    /// A [`KeyError`] when a key cannot be read, made, or stored.
    pub async fn encrypt_for_filesystem(
        &self,
        conn: &mut PgConnection,
        content: &[u8],
        drive_encryption: bool,
    ) -> Result<Vec<u8>, KeyError> {
        if content.is_empty() || !drive_encryption {
            return Ok(content.to_vec());
        }
        let word =
            version_word(CURRENT_VERSION).ok_or_else(|| KeyError::Missing("current".to_owned()))?;
        let keys = KeyPair {
            encryption: database_key_or_make(conn, &format!("{word}a")).await?,
            authentication: database_key_or_make(conn, &format!("{word}b")).await?,
        };
        cryptogen::encrypt(content, &keys)
            .map(String::into_bytes)
            .map_err(|source| KeyError::Crypto {
                label: format!("{CURRENT_VERSION:03}"),
                source,
            })
    }

    /// Read a file's content (`decryptFromFilesystem`): content with no
    /// version prefix is in the clear, any other is decrypted with the
    /// database keys of its version.
    ///
    /// # Errors
    ///
    /// A [`KeyError`] when the keys cannot be had or the content does not
    /// authenticate.
    pub async fn decrypt_from_filesystem(
        &self,
        conn: &mut PgConnection,
        content: &[u8],
    ) -> Result<Vec<u8>, KeyError> {
        let text = std::str::from_utf8(content).ok();
        let Some((text, version)) =
            text.and_then(|text| Some((text, cryptogen::version_of(text).ok()?)))
        else {
            return Ok(content.to_vec());
        };
        let named = if version == 3 { 2 } else { version };
        let word = version_word(named).ok_or_else(|| KeyError::Missing(format!("{named:03}")))?;
        let keys = KeyPair {
            encryption: database_key(conn, &format!("{word}a")).await?,
            authentication: database_key(conn, &format!("{word}b")).await?,
        };
        cryptogen::decrypt(text, &keys).map_err(|source| KeyError::Crypto {
            label: format!("{version:03}"),
            source,
        })
    }

    /// The first of the current version's drive key files that is missing.
    fn missing_drive_key(&self) -> Result<Option<String>, KeyError> {
        let word =
            version_word(CURRENT_VERSION).ok_or_else(|| KeyError::Missing("current".to_owned()))?;
        Ok(["a", "b"]
            .into_iter()
            .map(|half| format!("{word}{half}"))
            .find(|label| !self.methods.join(label).exists()))
    }

    /// Make the current version's drive keys if they are missing and
    /// `database_encryption` is on, on a connection of its own (`AC4.61`).
    ///
    /// Call it before a transaction that may encrypt a database value. A key
    /// file cannot be rolled back, so it is written only once the database
    /// keys that read it are committed.
    ///
    /// # Errors
    ///
    /// A [`KeyError`] when a key cannot be read, made, or stored.
    pub async fn make_missing(&self, pool: &sqlx::PgPool) -> Result<(), KeyError> {
        if self.missing_drive_key()?.is_none() {
            return Ok(());
        }
        let mut conn = pool.acquire().await?;
        let setting = crate::login::global(&mut conn, "database_encryption", "1")
            .await
            .map_err(|error| match error {
                crate::Error::Sqlx(error) => KeyError::Sqlx(error),
                other => KeyError::Sqlx(sqlx::Error::Io(std::io::Error::other(other))),
            })?;
        if !(setting.is_empty() || setting == "0") {
            self.current_pair(&mut conn).await?;
        }
        Ok(())
    }

    /// The current version's drive keys, made as `CryptoGen` makes them when
    /// missing: 32 random bytes each, written to the drive file encrypted
    /// under the database keys of the same name, which are made too when
    /// missing; then read back.
    ///
    /// In a transaction nothing is made ([`KeyError::Missing`]): the file
    /// would outlive a rollback of the keys that read it.
    async fn current_pair(&self, conn: &mut PgConnection) -> Result<KeyPair, KeyError> {
        let word =
            version_word(CURRENT_VERSION).ok_or_else(|| KeyError::Missing("current".to_owned()))?;
        if let Some(label) = self.missing_drive_key()?
            && conn.is_in_transaction()
        {
            return Err(KeyError::Missing(label));
        }
        for half in ["a", "b"] {
            let label = format!("{word}{half}");
            if self.methods.join(&label).exists() {
                continue;
            }
            let database = KeyPair {
                encryption: database_key_or_make(conn, &format!("{word}a")).await?,
                authentication: database_key_or_make(conn, &format!("{word}b")).await?,
            };
            let key = random_key()?;
            let contents =
                cryptogen::encrypt(&key, &database).map_err(|source| KeyError::Crypto {
                    label: label.clone(),
                    source,
                })?;
            write_new(&self.methods, &label, &contents)?;
        }
        self.drive_pair(conn, CURRENT_VERSION).await
    }
}

fn random_key() -> Result<Vec<u8>, KeyError> {
    let mut key = vec![0u8; 32];
    getrandom::fill(&mut key).map_err(|_| KeyError::Crypto {
        label: "random".to_owned(),
        source: CryptoError::Random,
    })?;
    Ok(key)
}

/// Write a new key file, readable by its owner only, whole or not at all. A
/// file another process wrote first is kept: it is the key.
fn write_new(dir: &Path, label: &str, contents: &str) -> Result<(), KeyError> {
    use std::io::Write as _;
    let unwritable = || KeyError::Unreadable(label.to_owned());
    std::fs::create_dir_all(dir).map_err(|_| unwritable())?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    // Written under another name, then linked, so that no one reads a part.
    let part = dir.join(format!(".{label}.{}", uuid::Uuid::new_v4().simple()));
    let written = options.open(&part).and_then(|mut file| {
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        match std::fs::hard_link(&part, dir.join(label)) {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => Err(error),
            _ => Ok(()),
        }
    });
    let _ = std::fs::remove_file(&part);
    written.map_err(|_| unwritable())
}

/// A database key, made when missing (`createDatabaseKey`); when two make
/// it at once, the first stored wins.
async fn database_key_or_make(conn: &mut PgConnection, label: &str) -> Result<Vec<u8>, KeyError> {
    match database_key(conn, label).await {
        Err(KeyError::Missing(_)) => {}
        other => return other,
    }
    let key = random_key()?;
    sqlx::query!(
        r#"INSERT INTO "keys" ("name", "value") VALUES ($1, $2) ON CONFLICT ("name") DO NOTHING"#,
        label,
        STANDARD.encode(&key)
    )
    .execute(&mut *conn)
    .await?;
    database_key(conn, label).await
}

/// A database key, a row of `keys` holding it in base64.
async fn database_key(conn: &mut PgConnection, label: &str) -> Result<Vec<u8>, KeyError> {
    let value = sqlx::query_scalar!(r#"SELECT "value" FROM "keys" WHERE "name" = $1"#, label)
        .fetch_optional(&mut *conn)
        .await?
        .flatten()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| KeyError::Missing(format!("database {label}")))?;
    STANDARD.decode(value.trim()).map_err(|_| KeyError::Crypto {
        label: format!("database {label}"),
        source: CryptoError::Malformed,
    })
}
