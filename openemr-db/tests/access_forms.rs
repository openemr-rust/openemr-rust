//! `aclCheckForm`, `aclCheckIssue`, and the calendar category's ACO
//! (`AC4.71`–`AC4.73`), live in a rolled-back transaction, over the default
//! ACL (`AC4.8`) and the `registry`, `issue_types`, and calendar rows of
//! `database.sql`.

use openemr_db::access::{calendar_category_aco_spec, check_aco_spec, check_form, check_issue};

async fn pool() -> sqlx::PgPool {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    pool
}

const USER: &str = "ac471_fay";

/// A clinician, `ac471_fay`, and `ippf_specific` unset, in a transaction.
async fn fixture(pool: &sqlx::PgPool) -> sqlx::Transaction<'static, sqlx::Postgres> {
    let mut tx = pool.begin().await.expect("begin");
    sqlx::raw_sql(
        "INSERT INTO gacl_aro (id, section_value, value, order_value, name, hidden) VALUES (9471, 'users', 'ac471_fay', 10, 'Fay', 0);
         INSERT INTO gacl_groups_aro_map (group_id, aro_id) SELECT id, 9471 FROM gacl_aro_groups WHERE value = 'clin';
         DELETE FROM globals WHERE gl_name = 'ippf_specific';",
    )
    .execute(&mut *tx)
    .await
    .expect("fixture");
    tx
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn forms_are_checked_through_their_registry_spec() {
    let pool = pool().await;
    let mut tx = fixture(&pool).await;
    let spec = |s: &'static str| s;

    // Forms: each decides as its registry spec does.
    for (form, aco) in [
        ("soap", "encounters|notes"),
        ("newpatient", "patients|appt"),
        ("fee_sheet", "encounters|coding"),
    ] {
        for wanted in [&["write"][..], &["view"][..], &[][..]] {
            let expected = check_aco_spec(&mut tx, USER, spec(aco), wanted)
                .await
                .expect("spec");
            assert_eq!(
                check_form(&mut tx, USER, form, wanted).await.expect("form"),
                expected,
                "{form} {wanted:?}"
            );
        }
    }
    // A form without a registry row, or with an empty spec, is allowed.
    assert!(
        check_form(&mut tx, USER, "no_such_form", &["write"])
            .await
            .expect("missing")
    );
    sqlx::query("UPDATE registry SET aco_spec = 'admin|super' WHERE directory = 'soap'")
        .execute(&mut *tx)
        .await
        .expect("restrict");
    assert!(
        !check_form(&mut tx, USER, "soap", &["write"])
            .await
            .expect("restricted")
    );
    sqlx::query("UPDATE registry SET aco_spec = '' WHERE directory = 'soap'")
        .execute(&mut *tx)
        .await
        .expect("open");
    assert!(
        check_form(&mut tx, USER, "soap", &["write"])
            .await
            .expect("open")
    );

    tx.rollback().await.expect("rollback");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn issues_are_checked_through_the_current_categorys_spec() {
    let pool = pool().await;
    let mut tx = fixture(&pool).await;
    // Issues: the default category unless ippf_specific is true.
    sqlx::query("UPDATE issue_types SET aco_spec = 'admin|super' WHERE type = 'medication' AND category = 'ippf_specific'")
        .execute(&mut *tx)
        .await
        .expect("ippf");
    let default = check_aco_spec(&mut tx, USER, "patients|med", &["write"])
        .await
        .expect("med");
    // So that the IPPF row's denial below shows the category switched.
    assert!(
        default,
        "a clinician may write the default medication issues"
    );
    assert_eq!(
        check_issue(&mut tx, USER, "medication", &["write"])
            .await
            .expect("default"),
        default
    );
    sqlx::query(
        "INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ('ippf_specific', 0, 'true')",
    )
    .execute(&mut *tx)
    .await
    .expect("global");
    assert!(
        !check_issue(&mut tx, USER, "medication", &["write"])
            .await
            .expect("ippf")
    );
    assert!(
        check_issue(&mut tx, USER, "dental", &["write"])
            .await
            .expect("not in ippf: allowed")
    );
    sqlx::query("UPDATE issue_types SET active = 0 WHERE type = 'medication' AND category = 'ippf_specific'")
        .execute(&mut *tx)
        .await
        .expect("inactive");
    assert!(
        check_issue(&mut tx, USER, "medication", &["write"])
            .await
            .expect("inactive: allowed")
    );

    tx.rollback().await.expect("rollback");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_calendar_categorys_spec_is_read() {
    let pool = pool().await;
    let mut tx = fixture(&pool).await;
    // Calendar categories carry their spec; an unknown one has none.
    let (id, stored): (i64, String) = sqlx::query_as(
        "SELECT pc_catid, aco_spec FROM openemr_postcalendar_categories ORDER BY pc_catid LIMIT 1",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("category");
    assert_eq!(
        calendar_category_aco_spec(&mut tx, id).await.expect("aco"),
        Some(stored)
    );
    assert_eq!(
        calendar_category_aco_spec(&mut tx, 999_999)
            .await
            .expect("none"),
        None
    );
    tx.rollback().await.expect("rollback");
}
