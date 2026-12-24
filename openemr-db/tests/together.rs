//! What two requests do at once (`AP6.134`, `AP6.135`, `AC4.118`,
//! `AC4.61`). The rows are synthetic and removed.

use openemr_db::records::{Table, fill_missing_uuids};
use openemr_db::site_keys::SiteKeys;
use sqlx::{Connection as _, PgConnection, PgPool};

async fn pool() -> PgPool {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    pool
}

/// `AP6.134`: every request sees the same uuid for a row, the one kept.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_missing_uuid_is_given_once() {
    let pool = pool().await;
    let gone = "DELETE FROM uuid_registry WHERE uuid IN (SELECT uuid FROM drugs WHERE name = 'Zz together'); \
                DELETE FROM drugs WHERE name = 'Zz together'";
    sqlx::raw_sql(gone).execute(&pool).await.expect("clean");
    sqlx::query("INSERT INTO drugs (name) SELECT 'Zz together' FROM generate_series(1, 300)")
        .execute(&pool)
        .await
        .expect("rows");
    let registered = "SELECT count(*) FROM uuid_registry WHERE table_name = 'drugs'";
    let before: i64 = sqlx::query_scalar(registered)
        .fetch_one(&pool)
        .await
        .expect("before");
    let ask = || {
        let pool = pool.clone();
        tokio::spawn(async move {
            let mut conn = pool.acquire().await.expect("conn");
            let given = fill_missing_uuids(&mut conn, Table::Drugs)
                .await
                .expect("fill");
            let seen: Vec<uuid::Uuid> = sqlx::query_scalar(
                "SELECT uuid FROM drugs WHERE name = 'Zz together' ORDER BY drug_id",
            )
            .fetch_all(&mut *conn)
            .await
            .expect("seen");
            (given, seen)
        })
    };
    let asked = [ask(), ask(), ask(), ask()];
    let mut answers = Vec::new();
    for one in asked {
        answers.push(one.await.expect("task"));
    }
    let after: i64 = sqlx::query_scalar(registered)
        .fetch_one(&pool)
        .await
        .expect("after");
    let given: u64 = answers.iter().map(|(given, _)| given).sum();
    assert!(answers.iter().all(|(_, seen)| *seen == answers[0].1));
    assert_eq!(i64::try_from(given).expect("count"), after - before);
    sqlx::raw_sql(gone).execute(&pool).await.expect("clean");
}

/// `AP6.135`: the second waits for the first, then takes the next number.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn two_new_patients_get_two_numbers() {
    let pool = pool().await;
    let mut first = pool.begin().await.expect("begin");
    let pid = openemr_db::patients::fresh_pid(&mut first)
        .await
        .expect("pid");
    let second = tokio::spawn({
        let pool = pool.clone();
        async move {
            let mut tx = pool.begin().await.expect("begin");
            openemr_db::patients::fresh_pid(&mut tx).await.expect("pid")
        }
    });
    sqlx::query("INSERT INTO patient_data (pid, lname) VALUES ($1, 'Zz together')")
        .bind(pid)
        .execute(&mut *first)
        .await
        .expect("insert");
    first.commit().await.expect("commit");
    assert_eq!(second.await.expect("task"), pid + 1);
    sqlx::query("DELETE FROM patient_data WHERE lname = 'Zz together'")
        .execute(&pool)
        .await
        .expect("clean");
}

/// `AC4.118`: of many uses of one assertion, one is accepted, and it stays
/// used for as long as it could be accepted.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_assertion_is_used_once() {
    let pool = pool().await;
    let now: i64 = sqlx::query_scalar("SELECT extract(epoch FROM now())::bigint")
        .fetch_one(&pool)
        .await
        .expect("now");
    let uses: Vec<_> = (0..8)
        .map(|_| {
            let pool = pool.clone();
            tokio::spawn(async move {
                let mut conn: sqlx::pool::PoolConnection<sqlx::Postgres> =
                    pool.acquire().await.expect("conn");
                openemr_db::oauth_tokens::use_jti(&mut conn, "zz-jti", "zz-together", now - 30)
                    .await
                    .expect("use")
            })
        })
        .collect();
    let mut accepted = 0;
    for one in uses {
        accepted += u32::from(one.await.expect("task"));
    }
    assert_eq!(accepted, 1);
    sqlx::query("DELETE FROM jwt_grant_history WHERE client_id = 'zz-together'")
        .execute(&pool)
        .await
        .expect("clean");
}

/// `AC4.112`: consents given at once for one user and client leave one row,
/// so signing out forgets them all.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_user_and_client_have_one_trusted_row() {
    let pool = pool().await;
    let gone = "DELETE FROM oauth_trusted_user WHERE client_id = 'zz-trusted'";
    sqlx::raw_sql(gone).execute(&pool).await.expect("clean");
    let saves: Vec<_> = (0..8)
        .map(|_| {
            let pool = pool.clone();
            tokio::spawn(async move {
                let mut tx = pool.begin().await.expect("begin");
                let trusted = openemr_db::oauth_clients::TrustedUser {
                    client_id: "zz-trusted",
                    user_id: "zz-user",
                    scope: "openid",
                    persist_login: false,
                    code: None,
                    session_cache: "{}",
                    grant_type: "authorization_code",
                };
                let id = openemr_db::oauth_clients::save_trusted_user(&mut tx, &trusted)
                    .await
                    .expect("save");
                tx.commit().await.expect("commit");
                id
            })
        })
        .collect();
    let mut ids = std::collections::BTreeSet::new();
    for one in saves {
        ids.insert(one.await.expect("task"));
    }
    assert_eq!(ids.len(), 1);
    sqlx::raw_sql(gone).execute(&pool).await.expect("clean");
}

/// `SC2.24`.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn the_lookup_indexes_are_there() {
    let pool = pool().await;
    let there: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes WHERE schemaname = current_schema() AND indexname IN \
           ('form_care_plan__id', 'form_care_plan__pid_encounter', \
            'log_comment_encrypt__log_id', 'api_log__log_id', 'log__date')",
    )
    .fetch_one(&pool)
    .await
    .expect("indexes");
    assert_eq!(there, 5);
}

/// `AC4.61`: the keys made before a transaction outlive its rollback.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn site_keys_outlive_a_rollback() {
    let pool = pool().await;
    // A database of its own: other tests write the same `keys` rows.
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let name = format!("together_{}", std::process::id());
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
        .execute(&pool)
        .await
        .expect("create");
    let own = format!("{}/{name}", url.rsplit_once('/').expect("database").0);
    let own = PgPool::connect(&own).await.expect("connect");
    openemr_db::MIGRATOR.run(&own).await.expect("migrate");
    let dir = tempfile::tempdir().expect("site");
    let site = SiteKeys::new(dir.path());
    site.make_missing(&own).await.expect("made");
    let mut conn: PgConnection = own.acquire().await.expect("conn").detach();
    let mut tx = conn.begin().await.expect("begin");
    let value = site
        .encrypt_for_database(&mut tx, "secret", true)
        .await
        .expect("encrypt");
    tx.rollback().await.expect("rollback");
    let read = site
        .decrypt_from_database(&mut conn, &value)
        .await
        .expect("read");
    assert_eq!(read, b"secret");
    drop(conn);
    own.close().await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE {name} WITH (FORCE)"
    )))
    .execute(&pool)
    .await
    .expect("drop");
}
