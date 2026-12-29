//! Synthetic coverage for the list and location joins in `W-04`.
//! Each fixture is rolled back, including on assertion failure.

use openemr_db::{
    conditions, encounters, fhir_allergies, fhir_conditions, fhir_locations, issues, prescriptions,
};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::{Uuid, uuid};

async fn fixture(sql: &'static str) -> Transaction<'static, Postgres> {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    let mut tx = pool.begin().await.expect("begin");
    sqlx::raw_sql(sql)
        .execute(&mut *tx)
        .await
        .expect("synthetic fixture");
    tx
}

/// `AP6.50`, `AP6.53`–`AP6.55`, `FH7.82`. Reuse the mapped UUID, including
/// when the same facility appears in both encounter location columns.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn encounter_reuses_the_location_and_keeps_group_membership_exact() {
    const PATIENT: Uuid = uuid!("00000000-0000-4000-8000-000000099130");
    const LOCATION: Uuid = uuid!("00000000-0000-4000-8000-000000099132");
    let mut tx = fixture(
        r#"CREATE TEMP TABLE uuid_mapping (LIKE public.uuid_mapping INCLUDING ALL) ON COMMIT DROP;
           CREATE TEMP TABLE uuid_registry (LIKE public.uuid_registry INCLUDING ALL) ON COMMIT DROP;
           INSERT INTO patient_data (id, pid, uuid) VALUES
             (99130, 99130, '00000000-0000-4000-8000-000000099130');
           INSERT INTO facility (id, uuid, name) VALUES
             (99131, '00000000-0000-4000-8000-000000099131', 'Synthetic site');
           INSERT INTO uuid_mapping (uuid, target_uuid, resource) VALUES
             ('00000000-0000-4000-8000-000000099132', '00000000-0000-4000-8000-000000099131', 'locatión'),
             ('00000000-0000-4000-8000-000000099133', '00000000-0000-4000-8000-000000099131', 'Group');
           INSERT INTO users (id, username) VALUES (99130, 'Sýn99130');
           INSERT INTO groups (id, "user", name) VALUES (99130, 'Sýn99130', 'Synthetic group');
           INSERT INTO list_options (list_id, option_id, title, notes) VALUES
             ('_ACTENCOUNTERCODE', 'Sýn99130', 'Synthetic class', 'Class notes'),
             ('DÍSCHARGE-DISPOSITION', 'Sýn99131', 'Synthetic discharge', ''),
             ('other', 'syn99131', 'Wrong list', '');
           INSERT INTO form_encounter (id, encounter, pid, facility_id, billing_facility,
                                       class_code, discharge_disposition)
             VALUES (99130, 99130, 99130, 99131, 99131, 'syn99130', 'syn99131')"#
    ).await;
    fhir_locations::map_all(&mut tx).await.unwrap();
    let sites = fhir_locations::search(&mut tx, fhir_locations::Place::Facility, &[], None)
        .await
        .unwrap();
    let mapped: Vec<_> = sites
        .iter()
        .filter(|s| s["name"] == "Synthetic site")
        .collect();
    assert_eq!(mapped.len(), 1);
    assert_eq!(mapped[0]["uuid"], LOCATION.to_string());
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM uuid_mapping WHERE target_uuid = '00000000-0000-4000-8000-000000099131'",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(count, 2, "the original location and group only");
    let rows = encounters::of_patient(&mut tx, PATIENT, None)
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    for key in ["facility_location_uuid", "billing_location_uuid"] {
        assert_eq!(rows[0][key], LOCATION.to_string());
    }
    assert_eq!(rows[0]["class_title"], "Class notes");
    assert_eq!(rows[0]["discharge_disposition_text"], "Synthetic discharge");
    assert!(encounters::class_listed(&mut tx, "syn99130").await.unwrap());
    assert!(
        encounters::username_known(&mut tx, "syn99130")
            .await
            .unwrap()
    );
    assert_eq!(
        encounters::group_of(&mut tx, "syn99130").await.unwrap(),
        None
    );
    assert_eq!(
        encounters::group_of(&mut tx, "Sýn99130")
            .await
            .unwrap()
            .as_deref(),
        Some("Synthetic group")
    );
    tx.rollback().await.unwrap();
}

/// `AP6.62`, `AP6.69`, `FH7.36`, `FH7.44`. The encounter diagnosis service
/// uses a token for the issue type. The other services use exact strings.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn conditions_distinguish_token_types_from_exact_types() {
    use fhir_conditions::Kind;
    let patient = uuid!("00000000-0000-4000-8000-000000099140");
    let mut tx = fixture(
        r#"INSERT INTO patient_data (id, pid, uuid) VALUES
             (99140, 99140, '00000000-0000-4000-8000-000000099140');
           INSERT INTO list_options (list_id, option_id, title) VALUES
             ('CONDITION-VERIFICATION', 'Sýn99140', 'Problem verified'),
             ('ALLERGYINTOLERANCE-VERIFICATION', 'Sýn99140', 'Allergy verified'),
             ('RÉACTION', 'Sýn99140', 'Reaction title'),
             ('OBSERVATION_TYPES', 'Sýn99140', 'Concern subtype');
           INSERT INTO users (id, username, facility) VALUES (99140, 'Sýn99140', 'Síte99140');
           INSERT INTO facility (id, uuid, name) VALUES
             (99140, '00000000-0000-4000-8000-000000099148', 'site99140');
           INSERT INTO lists (id, pid, uuid, type, activity, "user", verification, reaction, subtype) VALUES
             (99141, 99140, '00000000-0000-4000-8000-000000099141', 'medical_problem', 1, 'syn99140', 'syn99140', '', ''),
             (99142, 99140, '00000000-0000-4000-8000-000000099142', 'MEDICAL_PROBLEM', 1, '', '', '', ''),
             (99143, 99140, '00000000-0000-4000-8000-000000099143', 'allergy', 1, 'syn99140', 'syn99140', 'syn99140', ''),
             (99144, 99140, '00000000-0000-4000-8000-000000099144', 'ALLERGY', 1, '', '', '', ''),
             (99145, 99140, '00000000-0000-4000-8000-000000099145', 'health_concern', 1, '', '', '', 'syn99140'),
             (99146, 99140, '00000000-0000-4000-8000-000000099146', 'MEDICAL_PROBLEM', 1, '', '', '', '');
           INSERT INTO form_encounter (id, pid, encounter) VALUES (99140, 99140, 99140);
           INSERT INTO issue_encounter (id, pid, encounter, list_id, resolved, created_at)
             VALUES (99140, 99140, 99140, 99142, 0, '2024-01-01')"#
    ).await;
    let filter = conditions::Search {
        puuid: Some(patient),
        uuid: None,
    };
    let problems = conditions::search(&mut tx, filter).await.unwrap();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0]["provider_username"], "Sýn99140");
    assert_eq!(problems[0]["verification_title"], "Problem verified");
    let allergies = conditions::allergies(&mut tx, filter).await.unwrap();
    let patients = [vec![patient]];
    let fhir = fhir_allergies::search(&mut tx, &[], &patients)
        .await
        .unwrap();
    for rows in [&allergies, &fhir] {
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["reaction_title"], "Reaction title");
        assert_eq!(rows[0]["verification_title"], "Allergy verified");
    }
    assert_eq!(
        allergies[0]["organization_uuid"],
        "00000000-0000-4000-8000-000000099148"
    );
    for (kind, suffix) in [
        (Kind::Problem, "41"),
        (Kind::Diagnosis, "42"),
        (Kind::Concern, "45"),
    ] {
        let rows = fhir_conditions::of_kind(&mut tx, kind, &[], &patients)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "{kind:?}");
        assert_eq!(
            rows[0]["uuid"],
            format!("00000000-0000-4000-8000-0000000991{suffix}")
        );
        if kind == Kind::Concern {
            assert_eq!(rows[0]["subtype_title"], "Concern subtype");
        }
    }
    tx.rollback().await.unwrap();
}

/// `AP6.71`–`AP6.72`, `AP6.81`–`AP6.82`. The medication list, owner
/// lookup and prescription union must agree. A request filter stays exact.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn medication_ownership_and_option_joins_agree_with_the_list() {
    let patient = uuid!("00000000-0000-4000-8000-000000099150");
    let medication = uuid!("00000000-0000-4000-8000-000000099151");
    let mut tx = fixture(
        r#"INSERT INTO patient_data (id, pid, uuid) VALUES
             (99150, 99150, '00000000-0000-4000-8000-000000099150');
           INSERT INTO users (id, uuid, username, npi) VALUES
             (99150, '00000000-0000-4000-8000-000000099153', 'Sýn99150', '99150');
           INSERT INTO list_options (list_id, option_id, title) VALUES
             ('DRUG_ROUTE', 'Sýn99150', 'Synthetic route'),
             ('DRUG_UNITS', '99150', 'Synthetic unit'),
             ('DRUG_INTERVAL', '99150', 'Synthetic interval'),
             ('MEDICATION_ADHERENCE', 'Sýn99150', 'Synthetic adherence'),
             ('MEDICATION_ADHERENCE', 'Sýn99151', 'Synthetic source');
           INSERT INTO prescriptions (id, uuid, patient_id, drug, route, unit, "interval",
                                      txdate, usage_category_title, request_intent_title) VALUES
             (99150, '00000000-0000-4000-8000-000000099152', 99150, 'Synthetic prescription',
              'syn99150', 99150, 99150, '2024-01-01', '', '');
           INSERT INTO lists (id, pid, uuid, type, "user", title) VALUES
             (99151, 99150, '00000000-0000-4000-8000-000000099151', 'MÉDICATION', 'syn99150', 'Synthetic entry');
           INSERT INTO lists_medication (id, list_id, usage_category_title, request_intent_title,
                                         medication_adherence, medication_adherence_information_source)
             VALUES (99151, 99151, '', '', 'syn99150', 'syn99151')"#
    ).await;
    let mut search = prescriptions::Search {
        patient: Some(patient),
        ..prescriptions::Search::default()
    };
    let rows = prescriptions::rows(&mut tx, &search).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["pruuid"], "00000000-0000-4000-8000-000000099153");
    assert_eq!(rows[0]["medication_adherence_title"], "Synthetic adherence");
    assert_eq!(
        rows[0]["medication_adherence_information_source_title"],
        "Synthetic source"
    );
    assert_eq!(rows[1]["route_title"], "Synthetic route");
    assert_eq!(rows[1]["unit_title"], "Synthetic unit");
    assert_eq!(rows[1]["interval_title"], "Synthetic interval");
    assert_eq!(
        prescriptions::owner(&mut tx, medication).await.unwrap(),
        Some(patient)
    );
    search.equal.push(("drug", "synthetic entry".into()));
    assert_eq!(
        prescriptions::rows(&mut tx, &search).await.unwrap().len(),
        0
    );
    search.equal = vec![("drug", "Synthetic entry".into())];
    assert_eq!(
        prescriptions::rows(&mut tx, &search).await.unwrap().len(),
        1
    );
    let key = (99150.0, "medication", 99151.0);
    for other in [
        (99152.0, key.1, key.2),
        (key.0, "surgery", key.2),
        (key.0, key.1, 99152.0),
    ] {
        assert!(
            !issues::update(&mut tx, other, [Some("Wrong".into()), None, None, None])
                .await
                .unwrap()
        );
        issues::delete(&mut tx, other.0, other.1, other.2)
            .await
            .unwrap();
    }
    assert!(
        issues::update(&mut tx, key, [Some("Updated".into()), None, None, None])
            .await
            .unwrap()
    );
    let list = issues::rows(&mut tx, key.0, key.1, Some(key.2))
        .await
        .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["title"], "Updated");
    issues::delete(&mut tx, key.0, key.1, key.2).await.unwrap();
    assert_eq!(
        prescriptions::owner(&mut tx, medication).await.unwrap(),
        None
    );
    tx.rollback().await.unwrap();
}

/// The empty response on PUT cannot prove the title changed. Check the
/// stored values as well as the patient and issue guards (`AP6.67`–`AP6.70`).
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn mixed_type_writes_still_require_the_right_owner_and_kind() {
    use conditions::Issue::{Allergy, MedicalProblem};
    let mut tx = fixture(
        "INSERT INTO patient_data (id, pid, uuid) VALUES
          (99160, 99160, '00000000-0000-4000-8000-000000099160'),
          (99161, 99161, '00000000-0000-4000-8000-000000099161');
         INSERT INTO lists (id, pid, uuid, type, title) VALUES
          (99160, 99160, '00000000-0000-4000-8000-000000099162', 'MEDICAL_PROBLEM', 'Synthetic problem'),
          (99161, 99160, '00000000-0000-4000-8000-000000099163', 'ALLERGY', 'Synthetic allergy')",
    ).await;
    let patient = uuid!("00000000-0000-4000-8000-000000099160");
    let other = uuid!("00000000-0000-4000-8000-000000099161");
    for (id, kind, wrong_kind, title) in [
        (
            uuid!("00000000-0000-4000-8000-000000099162"),
            MedicalProblem,
            Allergy,
            "Synthetic problem",
        ),
        (
            uuid!("00000000-0000-4000-8000-000000099163"),
            Allergy,
            MedicalProblem,
            "Synthetic allergy",
        ),
    ] {
        let change = [("title", Some("Synthetic change".to_owned()))];
        assert_eq!(
            conditions::pid_of(&mut tx, kind, id).await.unwrap(),
            Some(99160)
        );
        assert_eq!(
            conditions::pid_of(&mut tx, wrong_kind, id).await.unwrap(),
            None
        );
        conditions::update(&mut tx, kind, id, 99161, &change)
            .await
            .unwrap();
        conditions::update(&mut tx, wrong_kind, id, 99160, &change)
            .await
            .unwrap();
        conditions::delete(&mut tx, kind, other, id).await.unwrap();
        conditions::delete(&mut tx, wrong_kind, patient, id)
            .await
            .unwrap();
        let read = "SELECT title FROM lists WHERE uuid = $1";
        assert_eq!(
            sqlx::query_scalar::<_, String>(read)
                .bind(id)
                .fetch_one(&mut *tx)
                .await
                .unwrap(),
            title
        );
        conditions::update(&mut tx, kind, id, 99160, &change)
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, String>(read)
                .bind(id)
                .fetch_one(&mut *tx)
                .await
                .unwrap(),
            "Synthetic change"
        );
        conditions::delete(&mut tx, kind, patient, id)
            .await
            .unwrap();
        assert!(!conditions::exists(&mut tx, id).await.unwrap());
    }
    tx.rollback().await.unwrap();
}

/// AP6.77–AP6.78. Both API and FHIR reads use the same list and CVX joins.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn immunization_uses_the_list_and_code_type_and_preserves_source_rules() {
    use openemr_db::immunizations;
    let mut tx = fixture(
        "CREATE TEMP TABLE code_types (LIKE public.code_types INCLUDING ALL) ON COMMIT DROP;
         CREATE TEMP TABLE codes (LIKE public.codes INCLUDING ALL) ON COMMIT DROP;
         INSERT INTO code_types (ct_id, ct_key) VALUES (170, 'cvX');
         INSERT INTO codes (id, code_text, code, code_type) VALUES
           (99170, 'Synthetic vaccine', 'Sýn99170', 170),
           (99171, 'Wrong code type', 'syn99170', 171);
         INSERT INTO list_options (list_id, option_id, title) VALUES
           ('IMMUNIZATION_ADMINISTERED_SITE', 'Sýn99170', 'Synthetic site'),
           ('DRUG_UNITS', 'Sýn99170', 'Synthetic dose'),
           ('IMMUNIZATION_REFUSAL_REASON', 'Sýn99170', 'Synthetic refusal');
         INSERT INTO immunizations (id, uuid, update_date, cvx_code, administration_site,
                amount_administered_unit, refusal_reason, information_source) VALUES
           (99170, '00000000-0000-4000-8000-000000099170', now(), 'syn99170',
            'syn99170', 'syn99170', 'syn99170', 'ÓTHER_PROVIDER'),
           (99171, '00000000-0000-4000-8000-000000099171', now(), NULL,
            NULL, NULL, NULL, 'NÉW_IMMUNIZATION_RECORD')",
    )
    .await;
    let id = uuid!("00000000-0000-4000-8000-000000099170");
    let rows = immunizations::rows(&mut tx, Some(id)).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["cvx_code_text"], "Synthetic vaccine");
    assert_eq!(rows[0]["site_display"], "Synthetic site");
    assert_eq!(rows[0]["amount_administered_unit_title"], "Synthetic dose");
    assert_eq!(rows[0]["refusal_reason_description"], "Synthetic refusal");
    let other = uuid!("00000000-0000-4000-8000-000000099171");
    let both = immunizations::search(&mut tx, &[vec![id, other]], &[])
        .await
        .unwrap();
    assert_eq!(both.len(), 2);
    assert_eq!(both[0]["primarySource"], true);
    assert_eq!(both[1]["primarySource"], false);
    tx.rollback().await.unwrap();
}

/// FH7.170, FH7.173–FH7.174. A fill can use only its own patient's dosage.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn dispense_and_drug_share_the_form_but_dosage_requires_the_same_patient() {
    use openemr_db::{fhir_dispenses, fhir_drugs};
    let mut tx = fixture(
        r#"INSERT INTO patient_data (id, pid, uuid) VALUES
             (99180, 99180, '00000000-0000-4000-8000-000000099180'),
             (99181, 99181, '00000000-0000-4000-8000-000000099181');
           INSERT INTO list_options (list_id, option_id, title) VALUES
             ('DRUG_FORM', 'Sýn99180', 'Synthetic form'),
             ('ACT_PHARMACY_SUPPLY_TYPE', 'Sýn99180', 'Synthetic fill'),
             ('DRUG_ROUTE', 'Sýn99180', 'Synthetic route'),
             ('DRUG_UNITS', '99180', 'Synthetic unit'),
             ('DRUG_INTERVAL', '99180', 'Synthetic interval');
           INSERT INTO drugs (drug_id, uuid, name, form) VALUES
             (99180, '00000000-0000-4000-8000-000000099182', 'Synthetic drug', 'syn99180');
           INSERT INTO prescriptions (id, patient_id, route, unit, "interval", txdate,
                                      usage_category_title, request_intent_title) VALUES
             (99180, 99180, 'syn99180', 99180, 99180, '2024-01-01', '', '');
           INSERT INTO drug_sales (sale_id, uuid, drug_id, inventory_id, prescription_id, pid,
                                   sale_date, pharmacy_supply_type) VALUES
             (99180, '00000000-0000-4000-8000-000000099183', 99180, 1, 99180, 99180, '2024-01-02', 'syn99180'),
             (99181, '00000000-0000-4000-8000-000000099184', 99180, 1, 99180, 99181, '2024-01-01', 'syn99180')"#
    ).await;
    let drug = uuid!("00000000-0000-4000-8000-000000099182");
    let rows = fhir_drugs::search(&mut tx, &[vec![drug]]).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["form"], "Synthetic form");
    let ids = vec![
        uuid!("00000000-0000-4000-8000-000000099183"),
        uuid!("00000000-0000-4000-8000-000000099184"),
    ];
    let fills = fhir_dispenses::search(&mut tx, &[ids], &[]).await.unwrap();
    assert_eq!(fills.len(), 2);
    assert_eq!(fills[0]["form"], rows[0]["form"]);
    assert_eq!(fills[0]["supply_title"], "Synthetic fill");
    for (key, title) in [
        ("route_title", "Synthetic route"),
        ("unit_title", "Synthetic unit"),
        ("interval_title", "Synthetic interval"),
    ] {
        assert_eq!(fills[0][key], title);
        assert!(fills[1][key].is_null());
    }
    tx.rollback().await.unwrap();
}

#[path = "clinical_lookups/reports.rs"]
mod reports;

#[path = "clinical_lookups/forms.rs"]
mod forms;

#[path = "clinical_lookups/directory.rs"]
mod directory;

#[path = "clinical_lookups/social.rs"]
mod social;

#[path = "clinical_lookups/mappings.rs"]
mod mappings;

#[path = "clinical_lookups/observations.rs"]
mod observations;

#[path = "clinical_lookups/remaining.rs"]
mod remaining;
