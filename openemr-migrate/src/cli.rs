//! The command (`MG3.17`): one import, configured from the environment,
//! its report on standard output.

use std::collections::BTreeSet;
use std::path::Path;

use openemr_schema::DATABASE_SQL;
use sqlx::postgres::PgConnectOptions;
use sqlx::{Connection as _, PgConnection};

use crate::connection;
use crate::run::{self, Error, Report};
use crate::verify::Verification;

/// The source's connection string (`mysql://`).
pub const SOURCE_VAR: &str = "OPENEMR_MIGRATE_SOURCE_URL";
/// The site directory, `sites/<site>`, beside the target (`MG3.14`); the
/// verifier needs it.
pub const SITE_DIR_VAR: &str = "OPENEMR_MIGRATE_SITE_DIR";
/// The target's connection string (`postgres://`).
pub const TARGET_VAR: &str = "OPENEMR_MIGRATE_TARGET_URL";

/// How the command is called.
pub const USAGE: &str = "usage: openemr-migrate [verify] [--allow-missing <table>]...";

/// Read a secret from environment variable `name` or from the file named by
/// `<name>_FILE` (`MG3.17`, `CP14.15`).
///
/// # Errors
///
/// Returns an error naming the variable, never its value or file path, when
/// both are set, or when the file cannot be read or is empty.
pub fn secret_from(
    name: &str,
    lookup: &impl Fn(&str) -> Option<String>,
    read_file: &impl Fn(&Path) -> std::io::Result<String>,
) -> Result<Option<String>, String> {
    let file_var = format!("{name}_FILE");
    let direct = lookup(name).filter(|value| !value.is_empty());
    let file_path = lookup(&file_var).filter(|value| !value.trim().is_empty());
    match (direct, file_path) {
        (Some(_), Some(_)) => Err(format!(
            "{name} and {file_var} are both set; set only one (MG3.17)"
        )),
        (Some(value), None) => Ok(Some(value)),
        (None, Some(path)) => {
            let text = read_file(Path::new(path.trim()))
                .map_err(|err| format!("{file_var} could not be read: {} (MG3.17)", err.kind()))?;
            let text = text.strip_suffix('\n').unwrap_or(&text);
            let text = text.strip_suffix('\r').unwrap_or(text);
            if text.is_empty() {
                return Err(format!("{file_var} names an empty file (MG3.17)"));
            }
            Ok(Some(text.to_owned()))
        }
        (None, None) => Ok(None),
    }
}

/// Read a required secret from the environment or `<name>_FILE` (`MG3.17`,
/// `CP14.15`).
///
/// # Errors
///
/// Returns a message naming `name` or `<name>_FILE` when unset, duplicated,
/// empty, or unreadable.
pub fn required_secret_from_env(name: &str) -> Result<String, String> {
    secret_from(name, &|var| std::env::var(var).ok(), &|path| {
        std::fs::read_to_string(path)
    })?
    .ok_or_else(|| format!("{name} is not set (MG3.17)"))
}

/// What the arguments ask for (`MG3.17`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Arguments {
    /// Verify a copy, rather than make one.
    pub verify: bool,
    /// The schema tables, lower case, the source may lack (`MG3.5`).
    pub allow_missing: BTreeSet<String>,
}

/// Read the arguments after the command's name.
///
/// # Errors
///
/// What to tell the operator: [`USAGE`], or that `--allow-missing` names no
/// schema table.
pub fn arguments(args: impl IntoIterator<Item = String>) -> Result<Arguments, String> {
    let mut parsed = Arguments::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "verify" if !parsed.verify => parsed.verify = true,
            "--allow-missing" => {
                let table = args.next().ok_or(USAGE)?;
                parsed.allow_missing.insert(table.to_ascii_lowercase());
            }
            _ => return Err(USAGE.into()),
        }
    }
    let tables = schema_tables().map_err(|e| e.to_string())?;
    let unknown = parsed
        .allow_missing
        .iter()
        .find(|name| !tables.iter().any(|t| t.name.eq_ignore_ascii_case(name)));
    match unknown {
        None => Ok(parsed),
        Some(name) => Err(format!(
            "--allow-missing: this schema has no table {name} (MG3.17)"
        )),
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

/// The target's connection, once its server and schema pass `MG3.17` and
/// `MG3.1`.
async fn open_target(options: &PgConnectOptions) -> Result<PgConnection, Error> {
    let mut pg = PgConnection::connect_with(options).await?;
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
/// `MG3.1`, `MG3.2`, `MG3.5` and `MG3.17` first. The source may lack the
/// tables in `allow_missing` (lower case).
///
/// # Errors
///
/// [`Error`] for anything that stops the run; the target is then left as
/// it was.
pub async fn import(
    source_url: &str,
    target_url: &str,
    allow_missing: &BTreeSet<String>,
) -> Result<Report, Error> {
    let source = connection::source(source_url)?;
    let target = connection::target(target_url)?;
    let mut pg = open_target(&target.options).await?;
    let tables = schema_tables()?;
    let started = now(&mut pg).await?;
    let mut report = run::run(&source.options, &mut pg, &tables, allow_missing).await?;
    report.source = source.label;
    report.target = target.label;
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
/// difference, or a table missing from the source and not in
/// `allow_missing`, is not an error but a [`Verification`] that has not
/// passed.
pub async fn verify(
    source_url: &str,
    target_url: &str,
    allow_missing: &BTreeSet<String>,
    site_dir: &Path,
) -> Result<Verification, Error> {
    let source = connection::source(source_url)?;
    let target = connection::target(target_url)?;
    let mut pg = open_target(&target.options).await?;
    crate::verify::verify(
        &source.options,
        &mut pg,
        &schema_tables()?,
        allow_missing,
        site_dir,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[&str]) -> Result<Arguments, String> {
        arguments(args.iter().map(|&a| a.to_owned()))
    }

    #[test]
    fn the_arguments_are_a_verb_and_the_tables_allowed_to_be_missing() {
        assert_eq!(read(&[]), Ok(Arguments::default()));
        let both = Arguments {
            verify: true,
            allow_missing: ["log".to_owned(), "prescriptions".to_owned()].into(),
        };
        let one = ["--allow-missing", "log", "verify"];
        let two = ["--allow-missing", "Prescriptions"];
        assert_eq!(read(&[&one[..], &two[..]].concat()), Ok(both));
        for bad in [
            &["import"][..],
            &["verify", "verify"],
            &["--allow-missing"],
            &["mysql://u:s3cret@localhost/d"],
        ] {
            assert_eq!(read(bad), Err(USAGE.to_owned()), "{bad:?}");
        }
    }

    #[test]
    fn only_a_schema_table_can_be_allowed_to_be_missing() {
        let error = read(&["--allow-missing", "log", "--allow-missing", "perscriptions"])
            .expect_err("no such table");
        assert!(error.contains("no table perscriptions"), "{error}");
    }

    #[test]
    fn secrets_accept_mounted_files_without_quoting_values_or_paths() {
        // MG3.17, CP14.15
        let from_file = secret_from(
            SOURCE_VAR,
            &|name| {
                (name == "OPENEMR_MIGRATE_SOURCE_URL_FILE").then(|| "/run/secrets/s".to_owned())
            },
            &|_| Ok("mysql://u:p@127.0.0.1/db\n".to_owned()),
        );
        assert_eq!(from_file, Ok(Some("mysql://u:p@127.0.0.1/db".to_owned())));
        let both = secret_from(
            SOURCE_VAR,
            &|name| match name {
                "OPENEMR_MIGRATE_SOURCE_URL" => Some("mysql://u:hunter2@127.0.0.1/db".to_owned()),
                "OPENEMR_MIGRATE_SOURCE_URL_FILE" => Some("/run/secrets/s".to_owned()),
                _ => None,
            },
            &|_| Ok("mysql://u:p@127.0.0.1/db".to_owned()),
        )
        .unwrap_err();
        assert!(both.contains(SOURCE_VAR), "{both}");
        assert!(!both.contains("hunter2"), "{both}");
        assert!(!both.contains("/run/secrets/s"), "{both}");
    }
}
