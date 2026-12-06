//! The generated core-tables migration, behaving in PostgreSQL 19 (`SC2`).
//! Ignored by default; needs `OPENEMR_TEST_DATABASE_URL`.

use sqlx::{PgPool, Row as _};

async fn migrated() -> PgPool {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL")
        .expect("OPENEMR_TEST_DATABASE_URL names a disposable PostgreSQL 19 database");
    let pool = PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    pool
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn the_core_tables_exist_with_lower_case_columns() {
    let pool = migrated().await;
    for (table, column) in [
        ("patient_data", "dob"),
        ("patient_data", "providerid"),
        ("users", "username"),
        ("users_secure", "password"),
        ("facility", "facility_npi"),
        ("uuid_registry", "table_name"),
        ("list_options", "option_value"),
    ] {
        let found: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM information_schema.columns WHERE table_name = $1 AND column_name = $2",
        )
        .bind(table)
        .bind(column)
        .fetch_one(&pool)
        .await
        .expect("query");
        assert_eq!(found, 1, "{table}.{column} (SC2.4)");
    }
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn uuid_and_identity_columns_have_their_postgresql_types() {
    let pool = migrated().await;
    let rows = sqlx::query(
        "SELECT table_name, column_name, data_type, is_identity FROM information_schema.columns \
         WHERE (table_name, column_name) IN (('patient_data','uuid'),('patient_data','id'),('list_options','option_value'),('users_secure','last_update'))",
    )
    .fetch_all(&pool)
    .await
    .expect("query");
    let found: Vec<(String, String, String, String)> = rows
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    for expected in [
        ("patient_data", "uuid", "uuid", "NO"),
        ("patient_data", "id", "bigint", "YES"),
        ("list_options", "option_value", "real", "NO"),
        (
            "users_secure",
            "last_update",
            "timestamp with time zone",
            "NO",
        ),
    ] {
        let expected = (
            expected.0.to_string(),
            expected.1.to_string(),
            expected.2.to_string(),
            expected.3.to_string(),
        );
        assert!(found.contains(&expected), "{expected:?} in {found:?}");
    }
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn patient_data_has_no_invented_primary_key() {
    let pool = migrated().await;
    let keys: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.table_constraints WHERE table_name = 'patient_data' AND constraint_type = 'PRIMARY KEY'",
    )
    .fetch_one(&pool)
    .await
    .expect("query");
    assert_eq!(keys, 0, "SC2.13");
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn on_update_advances_last_updated_unless_the_update_sets_it() {
    let pool = migrated().await;
    let mut tx = pool.begin().await.expect("begin");
    let list = format!("sc2_11_{}", uuid::Uuid::new_v4().simple());
    sqlx::query("INSERT INTO list_options (list_id, option_id, title, last_updated) VALUES ($1, 'a', 'A', '2000-01-01 00:00:00')")
        .bind(&list)
        .execute(&mut *tx)
        .await
        .expect("insert");

    // A change to another column advances last_updated (SC2.11).
    sqlx::query("UPDATE list_options SET title = 'B' WHERE list_id = $1")
        .bind(&list)
        .execute(&mut *tx)
        .await
        .expect("update title");
    let advanced: bool = sqlx::query_scalar(
        "SELECT last_updated > '2000-01-01 00:00:00' FROM list_options WHERE list_id = $1",
    )
    .bind(&list)
    .fetch_one(&mut *tx)
    .await
    .expect("read");
    assert!(advanced, "a changed row advances last_updated");

    // Setting it explicitly keeps the value given.
    sqlx::query("UPDATE list_options SET title = 'C', last_updated = '2001-02-03 04:05:06' WHERE list_id = $1")
        .bind(&list)
        .execute(&mut *tx)
        .await
        .expect("update both");
    let kept: bool = sqlx::query_scalar(
        "SELECT last_updated = '2001-02-03 04:05:06' FROM list_options WHERE list_id = $1",
    )
    .bind(&list)
    .fetch_one(&mut *tx)
    .await
    .expect("read");
    assert!(kept, "an explicit value is kept");

    // An update that changes nothing leaves it alone.
    sqlx::query("UPDATE list_options SET title = 'C' WHERE list_id = $1")
        .bind(&list)
        .execute(&mut *tx)
        .await
        .expect("no-op update");
    let unchanged: bool = sqlx::query_scalar(
        "SELECT last_updated = '2001-02-03 04:05:06' FROM list_options WHERE list_id = $1",
    )
    .bind(&list)
    .fetch_one(&mut *tx)
    .await
    .expect("read");
    assert!(unchanged, "a no-op update leaves last_updated");
    tx.rollback().await.expect("rollback");
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn the_uuid_index_is_unique_and_allows_many_nulls() {
    let pool = migrated().await;
    let mut tx = pool.begin().await.expect("begin");
    let id = uuid::Uuid::new_v4();
    for pid in [910_000_001_i64, 910_000_002] {
        sqlx::query("INSERT INTO patient_data (pid) VALUES ($1)")
            .bind(pid)
            .execute(&mut *tx)
            .await
            .expect("two rows without a uuid");
    }
    sqlx::query("INSERT INTO patient_data (pid, uuid) VALUES (910000003, $1)")
        .bind(id)
        .execute(&mut *tx)
        .await
        .expect("first uuid");
    let duplicate = sqlx::query("INSERT INTO patient_data (pid, uuid) VALUES (910000004, $1)")
        .bind(id)
        .execute(&mut *tx)
        .await;
    assert!(
        duplicate.is_err(),
        "a second row with the same uuid is refused"
    );
    tx.rollback().await.ok();
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn the_second_batch_exists() {
    let pool = migrated().await;
    for table in [
        "form_encounter",
        "forms",
        "lists",
        "layout_options",
        "uuid_mapping",
        "globals",
        "log",
        "api_log",
    ] {
        let found: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name = $1",
        )
        .bind(table)
        .fetch_one(&pool)
        .await
        .expect("query");
        assert_eq!(found, 1, "{table}");
    }
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn the_third_batch_exists_with_the_document_categories() {
    let pool = migrated().await;
    for table in [
        "billing",
        "categories",
        "categories_seq",
        "categories_to_documents",
        "documents",
        "form_vitals",
        "form_soap",
        "form_ros",
        "form_reviewofs",
        "form_dictation",
        "form_misc_billing_options",
        "form_clinical_notes",
        "immunizations",
        "prescriptions",
    ] {
        let found: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name = $1",
        )
        .bind(table)
        .fetch_one(&pool)
        .await
        .expect("query");
        assert_eq!(found, 1, "{table}");
    }
    // OpenEMR's document category tree: a nested set under "Categories",
    // and the ADOdb sequence at its highest id.
    let (count, max): (i64, i32) = sqlx::query_as("SELECT count(*), max(id) FROM categories")
        .fetch_one(&pool)
        .await
        .expect("categories");
    let seq: i32 = sqlx::query_scalar("SELECT id FROM categories_seq")
        .fetch_one(&pool)
        .await
        .expect("seq");
    assert_eq!(seq, max);
    let root: (String, i32, i32) =
        sqlx::query_as("SELECT name, lft, rght FROM categories WHERE parent = 0")
            .fetch_one(&pool)
            .await
            .expect("root");
    assert_eq!(
        root,
        (
            "Categories".to_owned(),
            0,
            i32::try_from(count * 2 - 1).expect("rght")
        )
    );
    let lab: String =
        sqlx::query_scalar("SELECT aco_spec FROM categories WHERE name = 'Lab Report'")
            .fetch_one(&pool)
            .await
            .expect("lab");
    assert_eq!(lab, "patients|docs");
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn the_fourth_batch_exists_with_its_seed_rows() {
    let pool = migrated().await;
    for table in [
        "codes",
        "employer_data",
        "history_data",
        "icd10_dx_order_code",
        "icd10_pcs_order_code",
        "icd10_gem_pcs_9_10",
        "icd10_gem_pcs_10_9",
        "icd10_gem_dx_9_10",
        "icd10_gem_dx_10_9",
        "icd10_reimbr_dx_9_10",
        "icd10_reimbr_pcs_9_10",
        "insurance_companies",
        "insurance_data",
        "insurance_numbers",
        "insurance_type_codes",
        "form_history_sdoh_health_concerns",
        "pnotes",
        "transactions",
        "form_care_plan",
        "form_functional_cognitive_status",
        "form_observation_sequence",
        "form_observation",
        "form_clinical_instructions",
        "form_eye_mag_dispense",
        "form_eye_mag_prefs",
        "form_eye_mag_orders",
        "form_eye_mag_impplan",
        "form_eye_mag_wearing",
        "form_taskman",
        "codes_history",
        "form_groups_encounter",
        "form_group_attendance",
        "form_eye_base",
        "form_eye_hpi",
        "form_eye_ros",
        "form_eye_vitals",
        "form_eye_acuity",
        "form_eye_refraction",
        "form_eye_biometrics",
        "form_eye_external",
        "form_eye_antseg",
        "form_eye_postseg",
        "form_eye_neuro",
        "form_eye_locking",
        "form_vital_details",
        "form_vitals_calculation",
        "form_vitals_calculation_components",
        "form_vitals_calculation_form_vitals",
        "form_questionnaire_assessments",
        "form_history_sdoh",
    ] {
        let found: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name = $1",
        )
        .bind(table)
        .fetch_one(&pool)
        .await
        .expect("query");
        assert_eq!(found, 1, "{table}");
    }
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM codes), (SELECT count(*) FROM insurance_type_codes)",
    )
    .fetch_one(&pool)
    .await
    .expect("counts");
    assert_eq!(counts, (15, 26));
    // A code added after seeding gets an identity id of its own.
    let mut tx = pool.begin().await.expect("begin");
    let id: i32 = sqlx::query_scalar(
        "INSERT INTO codes (code_text, code, code_type) VALUES ('sc2 test', 'SC2', 1) RETURNING id",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("insert");
    let taken: i64 = sqlx::query_scalar("SELECT count(*) FROM codes WHERE id = $1")
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .expect("taken");
    assert_eq!(taken, 1);
    tx.rollback().await.ok();
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn the_fifth_batch_exists_with_its_seed_rows() {
    let pool = migrated().await;
    for table in [
        "addresses",
        "amendments",
        "amendments_history",
        "claims",
        "clinical_plans",
        "clinical_plans_rules",
        "clinical_rules",
        "clinical_rules_log",
        "drug_inventory",
        "drug_sales",
        "drug_templates",
        "drugs",
        "fee_schedule",
        "fee_sheet_options",
        "issue_encounter",
        "issue_types",
        "onsite_documents",
        "onsite_mail",
        "onsite_messages",
        "onsite_online",
        "onsite_portal_activity",
        "onsite_signatures",
        "openemr_postcalendar_categories",
        "openemr_postcalendar_events",
        "patient_access_onsite",
        "patient_history",
        "patient_portal_menu",
        "patient_reminders",
        "patient_review_event",
        "patient_review_request",
        "patient_review_secret",
        "patient_tracker",
        "patient_tracker_element",
        "payments",
        "pharmacies",
        "phone_numbers",
        "prices",
        "rule_action",
        "rule_action_item",
        "rule_filter",
        "rule_patient_data",
        "rule_reminder",
        "rule_target",
        "x12_partners",
        "procedure_providers",
        "procedure_type",
        "procedure_questions",
        "procedure_order",
        "procedure_order_code",
        "procedure_answers",
        "procedure_report",
        "procedure_result",
        "procedure_specimen",
        "procedure_order_relationships",
        "patient_birthday_alert",
        "x12_remote_tracker",
        "x12_remote_received",
        "patient_settings",
        "clinical_notes_documents",
        "clinical_notes_procedure_results",
        "patient_treatment_intervention_preferences",
        "patient_care_experience_preferences",
    ] {
        let found: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name = $1",
        )
        .bind(table)
        .fetch_one(&pool)
        .await
        .expect("query");
        assert_eq!(found, 1, "{table}");
    }
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM clinical_rules), (SELECT count(*) FROM rule_filter),
                (SELECT count(*) FROM openemr_postcalendar_categories)",
    )
    .fetch_one(&pool)
    .await
    .expect("counts");
    assert_eq!(counts, (80, 288, 16));
    // The seeded calendar categories carry their ids; a new one gets the
    // next id, because the identity sequence was moved past them.
    let mut tx = pool.begin().await.expect("begin");
    let max: i64 = sqlx::query_scalar("SELECT max(pc_catid) FROM openemr_postcalendar_categories")
        .fetch_one(&mut *tx)
        .await
        .expect("max");
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO openemr_postcalendar_categories (pc_catname, pc_cattype) VALUES ('sc2 test', 0) RETURNING pc_catid",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("insert");
    assert!(id > max, "{id} after {max}");
    tx.rollback().await.ok();
}

/// The tables of the last batch (`20261206001900`, `20261206002200`).
const LAST_BATCH: &[&str] = &[
    "erx_ttl_touch",
    "amc_misc_data",
    "audit_master",
    "audit_details",
    "background_services",
    "batchcom",
    "contact",
    "contact_address",
    "contact_telecom",
    "person",
    "contact_relation",
    "person_patient_link",
    "syndromic_surveillance",
    "dated_reminders",
    "dated_reminders_link",
    "direct_message_log",
    "documents_legal_detail",
    "documents_legal_master",
    "documents_legal_categories",
    "edi_sequences",
    "eligibility_verification",
    "enc_category_map",
    "erx_rx_log",
    "erx_narcotics",
    "standardized_tables_track",
    "facility_user_ids",
    "icd9_dx_code",
    "icd9_sg_code",
    "icd9_dx_long_code",
    "icd9_sg_long_code",
    "lang_constants",
    "lang_definitions",
    "lang_languages",
    "lang_custom",
    "layout_group_properties",
    "lists_medication",
    "lists_touch",
    "modules",
    "module_acl_group_settings",
    "module_acl_sections",
    "module_acl_user_settings",
    "module_configuration",
    "modules_hooks_settings",
    "modules_settings",
    "notes",
    "onotes",
    "openemr_module_vars",
    "openemr_modules",
    "payment_gateway_details",
    "pro_assessments",
    "referral_notice",
    "registry",
    "report_itemized",
    "report_results",
    "sequences",
    "payment_processing_audit",
    "supported_external_dataloads",
    "user_settings",
    "verify_email",
    "voids",
    "automatic_notification",
    "notification_log",
    "notification_settings",
    "chart_tracker",
    "ar_session",
    "ar_activity",
    "users_facility",
    "users_taxonomy",
    "lbf_data",
    "lbt_data",
    "gprelations",
    "code_types",
    "extended_log",
    "version",
    "customlists",
    "template_users",
    "product_warehouse",
    "misc_address_book",
    "esign_signatures",
    "shared_attributes",
    "ccda_components",
    "ccda_sections",
    "ccda_field_mapping",
    "ccda",
    "ccda_table_mapping",
    "external_procedures",
    "external_encounters",
    "valueset",
    "immunization_observation",
    "calendar_external",
    "product_registration",
    "therapy_groups",
    "therapy_groups_participants",
    "therapy_groups_participant_attendance",
    "therapy_groups_counselors",
    "medex_icons",
    "medex_outgoing",
    "medex_prefs",
    "medex_recalls",
    "benefit_eligibility",
    "oauth_clients",
    "oauth_trusted_user",
    "oauth_auth_code_revocations",
    "era_auto_post_check",
    "era_auto_post_claim",
    "export_job",
    "jwt_grant_history",
    "document_templates",
    "document_template_profiles",
    "valueset_oid",
    "questionnaire_repository",
    "questionnaire_response",
    "task",
    "task_input",
    "task_output",
    "content_assignments",
    "onetime_auth",
    "recent_patients",
    "dsi_source_attributes",
    "track_events",
    "care_teams",
    "care_team_member",
    "preference_value_sets",
    "migrations",
];

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn every_table_of_database_sql_exists_and_the_version_row_names_schema_589() {
    let pool = migrated().await;
    for table in LAST_BATCH {
        let found: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM information_schema.tables WHERE table_schema = 'public' AND table_name = $1",
        )
        .bind(table)
        .fetch_one(&pool)
        .await
        .expect("query");
        assert_eq!(found, 1, "{table}");
    }
    // OpenEMR reads its schema and ACL versions from this one row (W0.9,
    // SC2.22).
    let version: (i64, i32, i32, i32, String, i32, i32) = sqlx::query_as(
        "SELECT count(*) OVER (), v_major, v_minor, v_patch, v_tag, v_database, v_acl FROM version",
    )
    .fetch_one(&pool)
    .await
    .expect("version");
    assert_eq!(version, (1, 8, 6, 0, "-dev".to_owned(), 589, 15));
    let counts: (i64, i64) =
        sqlx::query_as("SELECT (SELECT count(*) FROM code_types), (SELECT count(*) FROM registry)")
            .fetch_one(&pool)
            .await
            .expect("counts");
    assert_eq!(counts, (18, 18));
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn an_enum_column_refuses_a_value_outside_its_list() {
    let pool = migrated().await;
    let mut tx = pool.begin().await.expect("begin");
    sqlx::query("INSERT INTO lists (type, title, erx_source) VALUES ('medication', 'sc2', '1')")
        .execute(&mut *tx)
        .await
        .expect("a listed value is accepted");
    let refused = sqlx::query(
        "INSERT INTO lists (type, title, erx_source) VALUES ('medication', 'sc2', '2')",
    )
    .execute(&mut *tx)
    .await;
    assert!(refused.is_err(), "'2' is not in enum('0','1') (SC2.6)");
    tx.rollback().await.ok();
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn every_on_update_column_has_its_trigger() {
    let pool = migrated().await;
    let triggers: Vec<String> =
        sqlx::query_scalar("SELECT tgname::text FROM pg_trigger WHERE NOT tgisinternal ORDER BY 1")
            .fetch_all(&pool)
            .await
            .expect("query");
    for expected in [
        "care_team_member__on_update",
        "care_teams__on_update",
        "ccda__on_update",
        "ccda_table_mapping__on_update",
        "contact_address__on_update",
        "contact_relation__on_update",
        "contact_telecom__on_update",
        "content_assignments__on_update",
        "documents_legal_detail__on_update",
        "drug_sales__on_update",
        "drugs__on_update",
        "dsi_source_attributes__on_update",
        "facility__on_update",
        "facility_user_ids__on_update",
        "form_clinical_instructions__on_update",
        "form_clinical_notes__on_update",
        "form_encounter__on_update",
        "form_eye_locking__on_update",
        "form_history_sdoh__on_update",
        "form_vitals__on_update",
        "insurance_companies__on_update",
        "issue_encounter__on_update",
        "list_options__on_update",
        "lists__on_update",
        "medex_recalls__on_update",
        "openemr_postcalendar_categories__on_update",
        "patient_data__on_update",
        "person__on_update",
        "procedure_providers__on_update",
        "procedure_specimen__on_update",
        "task__on_update",
        "users__on_update",
        "users_secure__on_update",
    ] {
        assert!(
            triggers.iter().any(|t| t == expected),
            "{expected} in {triggers:?}"
        );
    }
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn the_seed_rows_are_present() {
    let pool = migrated().await;
    let version: String =
        sqlx::query_scalar("SELECT value FROM gacl_phpgacl WHERE name = 'version'")
            .fetch_one(&pool)
            .await
            .expect("query");
    assert_eq!(version, "3.3.7", "SC2.18");
    let sections: i64 = sqlx::query_scalar("SELECT count(*) FROM gacl_acl_sections")
        .fetch_one(&pool)
        .await
        .expect("query");
    assert_eq!(sections, 2);
    let lists: i64 =
        sqlx::query_scalar("SELECT count(*) FROM list_options WHERE list_id = 'lists'")
            .fetch_one(&pool)
            .await
            .expect("query");
    assert!(lists > 100, "the list of lists is seeded ({lists})");
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn a_new_row_after_seeding_gets_an_unused_id() {
    let pool = migrated().await;
    let mut tx = pool.begin().await.expect("begin");
    let seeded_max: Option<i64> = sqlx::query_scalar("SELECT max(id)::int8 FROM facility")
        .fetch_one(&mut *tx)
        .await
        .expect("query");
    assert!(
        seeded_max.is_some(),
        "database.sql seeds a facility with an explicit id"
    );
    let new_id: i64 =
        sqlx::query_scalar("INSERT INTO facility (name) VALUES ('SC2.20') RETURNING id::int8")
            .fetch_one(&mut *tx)
            .await
            .expect("insert");
    assert!(
        new_id > seeded_max.unwrap_or(0),
        "SC2.20: {new_id} after {seeded_max:?}"
    );
    tx.rollback().await.ok();
}
