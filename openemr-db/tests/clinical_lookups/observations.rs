//! Imported Observation identities (W-04).

use super::fixture;
use openemr_db::fhir_vitals::{Source, observation, observation_ids};
use uuid::uuid;

/// FH7.59. A mapped code for another table must never become this
/// reading's id. Parse each path the same way for search and direct read.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn imported_observation_ids_match_in_both_directions() {
    let mut tx = fixture(
        r#"
        CREATE TEMP TABLE uuid_mapping (LIKE public.uuid_mapping INCLUDING ALL) ON COMMIT DROP;
        CREATE TEMP TABLE uuid_registry (LIKE public.uuid_registry INCLUDING ALL) ON COMMIT DROP;
        INSERT INTO uuid_mapping (uuid, resource, "table", target_uuid, resource_path)
        SELECT id::uuid, resource, source, '00000000-0000-4000-8000-000000099460', path FROM (VALUES
          ('00000000-0000-4000-8000-000000099461', 'Observation', 'FORM_VITALS',
           'category=vital-signs&code=29463-7'),
          ('00000000-0000-4000-8000-000000099462', 'observation', 'form_vitals',
           'category=vital-signs&code=29463-7'),
          ('00000000-0000-4000-8000-000000099463', 'Observation', 'form_vitals',
           'category=social-history&code=29463-7'),
          ('00000000-0000-4000-8000-000000099464', 'Observation', 'form_vitals',
           'code=old&co%64e=29463%2D7&category=vital%2Dsigns&extra=1')
        ) AS imported(id, resource, source, path);
        "#,
    )
    .await;
    let row = uuid!("00000000-0000-4000-8000-000000099460");
    let mapped = uuid!("00000000-0000-4000-8000-000000099464");
    for wrong in [
        uuid!("00000000-0000-4000-8000-000000099461"),
        uuid!("00000000-0000-4000-8000-000000099462"),
        uuid!("00000000-0000-4000-8000-000000099463"),
    ] {
        assert_eq!(
            observation(&mut tx, Source::Vitals, wrong).await.unwrap(),
            None
        );
    }
    let ids = observation_ids(&mut tx, Source::Vitals, row, &["29463-7"])
        .await
        .unwrap();
    assert_eq!(ids, [mapped]);
    assert_eq!(
        observation(&mut tx, Source::Vitals, mapped).await.unwrap(),
        Some((row, "29463-7".into()))
    );
    tx.rollback().await.unwrap();
}

/// FH7.59, FH7.69, FH7.148, FH7.151, FH7.156. Multiple values from
/// one source have separate ids, repeated codes reuse them immediately.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn repeated_codes_allocate_once_and_averages_keep_their_calculation() {
    let mut tx = fixture(
        r"
        CREATE TEMP TABLE uuid_mapping (LIKE public.uuid_mapping INCLUDING ALL) ON COMMIT DROP;
        CREATE TEMP TABLE uuid_registry (LIKE public.uuid_registry INCLUDING ALL) ON COMMIT DROP;
        ",
    )
    .await;
    let row = uuid!("00000000-0000-4000-8000-000000099470");
    for (source, code) in [
        (Source::Vitals, "29463-7"),
        (Source::Patient, "76690-7"),
        (Source::History, "72166-2"),
        (Source::Screening, "82810-3"),
        (
            Source::EncounterAverage,
            "96607-7&calculation=bp-MeanEncounter",
        ),
    ] {
        let ids = observation_ids(&mut tx, source, row, &[code, code])
            .await
            .unwrap();
        assert_eq!(ids[0], ids[1]);
        assert_eq!(
            observation(&mut tx, source, ids[0]).await.unwrap(),
            Some((row, code.into()))
        );
    }
    let codes = [
        "96607-7&calculation=bp-Mean3Day",
        "96607-7&calculation=bp-MeanLast5",
    ];
    let ids = observation_ids(&mut tx, Source::PatientAverage, row, &codes)
        .await
        .unwrap();
    assert_ne!(ids[0], ids[1]);
    sqlx::query("UPDATE uuid_mapping SET resource_path = 'calculation=bp-Mean3Day&code=96607-7&category=vital-signs' WHERE uuid = $1")
        .bind(ids[0]).execute(&mut *tx).await.unwrap();
    let again = observation_ids(&mut tx, Source::PatientAverage, row, &codes)
        .await
        .unwrap();
    assert_eq!(again, ids);
    assert_eq!(
        observation(&mut tx, Source::PatientAverage, ids[0])
            .await
            .unwrap(),
        Some((row, codes[0].into()))
    );
    assert_eq!(
        observation(&mut tx, Source::Patient, ids[0]).await.unwrap(),
        None
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM uuid_registry")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(count, 7);
    tx.rollback().await.unwrap();
}

/// FH7.59, FH7.156. A decoded value cannot introduce a new query field.
#[test]
fn observation_paths_require_scalar_fields_and_exact_categories() {
    for invalid in [
        "code=29463-7",
        "category=VITAL-SIGNS&code=29463-7",
        "category=vital-signs&code=",
        "category=vital-signs&code=29463-7&code%5B%5D=8867-4",
        "category%5B0%5D=vital-signs&code=29463-7",
    ] {
        assert_eq!(Source::Vitals.observation_code(invalid), None);
    }
    assert_eq!(
        Source::PatientAverage
            .observation_code("category=vital-signs&code=96607-7%26calculation%3Dbp-Mean3Day"),
        None
    );
}
