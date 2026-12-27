//! Private databases for tests that commit changes across connections (W0.46).
use sqlx::postgres::PgConnectOptions;
use sqlx::{Connection as _, PgConnection, PgPool};

// Bound concurrent migrations and connections even on large build hosts.
static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);

pub(crate) struct Database {
    admin: PgConnectOptions,
    name: String,
    _slot: tokio::sync::SemaphorePermit<'static>,
}

impl Database {
    pub(crate) async fn create() -> (Self, PgPool) {
        let slot = SLOTS.acquire().await.expect("database slot");
        let admin: PgConnectOptions = std::env::var("OPENEMR_TEST_DATABASE_URL")
            .expect("OPENEMR_TEST_DATABASE_URL")
            .parse()
            .expect("test database options");
        let mut conn = PgConnection::connect_with(&admin).await.expect("admin");
        let name = format!("fixture_{}", uuid::Uuid::new_v4().simple());
        // Never adopt an existing database, even in case of a name collision.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&mut conn)
            .await
            .expect("the test role needs CREATEDB");
        let options = admin.clone().database(&name);
        let database = Self {
            admin,
            name,
            _slot: slot,
        };
        let pool = PgPool::connect_with(options)
            .await
            .expect("private database");
        let current: String = sqlx::query_scalar("SELECT current_database()")
            .fetch_one(&pool)
            .await
            .expect("database name");
        assert_eq!(current, database.name, "W0.46");
        openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
        (database, pool)
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        // Also clean up after a panic. A test's Tokio runtime cannot drive
        // synchronous teardown, and may stop before a spawned task finishes.
        let options = self.admin.clone();
        let sql = format!("DROP DATABASE {} WITH (FORCE)", self.name);
        let result = std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("cleanup runtime")
                .block_on(async {
                    let mut conn = PgConnection::connect_with(&options).await?;
                    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                        .execute(&mut conn)
                        .await
                })
        })
        .join();
        if !matches!(result, Ok(Ok(_))) {
            eprintln!("Could not drop test database {}: {result:?}", self.name);
            assert!(std::thread::panicking(), "test database cleanup failed");
        }
    }
}
