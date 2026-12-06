//! TLS to PostgreSQL as production connects (`OS1.4`, `OS1.10`): one
//! `sslmode=verify-full`, through Axa's own `connect`. Needs a TLS server
//! from `scripts/tls-postgres.sh` (`OPENEMR_TEST_TLS_DIR`,
//! `OPENEMR_TEST_TLS_PORT`) and the plain test server
//! (`OPENEMR_TEST_DATABASE_URL`).

use std::time::Duration;

use axa::config::Config;
use axa::{Environment, Result};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set; run scripts/tls-postgres.sh"))
}

/// Connect as production would and ask the server whether this session
/// is encrypted.
async fn encrypted(uri: &str) -> Result<bool> {
    openemr_db::check_transport(uri, true).map_err(axa::Error::wrap)?;
    let lookup = |name: &str| (name == "DB_URL").then(|| uri.to_owned());
    let config = Config::from_lookup(&Environment::Test, &openemr_server::defaults(), lookup)?;
    let attempt = async {
        let db = axa::db::connect(&config.database).await?;
        let ssl: bool =
            sqlx::query_scalar("SELECT ssl FROM pg_stat_ssl WHERE pid = pg_backend_pid()")
                .fetch_one(&db)
                .await?;
        Ok(ssl)
    };
    tokio::time::timeout(Duration::from_secs(60), attempt)
        .await
        .map_err(|_| axa::Error::string("timed out"))?
}

/// The connection fails, for the reason `because` names.
async fn refused(uri: &str, because: &str) {
    let error = encrypted(uri).await.expect_err("refused").to_string();
    assert!(error.contains(because), "{because}: {error}");
}

fn uri(host: &str, port: &str, root: &str) -> String {
    format!(
        "postgres://openemr:openemr@{host}:{port}/openemr?sslmode=verify-full&sslrootcert={root}"
    )
}

#[tokio::test]
#[ignore = "needs scripts/tls-postgres.sh and OPENEMR_TEST_DATABASE_URL"]
async fn only_a_verified_server_is_reached() {
    // Locally the TLS server is optional; in CI (`CI` set) it is required.
    if std::env::var_os("OPENEMR_TEST_TLS_DIR").is_none() && std::env::var_os("CI").is_none() {
        eprintln!("skipped: run scripts/tls-postgres.sh and set OPENEMR_TEST_TLS_DIR");
        return;
    }
    let dir = var("OPENEMR_TEST_TLS_DIR");
    let port = var("OPENEMR_TEST_TLS_PORT");
    let ca = format!("{dir}/ca.crt");
    let other = format!("{dir}/other-ca.crt");

    // The certificate's name, signed by the trusted CA: reached, encrypted.
    assert!(
        encrypted(&uri("localhost", &port, &ca))
            .await
            .expect("trusted name")
    );
    // The right server under a name its certificate does not carry.
    refused(
        &uri("127.0.0.1", &port, &ca),
        "certificate not valid for name",
    )
    .await;
    // A CA that did not sign the server's certificate.
    refused(&uri("localhost", &port, &other), "UnknownIssuer").await;
    // A server that does not speak TLS at all.
    let plain = var("OPENEMR_TEST_DATABASE_URL");
    let authority = plain
        .rsplit('@')
        .next()
        .and_then(|rest| rest.split('/').next())
        .expect("host");
    let plain_port = authority.rsplit_once(':').map_or("5432", |(_, port)| port);
    refused(
        &uri("localhost", plain_port, &ca),
        "server does not support TLS",
    )
    .await;
}
