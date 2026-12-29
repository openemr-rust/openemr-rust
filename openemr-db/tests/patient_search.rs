//! FHIR patient search and paging (`fhir:FH7.20`). The rows are synthetic and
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

/// `FH7.18`, `FH7.318`, `FH7.319` and `FH7.321`. `PatientService::search` applies
/// the WHERE clause to one joined row before selecting distinct UUIDs.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn address_conditions_share_one_active_row() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = sqlx::PgConnection::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&mut conn).await.expect("migrate");
    let mut tx = conn.begin().await.expect("begin");
    sqlx::raw_sql(
        "INSERT INTO patient_data (id, pid, uuid, lname, city, state, email_direct) VALUES
           (99104, 99104, '00000000-0000-4000-8000-000000099104', 'Synthétic99104', '', 'Home', 'Tést_1@example.invalid'),
           (99105, 99105, '00000000-0000-4000-8000-000000099105', 'SYNTHETIC99104', 'Cité', 'Home', 'testX1@example.invalid'),
           (99106, 99106, '00000000-0000-4000-8000-000000099106', 'Synthetic99104Z', '', '', '');
         INSERT INTO contact (id, foreign_id, foreign_table_name) VALUES
           (99104, 99104, 'patient_data'), (99106, 99106, 'PATIENT_DATA');
         INSERT INTO addresses (id, city, state) VALUES
           (99104, 'Cité', 'North'), (99105, ' ', 'South'),
           (99106, 'Cité', 'South'), (99107, 'Cité', 'West');
         INSERT INTO contact_address (id, contact_id, address_id, status) VALUES
           (99104, 99104, 99104, 'A'), (99105, 99104, 99105, 'A'),
           (99106, 99104, 99106, 'I'), (99107, 99106, 99107, 'a')",
    )
    .execute(&mut *tx)
    .await
    .expect("synthetic addresses");

    let family = Criterion::Text(&["lname"], Text::Starts, vec!["synthetic99104".into()]);
    let city = Criterion::Address(&["city"], &["city"], Text::Starts, vec!["cite".into()]);
    let state = |value: &str| {
        Criterion::Address(&["state"], &["state"], Text::Contains, vec![value.into()])
    };
    let missing = Criterion::Missing(&["city"], &["city"], true);
    let email =
        |value: &str| Criterion::Text(&["email", "email_direct"], Text::Whole, vec![value.into()]);
    let exact =
        |value: &str| Criterion::Address(&["city"], &["city"], Text::Exact, vec![value.into()]);
    for (extra, want) in [
        (vec![city.clone(), state("south")], vec![]),
        (vec![missing.clone(), state("north")], vec![]),
        (vec![missing, state("south")], vec![99104]),
        (
            vec![Criterion::Missing(&["postal_code"], &["zip"], true)],
            vec![99104, 99105, 99106],
        ),
        (
            vec![
                Criterion::Missing(&["city"], &["city"], false),
                state("south"),
            ],
            vec![],
        ),
        (vec![city.clone(), state("OME")], vec![99104, 99105]),
        (vec![city.clone(), state("west")], vec![99106]),
        (vec![exact("Cite")], vec![]),
        (vec![exact("cité")], vec![]),
        (vec![exact("Cité")], vec![99104, 99105, 99106]),
        (vec![email("TEST_1@example.invalid")], vec![99104]),
        (vec![email("test%1@example.invalid")], vec![]),
        (vec![city], vec![99104, 99105, 99106]),
    ] {
        let mut filters = vec![family.clone()];
        filters.extend(extra);
        let rows = matching(&mut tx, &filters, &[("lname", true)], (0, 0))
            .await
            .expect("search");
        let ids: Vec<_> = rows
            .iter()
            .map(|row| row["pid"].as_i64().expect("pid"))
            .collect();
        assert_eq!(ids, want, "{filters:?}");
        for row in rows {
            let count = match row["pid"].as_i64() {
                Some(99104) => 3,
                Some(99106) => 2,
                _ => 1,
            };
            assert_eq!(row["addresses"].as_array().expect("addresses").len(), count);
        }
    }
    // Both active rows match the first patient's own state. The next
    // patient still gets the second slot, despite having no extra address.
    let second = matching(
        &mut tx,
        &[family, state("home")],
        &[("lname", true)],
        (1, 1),
    )
    .await
    .expect("second page");
    assert_eq!(second.len(), 1);
    assert_eq!(second[0]["pid"], 99105);
    tx.rollback().await.expect("rollback");
}
