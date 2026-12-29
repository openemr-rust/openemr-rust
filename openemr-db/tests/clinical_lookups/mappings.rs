//! Group and list identifiers imported from OpenEMR (W-04).

use super::fixture;
use openemr_db::{fhir_groups, fhir_value_sets};
use uuid::uuid;

/// FH7.181–FH7.182. The same practitioner may also have a Location.
/// Neither the existing group nor the unrelated mapping should be replaced.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_imported_group_keeps_its_uuid_and_members() {
    let mut tx = fixture(
        r"
        CREATE TEMP TABLE uuid_mapping (LIKE public.uuid_mapping INCLUDING ALL) ON COMMIT DROP;
        CREATE TEMP TABLE uuid_registry (LIKE public.uuid_registry INCLUDING ALL) ON COMMIT DROP;
        INSERT INTO users (id, uuid, username, npi) VALUES
          (99440, '00000000-0000-4000-8000-000000099440', 'syn99440', '99440');
        INSERT INTO patient_data (id, pid, uuid, providerid) VALUES
          (99441, 99441, '00000000-0000-4000-8000-000000099441', 99440);
        INSERT INTO uuid_mapping (uuid, target_uuid, resource) VALUES
          ('00000000-0000-4000-8000-000000099442', '00000000-0000-4000-8000-000000099440', 'GRÓUP'),
          ('00000000-0000-4000-8000-000000099443', '00000000-0000-4000-8000-000000099440', 'Location');
        ",
    )
    .await;
    let patient = uuid!("00000000-0000-4000-8000-000000099441");
    let group = uuid!("00000000-0000-4000-8000-000000099442");
    fhir_groups::map_all(&mut tx).await.unwrap();
    let rows = fhir_groups::search(&mut tx, &[], &[vec![patient]])
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["uuid"], group.to_string());
    assert_eq!(rows[0]["puuid"], patient.to_string());
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM uuid_mapping WHERE target_uuid = '00000000-0000-4000-8000-000000099440'",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(count, 2);
    tx.rollback().await.unwrap();
}

/// FH7.196–FH7.198, FH7.315. List membership, last change and active
/// options use the same list id. The catalog cannot be its own sublist.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn list_options_and_change_dates_follow_the_catalog_spelling() {
    let mut tx = fixture(
        r"
        CREATE TEMP TABLE list_options (LIKE public.list_options INCLUDING ALL) ON COMMIT DROP;
        INSERT INTO list_options (list_id, option_id, seq, activity, last_updated) VALUES
          ('LÍSTS', 'Syn99450', 1, 1, '2020-01-01'),
          ('lists', 'Syn99451', 1, 1, '2020-01-02'),
          ('LISTS', 'lists', 2, 1, '2020-01-03'),
          ('SÝN99450', 'First', 1, 1, '2020-02-01'),
          ('syn99450', 'Removed', 2, 0, '2020-03-01'),
          ('Syn99451', 'Other', 1, 1, '2020-04-01');
        ",
    )
    .await;
    let all = fhir_value_sets::lists(&mut tx, &[]).await.unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0]["option_id"], "Syn99450");
    assert_eq!(all[1]["option_id"], "Syn99451");
    let filters = [
        vec!["SYN99451".into(), "sýn99450".into()],
        vec!["SYN99450".into()],
    ];
    let selected = fhir_value_sets::lists(&mut tx, &filters).await.unwrap();
    assert_eq!(selected, all[..1]);
    assert_eq!(selected[0]["sublist_updated_date"], "2020-03-01 00:00:00");
    let options = fhir_value_sets::options(&mut tx, "Syn99450").await.unwrap();
    assert_eq!(options.len(), 1);
    assert_eq!(options[0]["option_id"], "First");
    tx.rollback().await.unwrap();
}
