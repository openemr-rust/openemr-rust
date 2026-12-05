//! Live tests against a real PostgreSQL server. Ignored by default; run with
//! `OPENEMR_TEST_DATABASE_URL` set and `cargo test -- --ignored`.
//!
//! They are the evidence for the task "verify sqlx 0.9 against PostgreSQL 19"
//! (`OS1.1`, `OS1.5`, `OS1.6`).

use rust_decimal::Decimal;
use sqlx::PgPool;
use std::str::FromStr as _;

async fn pool() -> PgPool {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL")
        .expect("OPENEMR_TEST_DATABASE_URL names a disposable PostgreSQL 19 database");
    PgPool::connect(&url).await.expect("connect")
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn the_server_is_postgresql_19_or_later() {
    let pool = pool().await;
    let version = openemr_db::check_server(&pool)
        .await
        .expect("PostgreSQL 19");
    assert!(version >= openemr_db::MINIMUM_SERVER_VERSION_NUM);
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn migrations_apply_and_apply_again() {
    let pool = pool().await;
    openemr_db::MIGRATOR.run(&pool).await.expect("first run");
    openemr_db::MIGRATOR.run(&pool).await.expect("second run");
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn uuid_jsonb_timestamptz_and_numeric_round_trip() {
    let pool = pool().await;
    let id = uuid::Uuid::new_v4();
    let document = serde_json::json!({"resourceType": "Patient", "active": true});
    let at = time::OffsetDateTime::from_unix_timestamp(1_764_960_000)
        .expect("timestamp")
        .replace_nanosecond(123_456_000)
        .expect("microseconds");
    let amount = Decimal::from_str("12345.6789").expect("decimal");

    let (id_back, document_back, at_back, amount_back): (
        uuid::Uuid,
        serde_json::Value,
        time::OffsetDateTime,
        Decimal,
    ) = sqlx::query_as("SELECT $1::uuid, $2::jsonb, $3::timestamptz, $4::numeric")
        .bind(id)
        .bind(&document)
        .bind(at)
        .bind(amount)
        .fetch_one(&pool)
        .await
        .expect("round trip");

    assert_eq!(id_back, id);
    assert_eq!(document_back, document);
    assert_eq!(at_back, at);
    assert_eq!(amount_back, amount);
}
