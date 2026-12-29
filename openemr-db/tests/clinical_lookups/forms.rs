//! Synthetic forms with imported directory spellings (W-04).

use super::fixture;
use openemr_db::{
    fhir_averages, fhir_care_plans, fhir_responses, soap_notes,
    vitals::{self, By},
};
use uuid::uuid;

/// AP6.56, AP6.58. The note and visit must belong to the same patient.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn soap_read_and_update_use_the_same_form() {
    let mut tx = fixture(
        "
        INSERT INTO form_soap (id, pid, subjective) VALUES (99300, 99300, 'Synthetic');
        INSERT INTO forms (id, form_id, pid, encounter, formdir) VALUES
          (99300, 99300, 99300, 99300, 'SÓAP'),
          (99301, 99300, 99301, 99301, 'soap'),
          (99302, 99300, 99300, 99302, 'vitals')",
    )
    .await;
    for visit in [99301., 99302.] {
        assert_eq!(
            soap_notes::notes(&mut tx, 99300., visit, None)
                .await
                .unwrap(),
            Vec::new()
        );
        assert!(
            !soap_notes::update(
                &mut tx,
                (99300., visit, 99300.),
                [Some("Other".into()), None, None, None]
            )
            .await
            .unwrap()
        );
    }
    assert!(
        soap_notes::update(
            &mut tx,
            (99300., 99300., 99300.),
            [Some("Updated".into()), None, None, None]
        )
        .await
        .unwrap()
    );
    let notes = soap_notes::notes(&mut tx, 99300., 99300., Some(99300.))
        .await
        .unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["subjective"], "Updated");
    tx.rollback().await.unwrap();
}

/// AP6.59, FH7.59, FH7.155. The standard API adds an exact directory
/// filter. FHIR averages and individual observations use the same readings.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn vitals_and_averages_exclude_conflicting_and_deleted_forms() {
    let mut tx = fixture(
        "
        INSERT INTO patient_data (id, pid, uuid) VALUES
          (99310,99310,'00000000-0000-4000-8000-000000099310'),
          (99311,99311,'00000000-0000-4000-8000-000000099311');
        INSERT INTO form_encounter (id, pid, encounter) VALUES (99310,99310,99310);
        INSERT INTO form_vitals (id, pid, uuid, date, bps, bpd) VALUES
          (99310,99310,'00000000-0000-4000-8000-000000099312',now(),'120','80'),
          (99311,99311,'00000000-0000-4000-8000-000000099313',now(),'125','85'),
          (99312,99310,'00000000-0000-4000-8000-000000099314',now(),'130','90');
        INSERT INTO forms (id, form_id, pid, encounter, formdir, deleted) VALUES
          (99310,99310,99310,99310,'VÍTALS',0),
          (99311,99311,99310,99310,'vitals',0),
          (99312,99312,99310,99310,'vitals',1)",
    )
    .await;
    let patient = uuid!("00000000-0000-4000-8000-000000099310");
    let valid = uuid!("00000000-0000-4000-8000-000000099312");
    let conflicting = uuid!("00000000-0000-4000-8000-000000099313");
    for by in [
        By::Form("99310"),
        By::Form("99311"),
        By::Encounter("99310", "99310"),
        By::Uuid(conflicting),
    ] {
        assert_eq!(vitals::rows(&mut tx, by).await.unwrap(), Vec::new());
    }
    let rows = vitals::rows(&mut tx, By::Patient(patient)).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["uuid"], valid.to_string());
    assert_eq!(vitals::rows(&mut tx, By::Uuid(valid)).await.unwrap(), rows);
    let readings = fhir_averages::readings(&mut tx, &[vec![patient]], None)
        .await
        .unwrap();
    assert_eq!(readings.len(), 1);
    assert_eq!(readings[0]["form_uuid"], rows[0]["uuid"]);
    tx.rollback().await.unwrap();
}

/// FH7.97, FH7.101. A plan and a goal remain distinct under the same list.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn care_plan_form_type_and_mood_share_the_list_comparison() {
    let mut tx = fixture("
        CREATE TEMP TABLE list_options (LIKE public.list_options INCLUDING ALL) ON COMMIT DROP;
        INSERT INTO list_options (list_id,option_id,title,notes) VALUES
          ('PLAN_OF_CARE_TYPE','plan_of_care','Synthetic type','Synthetic mood');
        INSERT INTO patient_data (id, pid, uuid) VALUES (99320,99320,'00000000-0000-4000-8000-000000099320');
        INSERT INTO form_encounter (id,pid,encounter,uuid) VALUES (99320,99320,99320,'00000000-0000-4000-8000-000000099321');
        INSERT INTO forms (id, form_id, pid, encounter, formdir, deleted) VALUES
          (99320,99320,99320,99320,'CARE_PLÁN',0),
          (99321,99321,99320,99320,'care_plan',1),
          (99322,99322,99320,99321,'care_plan',0);
        INSERT INTO form_care_plan (id,pid,encounter,care_plan_type,description) VALUES
          (99320,99320,99320,'PLÁN_OF_CARE','Synthetic plan'),
          (99320,99320,99320,'GÓAL','Synthetic goal'),
          (99321,99320,99320,'plan_of_care','Deleted'),
          (99322,99320,99320,'plan_of_care','Wrong encounter')").await;
    let patients = [vec![uuid!("00000000-0000-4000-8000-000000099320")]];
    let lines = fhir_care_plans::lines(&mut tx, "plan_of_care", &[], &patients)
        .await
        .unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["mood"], "Synthetic mood");
    let goals = fhir_care_plans::lines(&mut tx, "goal", &[], &patients)
        .await
        .unwrap();
    assert_eq!(goals.len(), 1);
    assert_eq!(goals[0]["description"], "Synthetic goal");
    tx.rollback().await.unwrap();
}

/// FH7.193–FH7.195. A fallback must skip mismatched and deleted forms.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn response_uses_its_own_patients_current_assessment() {
    let mut tx = fixture("
        INSERT INTO patient_data (id,pid,uuid) VALUES (99330,99330,'00000000-0000-4000-8000-000000099330');
        INSERT INTO form_encounter (id,pid,encounter,uuid) VALUES
          (99330,99330,99330,'00000000-0000-4000-8000-000000099331'),
          (99331,99330,99331,'00000000-0000-4000-8000-000000099332');
        INSERT INTO questionnaire_response (id,uuid,response_id,patient_id) VALUES
          (99330,'00000000-0000-4000-8000-000000099333','response-99330',99330);
        INSERT INTO form_questionnaire_assessments (id,response_id,pid) VALUES
          (99330,'response-99330',99330),(99331,'RÉSPONSE-99330',99330);
        INSERT INTO forms (id, form_id, pid, encounter, formdir, deleted) VALUES
          (99330,99330,99331,99330,'questionnaire_assessments',0),
          (99331,99330,99330,99330,'questionnaire_assessments',1),
          (99332,99331,99330,99331,'QUESTIONNAIRE_ASSESSMENTS',0)").await;
    let search = fhir_responses::Search {
        patients: vec![vec![uuid!("00000000-0000-4000-8000-000000099330")]],
        ..Default::default()
    };
    let rows = fhir_responses::search(&mut tx, &search).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["euuid"], "00000000-0000-4000-8000-000000099332");
    tx.rollback().await.unwrap();
}
