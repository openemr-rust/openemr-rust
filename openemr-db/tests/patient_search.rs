//! The FHIR patient search's pages (`fhir:FH7.20`). The rows are synthetic and
//! the transaction is rolled back.

use openemr_db::patients::{Criterion, Text, matching};
use sqlx::Connection as _;

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn pages_neither_repeat_nor_skip_a_patient() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = sqlx::PgConnection::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&mut conn).await.expect("migrate");
    let mut tx = conn.begin().await.expect("begin");
    // Three patients, the first with several history rows, which OpenEMR's
    // paging counts as rows of their own.
    sqlx::raw_sql(
        "INSERT INTO patient_data (id, pid, uuid, fname, lname) VALUES
           (99101, 99101, '00000000-0000-4000-8000-000000099101', 'a', 'Pagedsynthetic'),
           (99102, 99102, '00000000-0000-4000-8000-000000099102', 'b', 'Pagedsynthetic'),
           (99103, 99103, '00000000-0000-4000-8000-000000099103', 'c', 'pagedSYNTHETIC');
         INSERT INTO patient_history (id, pid, history_type_key) VALUES
           (99101, 99101, 'name_history'), (99102, 99101, 'name_history'),
           (99103, 99101, 'name_history')",
    )
    .execute(&mut *tx)
    .await
    .expect("fixture");
    let name = [Criterion::Text(
        &["lname"],
        Text::Starts,
        vec!["pagedsyn".to_owned()],
    )];
    let mut seen = Vec::new();
    for offset in 0..4 {
        for patient in matching(&mut tx, &name, &[], (1, offset))
            .await
            .expect("page")
        {
            seen.push(patient["pid"].as_i64().expect("pid"));
        }
    }
    assert_eq!(seen, [99101, 99102, 99103]);
    // A value's wildcards are ordinary characters.
    let wild = [Criterion::Text(
        &["lname"],
        Text::Starts,
        vec!["paged%".to_owned()],
    )];
    assert_eq!(
        matching(&mut tx, &wild, &[], (0, 0))
            .await
            .expect("none")
            .len(),
        0
    );
    tx.rollback().await.expect("rollback");
}
