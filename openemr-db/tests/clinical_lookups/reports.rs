//! Synthetic note, laboratory and observation fixtures for W-04.

use super::fixture;
use openemr_db::{
    fhir_labs,
    fhir_notes::{self, Kind},
    fhir_observation_forms as entries, fhir_procedures, fhir_reports,
};
use uuid::uuid;

/// FH7.128–FH7.134, FH7.327–FH7.328. The same note cannot be both
/// a report and a document. A category made only of spaces is missing.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn report_categories_choose_the_note_kind_and_preserve_its_author() {
    let mut tx = fixture(r#"
        INSERT INTO patient_data (id, pid, uuid) VALUES
          (99210, 99210, '00000000-0000-4000-8000-000000099210');
        INSERT INTO users (id, uuid, username, npi) VALUES
          (99210, '00000000-0000-4000-8000-000000099211', 'Sýn99210', '99210');
        INSERT INTO list_options (list_id, option_id, title, notes) VALUES
          ('CLINICAL_NOTE_CATEGORY', 'Sýn99210', 'Synthetic report', 'loinc:NÓTE99210 '),
          ('Clinical_Note_Category', 'syn99211', 'No code', '   '),
          ('Clinical_Note_Type', 'syn99210', 'Synthetic type', 'loinc:Týpe99210 '),
          ('CLINICAL_NOTE_TYPE', 'syn99211', 'Other type', 'loinc:TYPE99211');
        INSERT INTO forms (id, form_id, pid, formdir, deleted) VALUES
          (99210, 99210, 99210, 'CLÍNICAL_NOTES', 0),
          (99211, 99211, 99210, 'clinical_notes', 0),
          (99212, 99212, 99210, 'CLINICAL_NOTES', 1);
        INSERT INTO form_clinical_notes (id, uuid, pid, form_id, clinical_notes_category, "user", code) VALUES
          (99210, '00000000-0000-4000-8000-000000099212', 99210, 99210, 'syn99210', 'syn99210', 'LOINC:Týpe99210 '),
          (99211, '00000000-0000-4000-8000-000000099213', 99210, 99211, 'syn99211', 'syn99210', 'loinc:TYPE99211'),
          (99212, '00000000-0000-4000-8000-000000099214', 99210, 99212, 'syn99210', 'syn99210', 'LOINC:TYPE99210')"#).await;
    let patients = [vec![uuid!("00000000-0000-4000-8000-000000099210")]];
    let reports = fhir_notes::search(&mut tx, Kind::Reports, &[], &patients)
        .await
        .unwrap();
    let documents = fhir_notes::search(&mut tx, Kind::Documents, &[], &patients)
        .await
        .unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0]["category_title"], "Synthetic report");
    assert_eq!(
        reports[0]["author_uuid"],
        "00000000-0000-4000-8000-000000099211"
    );
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0]["uuid"], "00000000-0000-4000-8000-000000099213");
    assert_eq!(documents[0]["author_uuid"], reports[0]["author_uuid"]);
    assert!(
        fhir_notes::is_note_type(&mut tx, "type99210")
            .await
            .unwrap()
    );
    assert!(
        fhir_notes::is_note_type(&mut tx, "LOINC:type99211")
            .await
            .unwrap()
    );
    assert!(
        !fhir_notes::is_note_type(&mut tx, "other:type99211")
            .await
            .unwrap()
    );
    let categories = ["note99210".to_owned()];
    assert!(
        fhir_notes::supports_categories(&mut tx, &categories)
            .await
            .unwrap()
    );
    assert!(
        !fhir_notes::supports_categories(&mut tx, &["note99210".into(), "missing".into()])
            .await
            .unwrap()
    );
    let codes = vec![
        vec!["unrelated".into(), "loinc:type99210".into()],
        vec!["LOINC:TYPE99210  ".into()],
    ];
    assert_eq!(
        fhir_notes::filtered(&mut tx, Kind::Reports, &[], &patients, &categories, codes)
            .await
            .unwrap(),
        reports
    );
    let codes = vec![vec!["loinc:type99211".into()]];
    assert_eq!(
        fhir_notes::filtered(&mut tx, Kind::Documents, &[], &patients, &[], codes)
            .await
            .unwrap(),
        documents
    );
    let codes = vec![
        vec!["LOINC:TYPE99210".into()],
        vec!["loinc:type99211".into()],
    ];
    assert_eq!(
        fhir_notes::filtered(&mut tx, Kind::Reports, &[], &patients, &[], codes)
            .await
            .unwrap(),
        Vec::new()
    );
    tx.rollback().await.unwrap();
}

/// FH7.142–FH7.144. A deleted form can neither supply an entry nor
/// appear as a parent or member, even if the directory name is accented.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn observations_keep_only_current_members_and_resolve_their_options() {
    let mut tx = fixture(r#"
        INSERT INTO patient_data (id, pid, uuid) VALUES
          (99220, 99220, '00000000-0000-4000-8000-000000099220');
        INSERT INTO users (id, username, uuid) VALUES
          (99220, 'Sýn99220', '00000000-0000-4000-8000-000000099221');
        INSERT INTO list_options (list_id, option_id, title) VALUES
          ('OBSERVATION_TYPES', 'Sýn99220', 'Synthetic type'),
          ('Observation_Types', 'Sýn99221', 'Synthetic category');
        INSERT INTO forms (id, form_id, pid, formdir, deleted) VALUES
          (99220, 99220, 99220, 'observation', 1),
          (99221, 99220, 99220, 'OBSERVATION', 0),
          (99222, 99221, 99220, 'OBSERVATIÓN', 1),
          (99223, 99221, 99221, 'observation', 0);
        INSERT INTO form_observation (id, uuid, pid, form_id, activity, "user",
                                     code, ob_type, category, parent_observation_id) VALUES
          (99220, '00000000-0000-4000-8000-000000099222', 99220, 99220, 1, 'syn99220', 'A', 'syn99220', 'syn99221', NULL),
          (99221, '00000000-0000-4000-8000-000000099223', 99220, 99221, 1, NULL, 'B', NULL, NULL, 99220),
          (99222, '00000000-0000-4000-8000-000000099224', 99220, 99222, 1, NULL, 'C', NULL, NULL, 99221),
          (99223, '00000000-0000-4000-8000-000000099225', 99220, 99222, 1, NULL, 'D', NULL, NULL, 99220)"#).await;
    let patients = [vec![uuid!("00000000-0000-4000-8000-000000099220")]];
    let rows = entries::search(&mut tx, &[], &patients).await.unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["code"], "A");
    assert_eq!(rows[0]["type_title"], "Synthetic type");
    assert_eq!(rows[0]["category_title"], "Synthetic category");
    assert_eq!(rows[0]["user_uuid"], "00000000-0000-4000-8000-000000099221");
    assert_eq!(rows[1]["parent_uuid"], rows[0]["uuid"]);
    assert_eq!(rows[2]["code"], "C");
    assert!(rows[2]["parent_uuid"].is_null());
    let parts = entries::parts(&mut tx, "99220").await.unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0]["uuid"], rows[1]["uuid"]);
    tx.rollback().await.unwrap();
}

/// FH7.65–FH7.66, FH7.87–FH7.89, FH7.93–FH7.94. The report token and
/// procedure exclusion differ. DNR and TNP are always byte-exact.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn laboratory_tokens_and_exact_result_exclusions_are_distinct() {
    use fhir_reports::PanelCode::{AnyOf, Missing};
    let mut tx = fixture("
        INSERT INTO patient_data (id, pid, uuid) VALUES
          (99230, 99230, '00000000-0000-4000-8000-000000099230');
        INSERT INTO list_options (list_id, option_id, title, codes) VALUES
          ('PROC_RES_ABNORMAL', 'Sýn99230', 'Synthetic flag', 'SYN:99230');
        INSERT INTO procedure_type (procedure_type_id, procedure_code, standard_code) VALUES
          (99230, 'Sýn99230', 'Pánel99230 ');
        INSERT INTO procedure_order (procedure_order_id, uuid, patient_id) VALUES
          (99230, '00000000-0000-4000-8000-000000099231', 99230),
          (99231, '00000000-0000-4000-8000-000000099232', 99230);
        INSERT INTO procedure_order_code (procedure_order_id, procedure_order_seq, procedure_code, procedure_order_title) VALUES
          (99230, 1, 'syn99230', 'LABORATÓRY_TEST'),
          (99231, 1, 'syn99231', 'laboratory_test');
        INSERT INTO procedure_report (procedure_report_id, uuid, procedure_order_id) VALUES
          (99230, '00000000-0000-4000-8000-000000099233', 99230),
          (99231, '00000000-0000-4000-8000-000000099234', 99231);
        INSERT INTO procedure_result (procedure_result_id, uuid, procedure_report_id, result, abnormal) VALUES
          (99230, '00000000-0000-4000-8000-000000099235', 99230, 'dnr', 'syn99230'),
          (99231, '00000000-0000-4000-8000-000000099236', 99230, 'DNR', ''),
          (99232, '00000000-0000-4000-8000-000000099237', 99230, 'TNP', '');
        INSERT INTO lists (id, uuid, pid, type) VALUES
          (99230, '00000000-0000-4000-8000-000000099238', 99230, 'SÚRGERY')").await;
    let patients = [vec![uuid!("00000000-0000-4000-8000-000000099230")]];
    let labs = fhir_labs::search(&mut tx, &[], &patients).await.unwrap();
    assert_eq!(labs.len(), 1);
    assert_eq!(labs[0]["abnormal_title"], "Synthetic flag");
    assert_eq!(labs[0]["abnormal_codes"], "SYN:99230");
    let reports = fhir_reports::rows(&mut tx, &[], &patients).await.unwrap();
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0]["result_uuid"], labs[0]["uuid"]);
    assert_eq!(reports[0]["standard_code"], "Pánel99230 ");
    assert!(reports[1]["result_uuid"].is_null());
    let codes = vec![AnyOf(vec!["other".into(), "panel99230".into()])];
    assert_eq!(
        fhir_reports::filtered(&mut tx, &[], &patients, codes)
            .await
            .unwrap(),
        reports[..1]
    );
    assert_eq!(
        fhir_reports::filtered(&mut tx, &[], &patients, vec![Missing])
            .await
            .unwrap(),
        reports[1..]
    );
    assert_eq!(
        fhir_reports::filtered(&mut tx, &[], &patients, vec![AnyOf(vec![])])
            .await
            .unwrap(),
        Vec::new()
    );
    let orders = fhir_procedures::orders(&mut tx, &[], &patients)
        .await
        .unwrap();
    assert_eq!(orders.len(), 1);
    assert_eq!(orders[0]["uuid"], reports[0]["order_uuid"]);
    assert_eq!(orders[0]["standard_code"], reports[0]["standard_code"]);
    let surgeries = fhir_procedures::surgeries(&mut tx, &[], &patients)
        .await
        .unwrap();
    assert_eq!(surgeries.len(), 1);
    tx.rollback().await.unwrap();
}
