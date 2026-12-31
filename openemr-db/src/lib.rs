//! PostgreSQL access for openemr-rust.
//!
//! The runtime database is PostgreSQL 19 or later (`W0.20`, `OS1.1`), reached
//! through sqlx at the version Axa depends on (`W0.19`, `OS1.6`).
//!
//! Prepare a new database: refuse a server older than PostgreSQL 19, then
//! create OpenEMR's tables and the rows its installer seeds.
//!
//! ```no_run
//! # async fn prepare() -> Result<(), Box<dyn std::error::Error>> {
//! let pool = sqlx::PgPool::connect("postgres://openemr@localhost/openemr").await?;
//! openemr_db::check_server(&pool).await?;
//! openemr_db::MIGRATOR.run(&pool).await?;
//! # Ok(())
//! # }
//! ```

pub mod access;
pub mod api_access;
pub mod appointments;
pub mod audit;
pub mod background;
pub mod codes;
pub mod conditions;
pub mod documents;
pub mod drugs;
pub mod email_queue;
pub mod employers;
pub mod encounters;
pub mod export_jobs;
pub mod fhir_allergies;
pub mod fhir_appointments;
pub mod fhir_averages;
pub mod fhir_care_plans;
pub mod fhir_care_teams;
pub mod fhir_conditions;
pub mod fhir_coverages;
pub mod fhir_devices;
pub mod fhir_dispenses;
pub mod fhir_drugs;
pub mod fhir_files;
pub mod fhir_groups;
pub mod fhir_history;
pub mod fhir_labs;
pub mod fhir_locations;
pub mod fhir_notes;
pub mod fhir_observation_forms;
pub mod fhir_orders;
pub mod fhir_organizations;
pub mod fhir_practitioners;
pub mod fhir_preferences;
pub mod fhir_procedures;
pub mod fhir_questionnaires;
pub mod fhir_referrals;
pub mod fhir_related_persons;
pub mod fhir_reports;
pub mod fhir_responses;
pub mod fhir_roles;
pub mod fhir_social;
pub mod fhir_specimens;
pub mod fhir_tasks;
pub mod fhir_value_sets;
pub mod fhir_vitals;
pub mod first_user;
pub mod immunizations;
pub mod insurance_companies;
pub mod insurance_policies;
pub mod issues;
pub mod lists;
pub mod login;
pub mod mfa;
pub mod notes;
pub mod oauth_clients;
pub mod oauth_keys;
pub mod oauth_tokens;
pub mod password;
pub mod patient_search;
pub mod patients;
pub mod periods;
pub mod prescriptions;
pub mod procedures;
pub mod records;
pub mod reopen;
pub mod session_tracker;
pub mod site_keys;
pub mod soap_notes;
pub mod sql_audit;
pub mod translation;
pub mod vitals;

use sqlx::PgPool;
use sqlx::migrate::Migrator;

/// The lowest PostgreSQL `server_version_num` this project runs on: 19.0
/// (`OS1.1`).
pub const MINIMUM_SERVER_VERSION_NUM: i32 = 190_000;

/// The embedded schema migrations (`OS1.5`).
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Why the database cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The server is older than PostgreSQL 19 (`OS1.1`).
    #[error(
        "PostgreSQL server_version_num {found} is below the minimum {MINIMUM_SERVER_VERSION_NUM} (PostgreSQL 19); refusing to start"
    )]
    ServerTooOld {
        /// The server's `server_version_num`.
        found: i32,
    },
    /// A production connection string does not demand a verified TLS
    /// connection (`OS1.4`). The connection string is never quoted, because
    /// it may hold a password.
    #[error("{0}")]
    Transport(&'static str),
    /// The database failed.
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
}

/// Refuse a server older than PostgreSQL 19 (`OS1.1`).
///
/// # Errors
///
/// [`Error::ServerTooOld`] when `server_version_num` is below
/// [`MINIMUM_SERVER_VERSION_NUM`].
pub fn check_server_version(server_version_num: i32) -> Result<(), Error> {
    if server_version_num < MINIMUM_SERVER_VERSION_NUM {
        return Err(Error::ServerTooOld {
            found: server_version_num,
        });
    }
    Ok(())
}

/// The server's `server_version_num`, read with a compile-time checked query.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn server_version_num(pool: &PgPool) -> Result<i32, Error> {
    let version =
        sqlx::query_scalar!(r#"SELECT current_setting('server_version_num')::int4 AS "version!""#)
            .fetch_one(pool)
            .await?;
    Ok(version)
}

/// Read the server version and refuse one older than PostgreSQL 19 (`OS1.1`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the server cannot be asked, and
/// [`Error::ServerTooOld`] when it is too old.
pub async fn check_server(pool: &PgPool) -> Result<i32, Error> {
    let version = server_version_num(pool).await?;
    check_server_version(version)?;
    Ok(version)
}

/// In a production-like environment, require the connection string to
/// demand a TLS connection whose certificate chain and host name are both
/// verified: exactly one `sslmode` parameter, equal to `verify-full`
/// (`OS1.4`).
///
/// This is stricter than Axa, which also accepts `require` and `verify-ca`.
/// Neither of those checks the host name (audit `W-02`).
///
/// # Errors
///
/// [`Error::Transport`] when `production_like` and the string does not
/// carry exactly one `sslmode=verify-full`.
pub fn check_transport(uri: &str, production_like: bool) -> Result<(), Error> {
    if !production_like {
        return Ok(());
    }
    let query = uri.split_once('?').map_or("", |(_, query)| query);
    let modes: Vec<&str> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .filter(|(key, _)| key.eq_ignore_ascii_case("sslmode"))
        .map(|(_, value)| value)
        .collect();
    match modes.as_slice() {
        // What the driver makes of the whole string decides: it knows other
        // spellings of the parameter, and the last one wins.
        [mode] if mode.eq_ignore_ascii_case("verify-full") => {
            match uri.parse::<sqlx::postgres::PgConnectOptions>() {
                Ok(options)
                    if matches!(
                        options.get_ssl_mode(),
                        sqlx::postgres::PgSslMode::VerifyFull
                    ) =>
                {
                    Ok(())
                }
                Ok(_) => Err(Error::Transport(
                    "DB_URL must set sslmode=verify-full once, and nothing that replaces it (OS1.4)",
                )),
                Err(_) => Err(Error::Transport("DB_URL cannot be read")),
            }
        }
        [] => Err(Error::Transport(
            "DB_URL must set sslmode=verify-full in production (OS1.4); it sets no sslmode",
        )),
        [_] => Err(Error::Transport(
            "DB_URL must set sslmode=verify-full in production (OS1.4); require and verify-ca do not check the host name",
        )),
        _ => Err(Error::Transport(
            "DB_URL sets sslmode more than once; set it once, to verify-full (OS1.4)",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postgresql_19_0_and_later_are_accepted() {
        assert!(check_server_version(190_000).is_ok());
        assert!(check_server_version(190_004).is_ok());
        assert!(check_server_version(200_000).is_ok());
    }

    #[test]
    fn postgresql_18_is_refused_naming_the_version() {
        let error = check_server_version(180_004).unwrap_err();
        assert!(matches!(error, Error::ServerTooOld { found: 180_004 }));
        assert!(error.to_string().contains("180004"), "{error}");
    }

    #[test]
    fn outside_production_any_transport_is_accepted() {
        assert!(check_transport("postgres://u:p@localhost/openemr", false).is_ok());
    }

    #[test]
    fn production_accepts_only_one_verify_full() {
        for uri in [
            "postgres://u:p@db.internal/openemr?sslmode=verify-full",
            "postgres://u:p@db.internal/openemr?application_name=x&sslmode=VERIFY-FULL",
        ] {
            assert!(check_transport(uri, true).is_ok(), "{uri}");
        }
        for uri in [
            "postgres://u:p@db.internal/openemr",
            "postgres://u:p@db.internal/openemr?sslmode=require",
            "postgres://u:p@db.internal/openemr?sslmode=verify-ca",
            "postgres://u:p@db.internal/openemr?sslmode=prefer",
            "postgres://u:p@db.internal/openemr?sslmode=disable",
            "postgres://u:p@db.internal/openemr?sslmode=verify-full&sslmode=disable",
        ] {
            assert!(check_transport(uri, true).is_err(), "{uri}");
        }
    }

    #[test]
    fn a_transport_refusal_never_quotes_the_password() {
        for replaced in ["ssl-mode=disable", "sslmod%65=disable"] {
            let uri = format!("postgres://u:p@db.internal/o?sslmode=verify-full&{replaced}");
            assert!(check_transport(&uri, true).is_err(), "{uri}");
        }
        let error = check_transport("postgres://u:hunter2@db.internal/openemr", true).unwrap_err();
        assert!(!error.to_string().contains("hunter2"), "{error}");
    }
}
