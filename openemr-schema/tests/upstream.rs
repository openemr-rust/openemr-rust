//! The generator against OpenEMR's real `database.sql` (`SC2.1`, `SC2.2`).

const SOURCE: &str = include_str!("../upstream/database.sql");
const INSTALLER: &str = include_str!("../upstream/Installer.class.php");

/// Every generated migration, with the tables it was generated from. The
/// generator writes them in source order whatever the order here.
const MIGRATIONS: [(&str, &str, &[&str]); 14] = [
    (
        "20261205000100_core_tables.sql",
        include_str!("../../openemr-db/migrations/20261205000100_core_tables.sql"),
        &[
            "patient_data",
            "users",
            "users_secure",
            "facility",
            "uuid_registry",
            "list_options",
        ],
    ),
    (
        "20261205000200_encounters_lists_logs.sql",
        include_str!("../../openemr-db/migrations/20261205000200_encounters_lists_logs.sql"),
        &[
            "form_encounter",
            "forms",
            "lists",
            "layout_options",
            "uuid_mapping",
            "globals",
            "log",
            "api_log",
        ],
    ),
    (
        "20261205000300_access_control.sql",
        include_str!("../../openemr-db/migrations/20261205000300_access_control.sql"),
        &[
            "gacl_acl",
            "gacl_acl_sections",
            "gacl_acl_seq",
            "gacl_aco",
            "gacl_aco_map",
            "gacl_aco_sections",
            "gacl_aco_sections_seq",
            "gacl_aco_seq",
            "gacl_aro",
            "gacl_aro_groups",
            "gacl_aro_groups_id_seq",
            "gacl_aro_groups_map",
            "gacl_aro_map",
            "gacl_aro_sections",
            "gacl_aro_sections_seq",
            "gacl_aro_seq",
            "gacl_axo",
            "gacl_axo_groups",
            "gacl_axo_groups_map",
            "gacl_axo_map",
            "gacl_axo_sections",
            "gacl_groups_aro_map",
            "gacl_groups_axo_map",
            "gacl_phpgacl",
        ],
    ),
    (
        "20261205000600_login_tables.sql",
        include_str!("../../openemr-db/migrations/20261205000600_login_tables.sql"),
        &["groups", "ip_tracking"],
    ),
    (
        "20261205000700_audit_checksums.sql",
        include_str!("../../openemr-db/migrations/20261205000700_audit_checksums.sql"),
        &["log_comment_encrypt"],
    ),
    (
        "20261205000900_email_queue.sql",
        include_str!("../../openemr-db/migrations/20261205000900_email_queue.sql"),
        &["email_queue"],
    ),
    (
        "20261205001000_api_tokens.sql",
        include_str!("../../openemr-db/migrations/20261205001000_api_tokens.sql"),
        &["api_token", "api_refresh_token"],
    ),
    (
        "20261205001100_site_keys_mfa.sql",
        include_str!("../../openemr-db/migrations/20261205001100_site_keys_mfa.sql"),
        &["keys", "login_mfa_registrations"],
    ),
    (
        "20261205001200_session_tracker.sql",
        include_str!("../../openemr-db/migrations/20261205001200_session_tracker.sql"),
        &["session_tracker"],
    ),
    (
        "20261206001300_documents_billing_forms.sql",
        include_str!("../../openemr-db/migrations/20261206001300_documents_billing_forms.sql"),
        &[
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
        ],
    ),
    (
        "20261206001500_codes_insurance_history_forms.sql",
        include_str!(
            "../../openemr-db/migrations/20261206001500_codes_insurance_history_forms.sql"
        ),
        &[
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
        ],
    ),
    (
        "20261206001700_scheduling_procedures_rules_portal.sql",
        include_str!(
            "../../openemr-db/migrations/20261206001700_scheduling_procedures_rules_portal.sql"
        ),
        &[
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
        ],
    ),
    (
        "20261206001900_remaining_tables.sql",
        include_str!("../../openemr-db/migrations/20261206001900_remaining_tables.sql"),
        &[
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
        ],
    ),
    (
        "20261206002200_erx_ttl_touch.sql",
        include_str!("../../openemr-db/migrations/20261206002200_erx_ttl_touch.sql"),
        &["erx_ttl_touch"],
    ),
];

/// Every generated rows migration, with the tables whose rows it holds
/// (`SC2.18`).
const ROW_MIGRATIONS: [(&str, &str, &[&str]); 5] = [
    (
        "20261205000400_seed_rows.sql",
        include_str!("../../openemr-db/migrations/20261205000400_seed_rows.sql"),
        &[
            "patient_data",
            "users",
            "users_secure",
            "facility",
            "uuid_registry",
            "list_options",
            "form_encounter",
            "forms",
            "lists",
            "layout_options",
            "uuid_mapping",
            "globals",
            "log",
            "api_log",
            "gacl_acl",
            "gacl_acl_sections",
            "gacl_acl_seq",
            "gacl_aco",
            "gacl_aco_map",
            "gacl_aco_sections",
            "gacl_aco_sections_seq",
            "gacl_aco_seq",
            "gacl_aro",
            "gacl_aro_groups",
            "gacl_aro_groups_id_seq",
            "gacl_aro_groups_map",
            "gacl_aro_map",
            "gacl_aro_sections",
            "gacl_aro_sections_seq",
            "gacl_aro_seq",
            "gacl_axo",
            "gacl_axo_groups",
            "gacl_axo_groups_map",
            "gacl_axo_map",
            "gacl_axo_sections",
            "gacl_groups_aro_map",
            "gacl_groups_axo_map",
            "gacl_phpgacl",
        ],
    ),
    (
        "20261206001400_documents_billing_forms_rows.sql",
        include_str!("../../openemr-db/migrations/20261206001400_documents_billing_forms_rows.sql"),
        &[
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
        ],
    ),
    (
        "20261206001600_codes_insurance_history_forms_rows.sql",
        include_str!(
            "../../openemr-db/migrations/20261206001600_codes_insurance_history_forms_rows.sql"
        ),
        &[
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
        ],
    ),
    (
        "20261206001800_scheduling_procedures_rules_portal_rows.sql",
        include_str!(
            "../../openemr-db/migrations/20261206001800_scheduling_procedures_rules_portal_rows.sql"
        ),
        &[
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
        ],
    ),
    (
        "20261206002000_remaining_tables_rows.sql",
        include_str!("../../openemr-db/migrations/20261206002000_remaining_tables_rows.sql"),
        &[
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
        ],
    ),
];

#[test]
fn every_insert_in_database_sql_translates() {
    let inserts = openemr_schema::parse_inserts(SOURCE).expect("parse");
    assert_eq!(
        inserts.len(),
        5949,
        "OpenEMR 8.6.0 has 5,949 INSERT statements"
    );
    let tables = openemr_schema::parse_tables(SOURCE).expect("parse");
    openemr_schema::rows_to_postgresql(&tables, &inserts).expect("every row maps (SC2.18)");
}

#[test]
fn every_rows_migration_is_the_generators_output() {
    for (file, committed, tables) in ROW_MIGRATIONS {
        let generated = openemr_schema::generate_rows(SOURCE, tables).expect("generate");
        assert!(
            committed == generated,
            "{file} differs from the generator's output; regenerate it with\n  cargo run -p openemr-schema -- --rows openemr-schema/upstream/database.sql {} > openemr-db/migrations/{file}",
            tables.join(" ")
        );
    }
}

#[test]
fn rows_are_seeded_only_for_migrated_tables() {
    let migrated: Vec<&str> = MIGRATIONS
        .iter()
        .flat_map(|(_, _, t)| t.iter().copied())
        .collect();
    for (file, _, tables) in ROW_MIGRATIONS {
        for table in tables {
            assert!(
                migrated.contains(table),
                "{file} seeds {table}, which no migration creates"
            );
        }
    }
}

#[test]
fn every_table_in_database_sql_translates() {
    let tables = openemr_schema::parse_tables(SOURCE).expect("parse");
    assert_eq!(
        tables.len(),
        297,
        "OpenEMR 8.6.0 creates 297 tables (audit W-05)"
    );
    openemr_schema::to_postgresql(&tables).expect("every table maps (SC2.2)");
}

#[test]
fn every_migration_is_the_generators_output() {
    for (file, committed, tables) in MIGRATIONS {
        let generated = openemr_schema::generate(SOURCE, tables).expect("generate");
        assert!(
            committed == generated,
            "{file} differs from the generator's output; regenerate it with\n  cargo run -p openemr-schema -- openemr-schema/upstream/database.sql {} > openemr-db/migrations/{file}",
            tables.join(" ")
        );
    }
}

#[test]
fn every_table_in_database_sql_is_migrated() {
    let tables = openemr_schema::parse_tables(SOURCE).expect("parse");
    let migrated: Vec<&str> = MIGRATIONS
        .iter()
        .flat_map(|(_, _, tables)| tables.iter().copied())
        .collect();
    let missing: Vec<&str> = tables
        .iter()
        .map(|t| t.name.as_str())
        .filter(|name| !migrated.contains(name))
        .collect();
    assert_eq!(missing, Vec::<&str>::new(), "tables with no migration");
}

#[test]
fn no_table_is_migrated_twice() {
    let mut seen: Vec<&str> = Vec::new();
    for (file, _, tables) in MIGRATIONS {
        for table in tables {
            assert!(
                !seen.contains(table),
                "{table} is in {file} and an earlier migration"
            );
            seen.push(table);
        }
    }
}

#[test]
fn the_default_acl_migration_is_the_generators_output() {
    let generated = openemr_schema::default_acl(SOURCE, INSTALLER).expect("generate (AC4.8)");
    let committed = include_str!("../../openemr-db/migrations/20261205000500_default_acl.sql");
    assert!(
        committed == generated,
        "20261205000500_default_acl.sql differs from the generator's output; regenerate it with\n  cargo run -p openemr-schema -- --acl openemr-schema/upstream/database.sql openemr-schema/upstream/Installer.class.php > openemr-db/migrations/20261205000500_default_acl.sql"
    );
}

#[test]
fn the_defaults_have_openemrs_counts() {
    let sql = openemr_schema::default_acl(SOURCE, INSTALLER).expect("generate");
    let rows = |table: &str| {
        let start = sql.find(&format!("INSERT INTO \"{table}\"")).expect(table);
        let end = start + sql[start..].find(';').expect("end");
        sql[start..end].matches("\n    (").count()
    };
    assert_eq!(rows("gacl_aco_sections"), 13);
    assert_eq!(rows("gacl_aco"), 66);
    assert_eq!(rows("gacl_aro_groups"), 7);
    assert_eq!(rows("gacl_acl"), 18);
    assert_eq!(rows("gacl_aro_sections"), 1);
}

/// The tables of `sql` with their columns, lower case, in the order they are
/// written. Read from the lines, not with the parser under test.
fn tables_in_order(sql: &str) -> Vec<(String, Vec<String>)> {
    const NOT_COLUMNS: [&str; 12] = [
        "PRIMARY",
        "KEY",
        "UNIQUE",
        "INDEX",
        "FULLTEXT",
        "CONSTRAINT",
        "FOREIGN",
        "CHECK",
        // The rest of a column, on a line of its own, and the next statement.
        "ON",
        "COMMENT",
        "DROP",
        ")",
    ];
    let mut tables: Vec<(String, Vec<String>)> = Vec::new();
    let mut inside = false;
    for line in sql.lines() {
        // Some tables are written with the comma first.
        let line = line.trim().trim_start_matches(',').trim_start();
        // Some lines have two spaces between the words.
        let words = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(rest) = words.strip_prefix("CREATE TABLE ") {
            let name = rest.trim_start_matches("IF NOT EXISTS ");
            let name = name.split([' ', '(']).next().unwrap_or_default();
            tables.push((name.trim_matches(['`', '"']).to_lowercase(), Vec::new()));
            inside = true;
        } else if inside {
            let word = words.split([' ', '(']).next().unwrap_or_default();
            let ends = line.starts_with(')');
            let skipped = word.is_empty()
                || line.starts_with("--")
                || NOT_COLUMNS.contains(&word.to_uppercase().as_str());
            if !ends && !skipped {
                // The type can follow the closing quote without a space.
                let name = word.trim_start_matches(['`', '"']);
                let name = name.split(['`', '"', ',']).next().unwrap_or_default();
                tables
                    .last_mut()
                    .expect("a table")
                    .1
                    .push(name.to_lowercase());
            }
            inside = !ends;
        }
    }
    tables
}

/// SC2.3, on the migrations themselves: the tables, and the columns of each.
#[test]
fn tables_and_columns_keep_the_order_of_the_source() {
    // `form_taskman` has lines with two columns.
    let source = tables_in_order(&SOURCE.replace("NULL, `", "NULL,\n`"));
    assert_eq!(source.len(), 297);
    for (name, sql, _) in MIGRATIONS {
        let made = tables_in_order(sql);
        let expected: Vec<_> = source
            .iter()
            .filter(|(table, _)| made.iter().any(|(m, _)| m == table))
            .cloned()
            .collect();
        assert!(!made.is_empty(), "{name}");
        assert_eq!(made.len(), expected.len(), "{name}");
        for (made, expected) in made.iter().zip(&expected) {
            assert_eq!(made, expected, "{name}");
        }
    }
}
