//! The OAuth 2 server's keys on disk and in `keys` (`AC4.146`,
//! `AC4.148`), as OpenEMR's `OAuth2KeyConfig` keeps them.

use std::path::{Path, PathBuf};

use openemr_auth::oauth_keys::{self, Signer, Verifier};
use sqlx::PgConnection;

use crate::audit::new_event;
use crate::login::global;
use crate::site_keys::SiteKeys;

/// The `keys` row of the key OpenEMR encrypts tokens with (`AC4.147`).
pub const ENCRYPTION_KEY_ROW: &str = "oauth2key";
/// The `keys` row holding the private key's passphrase.
pub const PASSPHRASE_ROW: &str = "oauth2passphrase";

/// The keys, loaded.
#[derive(Debug, Clone)]
pub struct OauthKeys {
    /// Signs tokens (RS256).
    pub signer: Signer,
    /// The public half, for `jwk` and for checking the server's own tokens.
    pub verifier: Verifier,
    /// OpenEMR's token encryption key, base64: kept, and used for nothing
    /// (`AC4.147`).
    pub encryption_key: String,
}

/// Why the keys cannot be had. Each is audited before it is returned; no
/// message holds key material.
#[derive(Debug, thiserror::Error)]
pub enum OauthKeyError {
    /// A key is unreadable, blank, or could not be made (the audited text).
    #[error("{0}")]
    Key(String),
    /// The database failed.
    #[error(transparent)]
    Db(#[from] crate::Error),
}

impl From<sqlx::Error> for OauthKeyError {
    fn from(error: sqlx::Error) -> Self {
        Self::Db(error.into())
    }
}

fn paths(site: &SiteKeys) -> (PathBuf, PathBuf) {
    let dir = site.site_dir().join("documents/certificates");
    (dir.join("oaprivate.key"), dir.join("oapublic.key"))
}

async fn row(conn: &mut PgConnection, name: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar::<_, Option<String>>("SELECT value FROM keys WHERE name = $1")
        .bind(name)
        .fetch_optional(&mut *conn)
        .await
        .map(Option::flatten)
}

/// Audit a failure (event `oauth2`, not successful) and return it.
async fn fail(conn: &mut PgConnection, text: &str) -> OauthKeyError {
    if let Err(error) = new_event(conn, "oauth2", "", "", false, text).await {
        return error.into();
    }
    OauthKeyError::Key(text.to_owned())
}

/// Make the keys when any of the four is missing, then load them
/// (`AC4.148`).
///
/// # Errors
///
/// [`OauthKeyError::Key`], audited, when a key cannot be made, read or
/// decrypted, or is blank; [`OauthKeyError::Db`] when the database fails.
pub async fn ensure(conn: &mut PgConnection, site: &SiteKeys) -> Result<OauthKeys, OauthKeyError> {
    let (private, public) = paths(site);
    let mut missing = Vec::new();
    if row(conn, ENCRYPTION_KEY_ROW).await?.is_none() {
        missing.push("encryption key");
    }
    if row(conn, PASSPHRASE_ROW).await?.is_none() {
        missing.push("passphrase");
    }
    if !private.exists() {
        missing.push("private key");
    }
    if !public.exists() {
        missing.push("public key");
    }
    if !missing.is_empty() {
        let label = if missing.len() == 4 {
            "Attempt create the first oauth2 keys: ".to_owned()
        } else {
            format!(
                "Missing oauth2 keys ({}), so attempt remove and recreate all the oauth2 keys: ",
                missing.join(", ")
            )
        };
        create(conn, site, &private, &public, &label).await?;
    }
    load(conn, site, &private, &public).await
}

async fn create(
    conn: &mut PgConnection,
    site: &SiteKeys,
    private: &Path,
    public: &Path,
    label: &str,
) -> Result<(), OauthKeyError> {
    sqlx::query("DELETE FROM keys WHERE name IN ($1, $2)")
        .bind(ENCRYPTION_KEY_ROW)
        .bind(PASSPHRASE_ROW)
        .execute(&mut *conn)
        .await?;
    for path in [private, public] {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {
                return Err(fail(
                    conn,
                    &format!("{label}an old key file could not be removed"),
                )
                .await);
            }
        }
    }
    let made = (|| {
        let key = oauth_keys::new_encryption_key()?;
        let passphrase = oauth_keys::new_passphrase()?;
        let (private_pem, public_pem) = oauth_keys::new_key_pair(&passphrase)?;
        Ok::<_, oauth_keys::KeyError>((key, passphrase, private_pem, public_pem))
    })();
    let Ok((key, passphrase, private_pem, public_pem)) = made else {
        return Err(fail(
            conn,
            &format!("{label}key construction broken during oauth2"),
        )
        .await);
    };
    if write_files(private, public, &private_pem, &public_pem).is_err() {
        return Err(fail(conn, &format!("{label}the key files could not be written")).await);
    }
    let setting = global(conn, "database_encryption", "1").await?;
    let encrypt = !(setting.is_empty() || setting == "0");
    for (name, value) in [
        (ENCRYPTION_KEY_ROW, key.as_str()),
        (PASSPHRASE_ROW, passphrase.as_str()),
    ] {
        let Ok(stored) = site.encrypt_for_database(conn, value, encrypt).await else {
            return Err(fail(
                conn,
                &format!("{label}the site keys cannot be read or made"),
            )
            .await);
        };
        sqlx::query("INSERT INTO keys (name, value) VALUES ($1, $2)")
            .bind(name)
            .bind(stored)
            .execute(&mut *conn)
            .await?;
    }
    new_event(conn, "oauth2", "", "", true, &format!("{label}Successful")).await?;
    Ok(())
}

/// The files, modes as OpenEMR sets them: the directory 0750, the private
/// key 0640, the public key 0660.
fn write_files(
    private: &Path,
    public: &Path,
    private_pem: &str,
    public_pem: &str,
) -> std::io::Result<()> {
    let dir = private.parent().unwrap_or(Path::new("."));
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o750);
    }
    builder.create(dir)?;
    for (path, contents, mode) in [(private, private_pem, 0o640), (public, public_pem, 0o660)] {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(mode);
        }
        #[cfg(not(unix))]
        let _ = mode;
        std::io::Write::write_all(&mut options.open(path)?, contents.as_bytes())?;
        // As OpenEMR's chmod: the mode exactly, whatever the umask.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
        }
    }
    Ok(())
}

async fn secret(
    conn: &mut PgConnection,
    site: &SiteKeys,
    name: &str,
    what: &str,
) -> Result<String, OauthKeyError> {
    let Some(stored) = row(conn, name).await? else {
        return Err(fail(
            conn,
            &format!("oauth2 ConfigKeyPairs: oauth2 {what} is missing"),
        )
        .await);
    };
    let Ok(bytes) = site.decrypt_from_database(conn, &stored).await else {
        return Err(fail(
            conn,
            &format!("oauth2 ConfigKeyPairs: oauth2 {what} decryption failed"),
        )
        .await);
    };
    match String::from_utf8(bytes) {
        Ok(value) if !value.is_empty() => Ok(value),
        _ => Err(fail(
            conn,
            &format!("oauth2 ConfigKeyPairs: oauth2 {what} was blank after it was decrypted"),
        )
        .await),
    }
}

async fn load(
    conn: &mut PgConnection,
    site: &SiteKeys,
    private: &Path,
    public: &Path,
) -> Result<OauthKeys, OauthKeyError> {
    let encryption_key = secret(conn, site, ENCRYPTION_KEY_ROW, "encryption key").await?;
    let passphrase = secret(conn, site, PASSPHRASE_ROW, "passphrase").await?;
    let (Ok(private_pem), Ok(public_pem)) = (
        std::fs::read_to_string(private),
        std::fs::read_to_string(public),
    ) else {
        return Err(fail(conn, "oauth2 ConfigKeyPairs: oauth2 keypair is missing").await);
    };
    let (Ok(signer), Ok(verifier)) = (
        Signer::from_encrypted_pem(&private_pem, &passphrase),
        Verifier::from_pem(&public_pem),
    ) else {
        return Err(fail(conn, "oauth2 ConfigKeyPairs: oauth2 keypair is unreadable").await);
    };
    Ok(OauthKeys {
        signer,
        verifier,
        encryption_key,
    })
}
