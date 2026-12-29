//! W-04. Compare SQL lookups with PHP array keys.

use super::fixture;
use openemr_db::{employers, fhir_history, fhir_social};
use uuid::uuid;

/// AP6.98, FH7.69, FH7.149. Standard and FHIR reads agree on the employer's
/// codes. A similarly spelled PHP array key must still miss.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn employer_and_smoking_options_ignore_case_and_accents() {
    let mut tx = fixture(
        r"
        INSERT INTO patient_data (id, pid, uuid, sexual_orientation) VALUES
          (99430, 99430, '00000000-0000-4000-8000-000000099430', 'syn99430');
        INSERT INTO employer_data (id, pid, uuid, occupation, industry) VALUES
          (99430, 99430, '00000000-0000-4000-8000-000000099431', 'syn99430', 'syn99431');
        INSERT INTO history_data (id, pid, uuid, tobacco) VALUES
          (99430, 99430, '00000000-0000-4000-8000-000000099432', '|||syn99432|');
        INSERT INTO list_options (list_id, option_id, title, codes) VALUES
          ('ÓccupationODH', 'SYN99430', 'Occupation', 'X:30'),
          ('industryodh', 'Sýn99431', 'Industry', 'X:31'),
          ('Smoking_Status', 'Sýn99432', 'Status', 'X:32'),
          ('sexual_orientation', 'Syn99430', 'Other option', 'X:33'),
          ('Sexual_Orientation', 'syn99430', 'Other list', 'X:34');
    ",
    )
    .await;
    let patient = uuid!("00000000-0000-4000-8000-000000099430");
    let patients = [vec![patient]];
    let standard = employers::search(&mut tx, patient, &[]).await.unwrap();
    let fhir = fhir_social::occupations(&mut tx, &[], &patients)
        .await
        .unwrap();
    for (key, fhir_key, expected) in [
        ("occupation_codes", "value_codes", "X:30"),
        ("occupation_codes_display", "value_title", "Occupation"),
        ("industry_codes", "industry_codes", "X:31"),
        ("industry_codes_display", "industry_title", "Industry"),
    ] {
        assert_eq!(standard[0][key], expected);
        assert_eq!(fhir[0][fhir_key], expected);
    }
    let history = fhir_history::tobacco(&mut tx, None, &patients)
        .await
        .unwrap();
    assert_eq!(history[0]["smoking_codes"], "X:32");
    assert_eq!(history[0]["smoking_title"], "Status");
    let exact = fhir_social::orientations(&mut tx, &patients).await.unwrap();
    assert_eq!(exact.len(), 1);
    assert!(exact[0]["value_codes"].is_null());
    tx.rollback().await.unwrap();
}

/// FH7.151–FH7.152. Status and intent may share an option id, but only
/// their own list supplies the coding. The encounter must be the patient's.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn screening_uses_the_right_list_and_encounter() {
    let mut tx = fixture(
        r"
        INSERT INTO patient_data (id, pid, uuid) VALUES
          (99500, 99500, '00000000-0000-4000-8000-000000099500');
        INSERT INTO form_encounter (id, pid, encounter, uuid, sensitivity) VALUES
          (99500, 99500, 99500, '00000000-0000-4000-8000-000000099501', 'restricted'),
          (99501, 99501, 99501, '00000000-0000-4000-8000-000000099502', 'other');
        INSERT INTO form_history_sdoh (id, uuid, pid, encounter, pregnancy_status, pregnancy_intent) VALUES
          (99500, '00000000-0000-4000-8000-000000099503', 99500, 99500, 'syn99500', 'SÝN99500'),
          (99501, '00000000-0000-4000-8000-000000099504', 99500, 99501, 'syn99501', NULL);
        INSERT INTO list_options (list_id, option_id, title, codes) VALUES
          ('Pregnancy_Status', 'Sýn99500', 'Synthetic status', 'X:01'),
          ('Pregnancy_Intént', 'syn99500', 'Synthetic intent', 'X:02'),
          ('pregnancy_intent', 'syn99501', 'Different list', 'X:03');
        ",
    )
    .await;
    let patients = [vec![uuid!("00000000-0000-4000-8000-000000099500")]];
    let rows = fhir_social::pregnancies(&mut tx, &[], &patients)
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["status_codes"], "X:01");
    assert_eq!(rows[0]["status_title"], "Synthetic status");
    assert_eq!(rows[0]["intent_codes"], "X:02");
    assert_eq!(rows[0]["intent_title"], "Synthetic intent");
    assert_eq!(rows[0]["sensitivity"], "restricted");
    assert_eq!(rows[1]["pregnancy_status"], "syn99501");
    assert!(rows[1]["status_codes"].is_null());
    assert!(rows[1]["euuid"].is_null());
    tx.rollback().await.unwrap();
}
