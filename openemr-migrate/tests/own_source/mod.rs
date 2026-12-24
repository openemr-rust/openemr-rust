//! A MySQL or MariaDB database of the test's own, on the server
//! `OPENEMR_TEST_MYSQL_URL` names. The tests make and drop tables with
//! OpenEMR's names, so they never do it in the database of that URL, which
//! may be somebody's.

use openemr_migrate::mysql;
use sqlx::mysql::MySqlConnection;
use std::sync::atomic::{AtomicU32, Ordering};

/// Databases made by this process, whose tests run at the same time.
static MADE: AtomicU32 = AtomicU32::new(0);

pub struct OwnSource {
    /// The new database: the given URL with its name in place.
    pub url: String,
    pub name: String,
    admin: MySqlConnection,
}

impl OwnSource {
    /// Make an empty database. The URL's account must be allowed to.
    pub async fn make() -> Self {
        let given = std::env::var("OPENEMR_TEST_MYSQL_URL").expect("OPENEMR_TEST_MYSQL_URL");
        let made = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("mg3_source_{}_{made}", std::process::id());
        let (place, parameters) = given.split_once('?').unwrap_or((&given, ""));
        let (server, _) = place.rsplit_once('/').expect("database in url");
        let url = format!("{server}/{name}?{parameters}");
        let mut admin = mysql::connect(&given).await.expect("mysql");
        // Without IF NOT EXISTS: a database already there is not this test's.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&mut admin)
            .await
            .expect("an account that may create a database");
        Self { url, name, admin }
    }

    /// Drop the database, and nothing else.
    pub async fn gone(mut self) {
        let sql = format!("DROP DATABASE {}", self.name);
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut self.admin)
            .await
            .expect("drop the test's database");
    }
}
