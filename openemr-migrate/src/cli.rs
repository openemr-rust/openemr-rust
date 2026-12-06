//! The command (`MG3.17`): one import, configured from the environment,
//! its report on standard output.

use sqlx::{Connection as _, PgConnection};

use crate::run::{self, Error, Report};
use crate::verify::Verification;

/// The source's connection string (`mysql://`).
pub const SOURCE_VAR: &str = "OPENEMR_MIGRATE_SOURCE_URL";
/// The site directory, `sites/<site>`, beside the target (`MG3.14`); the
/// verifier needs it.
pub const SITE_DIR_VAR: &str = "OPENEMR_MIGRATE_SITE_DIR";
/// The target's connection string (`postgres://`).
pub const TARGET_VAR: &str = "OPENEMR_MIGRATE_TARGET_URL";

const DATABASE_SQL: &str = include_str!("../../openemr-schema/upstream/database.sql");

/// `scheme://user:password@host…` with the password replaced, for the
/// report.
#[must_use]
pub fn redact(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let Some(at) = rest[..authority_end].rfind('@') else {
        return url.to_owned();
    };
    let user = rest[..at].split_once(':').map_or(&rest[..at], |(u, _)| u);
    format!("{scheme}://{user}:***{}", &rest[at..])
}

/// The connection's host is this machine: a loopback address, `localhost`,
/// or none (a Unix socket).
#[must_use]
pub fn is_local(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = &rest[..rest.find(['/', '?']).unwrap_or(rest.len())];
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if let Some(bracketed) = host_port.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or_default()
    } else {
        host_port.split(':').next().unwrap_or_default()
    };
    matches!(host, "" | "localhost" | "127.0.0.1" | "::1")
}

/// `MG3.17`: a source on another machine is read over TLS whose
/// certificate chain and host name are verified: exactly one `ssl-mode`,
/// equal to `VERIFY_IDENTITY`.
///
/// # Errors
///
/// [`Error::Transport`] otherwise.
pub fn check_source_transport(url: &str) -> Result<(), Error> {
    if is_local(url) {
        return Ok(());
    }
    let modes: Vec<&str> = url
        .split_once('?')
        .map_or("", |(_, q)| q)
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .filter(|(k, _)| k.eq_ignore_ascii_case("ssl-mode") || k.eq_ignore_ascii_case("sslmode"))
        .map(|(_, v)| v)
        .collect();
    if modes.len() == 1 && modes[0].eq_ignore_ascii_case("verify_identity") {
        Ok(())
    } else {
        Err(Error::Transport(
            "a source on another machine needs exactly one ssl-mode=VERIFY_IDENTITY (MG3.17)"
                .into(),
        ))
    }
}

/// `MG3.1`: the target's applied migrations are exactly this build's.
async fn check_target_schema(pg: &mut PgConnection) -> Result<(), Error> {
    let migrated: bool = sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
        .fetch_one(&mut *pg)
        .await?;
    if !migrated {
        return Err(Error::TargetSchema(
            "the target has no migrations applied".into(),
        ));
    }
    let applied: Vec<(i64, Vec<u8>)> = sqlx::query_as(
        "SELECT version, checksum FROM _sqlx_migrations WHERE success ORDER BY version",
    )
    .fetch_all(&mut *pg)
    .await?;
    let expected: Vec<(i64, Vec<u8>)> = openemr_db::MIGRATOR
        .iter()
        .filter(|m| !m.migration_type.is_down_migration())
        .map(|m| (m.version, m.checksum.to_vec()))
        .collect();
    if applied == expected {
        return Ok(());
    }
    let latest = |list: &[(i64, Vec<u8>)]| list.last().map_or(0, |(v, _)| *v);
    Err(Error::TargetSchema(format!(
        "the target has {} migrations applied (latest {}); this importer needs exactly its {} (latest {})",
        applied.len(),
        latest(&applied),
        expected.len(),
        latest(&expected)
    )))
}

async fn now(pg: &mut PgConnection) -> Result<String, sqlx::Error> {
    sqlx::query_scalar(
        r#"SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"')"#,
    )
    .fetch_one(pg)
    .await
}

/// The checks of `MG3.17` and `MG3.1`'s schema, then the target's
/// connection.
async fn open_target(source_url: &str, target_url: &str) -> Result<PgConnection, Error> {
    check_source_transport(source_url)?;
    openemr_db::check_transport(target_url, !is_local(target_url))
        .map_err(|e| Error::Transport(e.to_string()))?;
    let mut pg = PgConnection::connect(target_url).await?;
    let version: i32 = sqlx::query_scalar("SELECT current_setting('server_version_num')::int4")
        .fetch_one(&mut pg)
        .await?;
    openemr_db::check_server_version(version).map_err(|e| Error::TargetSchema(e.to_string()))?;
    check_target_schema(&mut pg).await?;
    Ok(pg)
}

fn schema_tables() -> Result<Vec<openemr_schema::Table>, Error> {
    openemr_schema::parse_tables(DATABASE_SQL).map_err(|e| Error::Schema(e.to_string()))
}

/// One import of `source_url` into `target_url`, with every check of
/// `MG3.1`, `MG3.2` and `MG3.17` first.
///
/// # Errors
///
/// [`Error`] for anything that stops the run; the target is then left as
/// it was.
pub async fn import(source_url: &str, target_url: &str) -> Result<Report, Error> {
    let mut pg = open_target(source_url, target_url).await?;
    let tables = schema_tables()?;
    let seeded = run::seeded_tables(DATABASE_SQL).map_err(|e| Error::Schema(e.to_string()))?;
    let started = now(&mut pg).await?;
    let mut report = run::run(source_url, &mut pg, &tables, &seeded).await?;
    report.source = redact(source_url);
    report.target = redact(target_url);
    report.started = started;
    report.finished = now(&mut pg).await?;
    Ok(report)
}

/// Verify `target_url` against `source_url` (`MG3.16`), after the same
/// checks as [`import`].
///
/// # Errors
///
/// [`Error`] when a check refuses or either side cannot be read; a
/// difference is not an error but a [`Verification`] that has not passed.
pub async fn verify(
    source_url: &str,
    target_url: &str,
    site_dir: &std::path::Path,
) -> Result<Verification, Error> {
    let mut pg = open_target(source_url, target_url).await?;
    crate::verify::verify(source_url, &mut pg, &schema_tables()?, site_dir).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_are_left_out_of_the_report() {
        assert_eq!(
            redact("mysql://migrate:s3cr@t@db.example:3306/openemr"),
            "mysql://migrate:***@db.example:3306/openemr"
        );
        assert_eq!(
            redact("postgres://openemr@127.0.0.1/openemr"),
            "postgres://openemr:***@127.0.0.1/openemr"
        );
        assert_eq!(
            redact("postgres:///openemr?host=/tmp"),
            "postgres:///openemr?host=/tmp"
        );
    }

    #[test]
    fn only_this_machine_is_local() {
        for url in [
            "mysql://u:p@127.0.0.1:3306/d",
            "postgres://u@localhost/d",
            "postgres://u@[::1]:5432/d",
            "postgres:///d?host=/tmp",
        ] {
            assert!(is_local(url), "{url}");
        }
        for url in [
            "mysql://u:p@db.example/d",
            "postgres://u@127.0.0.2/d",
            "mysql://localhost.example/d",
        ] {
            assert!(!is_local(url), "{url}");
        }
    }

    #[test]
    fn a_remote_source_needs_verified_tls() {
        assert!(
            check_source_transport("mysql://u:p@db.example/d?ssl-mode=VERIFY_IDENTITY").is_ok()
        );
        assert!(check_source_transport("mysql://u:p@127.0.0.1/d").is_ok());
        for url in [
            "mysql://u:p@db.example/d",
            "mysql://u:p@db.example/d?ssl-mode=REQUIRED",
            "mysql://u:p@db.example/d?ssl-mode=VERIFY_CA",
            "mysql://u:p@db.example/d?ssl-mode=VERIFY_IDENTITY&ssl-mode=DISABLED",
        ] {
            assert!(check_source_transport(url).is_err(), "{url}");
        }
    }
}
