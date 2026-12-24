//! The two connection strings (`MG3.17`), as the driver reads them.
//!
//! Each string is parsed once, by the driver. The transport rules are
//! checked on the options that parse gives, and the same options open the
//! connection, so what is checked is what is connected to. The driver also
//! takes PostgreSQL's `PG*` environment variables into those options.

use std::borrow::Cow;
use std::fmt::Display;

use sqlx::ConnectOptions as _;
use sqlx::mysql::{MySqlConnectOptions, MySqlConnection, MySqlSslMode};
use sqlx::postgres::{PgConnectOptions, PgSslMode};

use crate::mysql;
use crate::run::Error;

/// A connection that passed the transport rules of `MG3.17`.
#[derive(Debug, Clone)]
pub struct Checked<O> {
    /// What the driver connects with.
    pub options: O,
    /// The connection as the report names it: never a password, nor any
    /// other parameter of the string.
    pub label: String,
}

/// This machine by name or loopback address.
fn is_loopback(host: &str) -> bool {
    let host = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    host.eq_ignore_ascii_case("localhost") || matches!(host, "127.0.0.1" | "::1")
}

/// How many of a string's parameters set the TLS mode, in either spelling
/// the driver takes.
fn tls_modes<'a>(pairs: impl Iterator<Item = (Cow<'a, str>, Cow<'a, str>)>) -> usize {
    pairs
        .filter(|(k, _)| k.eq_ignore_ascii_case("sslmode") || k.eq_ignore_ascii_case("ssl-mode"))
        .count()
}

/// The driver's own reason may quote part of the string, so it is not
/// repeated.
fn unreadable(which: &str) -> Error {
    Error::Transport(format!(
        "the {which}'s connection string is not one the driver can read: check its form, its port and its parameters' values (MG3.17)"
    ))
}

fn label(scheme: &str, user: &str, place: &str, database: Option<&str>, extra: &str) -> String {
    let database = database.unwrap_or_default();
    format!("{scheme}://{user}:***@{place}/{database}{extra}")
}

/// The source's connection string, parsed and checked: another machine is
/// read only over TLS whose certificate chain and host name are verified,
/// asked for by exactly one `ssl-mode=VERIFY_IDENTITY`.
///
/// # Errors
///
/// [`Error::Transport`] when the string cannot be read or breaks the rule. It
/// never quotes the string.
pub fn source(url: &str) -> Result<Checked<MySqlConnectOptions>, Error> {
    let bad = || unreadable("source");
    let url = url.parse().map_err(|_| bad())?;
    let options = MySqlConnectOptions::from_url(&url).map_err(|_| bad())?;
    let local = options.get_socket().is_some() || is_loopback(options.get_host());
    let verified = matches!(options.get_ssl_mode(), MySqlSslMode::VerifyIdentity)
        && tls_modes(url.query_pairs()) == 1;
    if !local && !verified {
        return Err(Error::Transport(
            "a source on another machine needs exactly one ssl-mode=VERIFY_IDENTITY (MG3.17)"
                .into(),
        ));
    }
    let (place, extra) = match options.get_socket() {
        Some(path) => (String::new(), format!("?socket={}", path.display())),
        None => (tcp(options.get_host(), options.get_port()), String::new()),
    };
    let label = label(
        "mysql",
        options.get_username(),
        &place,
        options.get_database(),
        &extra,
    );
    Ok(Checked { options, label })
}

/// Open the source, its session set as `MG3.3` asks.
///
/// # Errors
///
/// [`Error::Transport`] when the server wants the password sent under
/// encryption and the connection has none; [`Error::Source`] for any other
/// failure.
pub async fn open_source(options: &MySqlConnectOptions) -> Result<MySqlConnection, Error> {
    mysql::connect_with(options).await.map_err(|e| {
        if wants_tls_to_sign_in(&e) {
            Error::Transport(
                "the source takes this account's password only over TLS, as MySQL 8 does by default (caching_sha2_password), and the connection has none: let the server offer TLS, and do not set ssl-mode=DISABLED (MG3.17)"
                    .into(),
            )
        } else {
            e.into()
        }
    })
}

/// The driver is built without `mysql-rsa`, and says so, in words for
/// programmers, when a server without TLS asks for the whole password.
fn wants_tls_to_sign_in(error: &mysql::Error) -> bool {
    matches!(error, mysql::Error::Sqlx(sqlx::Error::Configuration(e)) if e.to_string().contains("RSA"))
}

fn tcp(host: impl Display, port: u16) -> String {
    format!("{host}:{port}")
}

/// The address the driver connects to in place of the host's own, from the
/// string's `hostaddr` or `PGHOSTADDR`. The options have no getter for it, so
/// it is read from the URL they write; host and user are replaced first,
/// because a socket directory as host does not make a URL.
fn hostaddr(options: &PgConnectOptions) -> Option<String> {
    let url = options
        .clone()
        .host("localhost")
        .username("u")
        .to_url_lossy();
    url.query_pairs()
        .find(|(k, _)| k == "hostaddr")
        .map(|(_, v)| v.into_owned())
}

/// The target's connection string, parsed and checked: another machine is
/// written only over TLS whose certificate chain and host name are
/// verified, asked for by exactly one `sslmode=verify-full` (`OS1.4`).
///
/// # Errors
///
/// As [`source`].
pub fn target(url: &str) -> Result<Checked<PgConnectOptions>, Error> {
    let bad = || unreadable("target");
    let url = url.parse().map_err(|_| bad())?;
    let options = PgConnectOptions::from_url(&url).map_err(|_| bad())?;
    let host = options.get_host();
    // As the driver chooses: a socket, then an address, then the host.
    let socket = options
        .get_socket()
        .map(|path| path.display().to_string())
        .or_else(|| host.starts_with('/').then(|| host.to_owned()));
    let address = hostaddr(&options);
    let local = socket.is_some() || is_loopback(address.as_deref().unwrap_or(host));
    let verified = matches!(options.get_ssl_mode(), PgSslMode::VerifyFull)
        && tls_modes(url.query_pairs()) == 1;
    if !local && !verified {
        return Err(Error::Transport(
            "a target on another machine needs exactly one sslmode=verify-full (MG3.17, OS1.4)"
                .into(),
        ));
    }
    let (place, extra) = match (socket, address) {
        (Some(path), _) => (String::new(), format!("?host={path}")),
        (None, Some(address)) => (
            tcp(host, options.get_port()),
            format!("?hostaddr={address}"),
        ),
        (None, None) => (tcp(host, options.get_port()), String::new()),
    };
    let label = label(
        "postgres",
        options.get_username(),
        &place,
        options.get_database(),
        &extra,
    );
    Ok(Checked { options, label })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_are_left_out_of_the_report() {
        let of_source = |url| source(url).expect(url).label;
        let of_target = |url| target(url).expect(url).label;
        assert_eq!(
            of_source("mysql://migrate:s3cr@t@localhost:3307/openemr"),
            "mysql://migrate:***@localhost:3307/openemr"
        );
        assert_eq!(
            of_source("mysql://migrate:s3cret@localhost/openemr?socket=/run/mysqld.sock"),
            "mysql://migrate:***@/openemr?socket=/run/mysqld.sock"
        );
        assert_eq!(
            of_target("postgres://openemr@127.0.0.1/openemr?password=s3cret&user=other&port=5433"),
            "postgres://other:***@127.0.0.1:5433/openemr"
        );
        assert_eq!(
            of_target("postgres://u:s3cret@localhost/openemr?host=/tmp"),
            "postgres://u:***@/openemr?host=/tmp"
        );
    }

    #[test]
    fn an_unreadable_string_is_refused_without_being_quoted() {
        for url in [
            "s3cret",
            "mysql://u:s3cret@localhost:port/d",
            "mysql://u:p@localhost/d?ssl-mode=s3cret",
        ] {
            let error = source(url).expect_err(url).to_string();
            assert!(
                error.contains("MG3.17") && !error.contains("s3cret"),
                "{error}"
            );
            let error = target(url).expect_err(url).to_string();
            assert!(
                error.contains("MG3.17") && !error.contains("s3cret"),
                "{error}"
            );
        }
    }

    #[test]
    fn only_this_machine_is_exempt_from_tls() {
        for url in [
            "mysql://u:p@127.0.0.1:3306/d",
            "mysql://u:p@[::1]/d",
            "mysql://u:p@db.example/d?socket=/run/mysqld.sock",
        ] {
            assert!(source(url).is_ok(), "{url}");
        }
        for url in ["mysql://u:p@db.example/d", "mysql://localhost.example/d"] {
            assert!(source(url).is_err(), "{url}");
        }
        for url in [
            "postgres://u@localhost/d",
            "postgres://u@[::1]:5432/d",
            "postgres:///d?host=/tmp",
            "postgres://u@db.example/d?hostaddr=127.0.0.1",
        ] {
            assert!(target(url).is_ok(), "{url}");
        }
        for url in [
            "postgres://u@127.0.0.2/d",
            "postgres://u@db.example/d",
            // The parameter, not the authority, is what the driver uses.
            "postgres:///d?host=db.example",
            "postgres://u@localhost/d?host=db.example",
            "postgres://u@localhost/d?hostaddr=192.0.2.1",
        ] {
            assert!(target(url).is_err(), "{url}");
        }
    }

    #[test]
    fn another_machine_needs_verified_tls_asked_for_once() {
        let with = |query: &str| {
            (
                source(&format!("mysql://u:p@db.example/d{query}")),
                target(&format!("postgres://u:p@db.example/d{query}")),
            )
        };
        assert!(with("?ssl-mode=VERIFY_IDENTITY").0.is_ok());
        assert!(with("?sslmode=verify-full").1.is_ok());
        for query in [
            "",
            "?ssl-mode=REQUIRED",
            "?ssl-mode=VERIFY_CA",
            "?ssl-mode=VERIFY_IDENTITY&ssl-mode=DISABLED",
            "?ssl-mode=DISABLED&sslmode=VERIFY_IDENTITY",
            "?SSL-MODE=VERIFY_IDENTITY",
        ] {
            assert!(with(query).0.is_err(), "{query}");
        }
        for query in [
            "",
            "?sslmode=require",
            "?sslmode=verify-ca",
            "?sslmode=verify-full&ssl-mode=require",
            "?sslmode=verify-full&ssl%2Dmode=require",
            "?ssl-mode=require&sslmode=verify-full",
        ] {
            assert!(with(query).1.is_err(), "{query}");
        }
    }
}
