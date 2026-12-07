//! Reopening an encounter's charges (`AP6.112`). The rows are synthetic and
//! the transaction is rolled back.

use openemr_db::reopen::{candidates, reopen};
use sqlx::Connection as _;
use uuid::Uuid;

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn reopening_unbills_the_charges_and_sets_the_levels_back() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = sqlx::PgConnection::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&mut conn).await.expect("migrate");
    let mut tx = conn.begin().await.expect("begin");
    let policy = Uuid::from_u128(0x9901);
    for statement in [
        "INSERT INTO insurance_data (uuid, type, provider, pid) \
         VALUES ('00000000-0000-0000-0000-000000009900', 'primary', '1', 99001), \
                ('00000000-0000-0000-0000-000000009901', 'secondary', '2', 99001)",
        "INSERT INTO form_encounter (pid, encounter, date, last_level_billed, \
         last_level_closed, stmt_count, last_stmt_date) \
         VALUES (99001, 990011, '2025-01-02 03:04:05', 2, 1, 3, '2025-02-01')",
        "INSERT INTO billing (code_type, pid, encounter, billed, activity, fee, bill_date) \
         VALUES ('CPT4', 99001, 990011, 1, 1, 10, '2025-01-03 00:00:00'), \
                ('CPT4', 99001, 990011, 1, 0, 10, '2025-01-03 00:00:00')",
    ] {
        sqlx::query(statement)
            .execute(&mut *tx)
            .await
            .expect("insert");
    }
    let found = candidates(&mut tx, 99001, policy)
        .await
        .expect("candidates");
    assert_eq!(found.len(), 1);
    assert!(
        reopen(&mut tx, 99001, policy, 990_011)
            .await
            .expect("reopen")
    );
    let encounter: (i32, i32, i32, bool) = sqlx::query_as(
        "SELECT last_level_billed, last_level_closed, stmt_count, last_stmt_date IS NULL \
         FROM form_encounter WHERE pid = 99001",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("encounter");
    assert_eq!(encounter, (1, 1, 0, true));
    let charges: Vec<(i16, bool)> = sqlx::query_as(
        "SELECT billed, bill_date IS NULL FROM billing WHERE pid = 99001 ORDER BY activity DESC",
    )
    .fetch_all(&mut *tx)
    .await
    .expect("charges");
    // The inactive charge is left as it was.
    assert_eq!(charges, [(0, true), (1, false)]);
    assert!(
        !reopen(&mut tx, 99001, policy, 990_011)
            .await
            .expect("again")
    );
    tx.rollback().await.expect("rollback");
}
