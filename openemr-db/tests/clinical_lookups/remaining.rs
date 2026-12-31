//! Remaining SQL collation and exact-comparison regressions (`W-04`).

use super::fixture;
use openemr_db::{
    appointments, background, documents, fhir_devices, fhir_organizations, fhir_referrals,
    insurance_policies, notes, oauth_clients, patient_search,
};
use uuid::uuid;

/// `AP6.92`, `AP6.95`. Category paths ignore case and accents; the
/// active `files_white_list` matches its list id under `openemr_ci`.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn documents_category_and_white_list_compare_under_openemr_ci() {
    let mut tx = fixture(
        r"
        CREATE TEMP TABLE list_options (LIKE public.list_options INCLUDING ALL) ON COMMIT DROP;
        INSERT INTO categories (id, name, parent, lft, rght, aco_spec) VALUES
          (99600, 'Synthetic Lab Réport', 1, 99600, 99601, '');
        INSERT INTO list_options (list_id, option_id, title, seq, activity) VALUES
          ('FÍLES_WHITE_LIST', 'image/png', 'PNG', 1, 1),
          ('files_white_list', 'text/plain', 'Inactive text', 2, 0),
          ('other_list', 'application/pdf', 'Other list', 1, 1);
        ",
    )
    .await;
    let found = documents::category(&mut tx, "syntheticlabreport")
        .await
        .unwrap();
    assert_eq!(
        found,
        Some(documents::Category {
            id: 99600,
            parent: 1
        })
    );
    assert_eq!(
        documents::category(&mut tx, "missingcategory")
            .await
            .unwrap(),
        None
    );
    let allowed = documents::white_list(&mut tx).await.unwrap();
    assert_eq!(allowed, vec!["image/png".to_owned()]);
    tx.rollback().await.unwrap();
}

/// `FH7.78`, `FH7.114`, `FH7.126`, `AP6.115`, `AP6.117`. Devices, address
/// book organizations, referrals and transaction fields use `openemr_ci`,
/// while a referral task's `status_reason` remains byte-exact.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn devices_organizations_referrals_and_transactions_compare_under_openemr_ci() {
    let patient = uuid!("00000000-0000-4000-8000-000000099610");
    let device = uuid!("00000000-0000-4000-8000-000000099611");
    let org = uuid!("00000000-0000-4000-8000-000000099612");
    let requester = uuid!("00000000-0000-4000-8000-000000099613");
    let referral = uuid!("00000000-0000-4000-8000-000000099614");
    let mut tx = fixture(
        r"
        INSERT INTO patient_data (id, pid, uuid) VALUES
          (99610, 99610, '00000000-0000-4000-8000-000000099610');
        INSERT INTO lists (id, pid, uuid, type, title, activity) VALUES
          (99611, 99610, '00000000-0000-4000-8000-000000099611', 'MÉDICAL_DEVICE', 'Synthetic implant', 1);
        INSERT INTO users (id, uuid, username, fname, lname, organization, npi, abook_type, active) VALUES
          (99612, '00000000-0000-4000-8000-000000099612', '', '', '', 'Synthetic External Org', '', 'ÉXTERNAL_ORG', 1),
          (99613, '00000000-0000-4000-8000-000000099613', '', 'Ref', 'Doc', '', '1234567893', 'SPÉ', 1);
        INSERT INTO transactions (id, uuid, pid, date, title, groupname, authorized) VALUES
          (99614, '00000000-0000-4000-8000-000000099614', 99610, '2026-01-02 10:00:00', 'LBTREF', 'Default', 1);
        INSERT INTO lbt_data (form_id, field_id, field_value) VALUES
          (99614, 'BÓDY', 'Synthetic referral body'),
          (99614, 'REFER_DATE', '2026-01-02'),
          (99614, 'REFER_FROM', '99613'),
          (99614, 'REFER_TO', '99612');
        INSERT INTO task (id, uuid, patient_id, status, status_reason, intent, code,
                          focus_type, focus_uuid, owner_type, owner_uuid, last_modified) VALUES
          (99615, '00000000-0000-4000-8000-000000099615', 99610, 'COMPLETED', '', 'order', 'FÚLFILL',
           'SERVICEREQUEST', '00000000-0000-4000-8000-000000099614', 'Organization',
           '00000000-0000-4000-8000-000000099612', '2026-01-03 10:00:00'),
          (99616, '00000000-0000-4000-8000-000000099616', 99610, 'CANCELLED',
           'The referral was sent to another recipient.', 'order', 'fulfill',
           'ServiceRequest', '00000000-0000-4000-8000-000000099614', 'Organization',
           '00000000-0000-4000-8000-000000099612', '2026-01-04 10:00:00');
        ",
    )
    .await;

    let devices = fhir_devices::search(&mut tx, &[vec![device]], &[vec![patient]])
        .await
        .unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0]["title"], "Synthetic implant");

    let orgs = fhir_organizations::search(
        &mut tx,
        fhir_organizations::Source::AddressBook,
        &[vec![org]],
    )
    .await
    .unwrap();
    assert_eq!(orgs.len(), 1);
    assert_eq!(orgs[0]["name"], "Synthetic External Org");

    let referrals = fhir_referrals::search(&mut tx, &[vec![referral]], &[vec![patient]], None)
        .await
        .unwrap();
    assert_eq!(referrals.len(), 1);
    assert_eq!(referrals[0]["body"], "Synthetic referral body");
    assert_eq!(referrals[0]["requester_uuid"], requester.to_string());
    assert_eq!(referrals[0]["requester_kind"], "Practitioner");
    assert_eq!(referrals[0]["performer_uuid"], org.to_string());
    assert_eq!(referrals[0]["performer_kind"], "Organization");
    // Task 99616 was set aside by OpenEMR (exact reason), so task 99615 wins.
    assert_eq!(referrals[0]["task_status"], "COMPLETED");

    // A recipient's own reason differing in case is NOT set aside (`CAST AS BINARY`).
    sqlx::query(
        "UPDATE task SET status_reason = 'the referral was sent to another recipient.' WHERE id = 99616",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    let referrals = fhir_referrals::search(&mut tx, &[vec![referral]], &[vec![patient]], None)
        .await
        .unwrap();
    assert_eq!(referrals[0]["task_status"], "CANCELLED");

    // Transaction read and update match `field_id` under `openemr_ci`.
    let rows = notes::transactions(&mut tx, notes::Of::Patient(99610))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["body"], "Synthetic referral body");
    notes::change(&mut tx, 99614, &[("body", "Updated synthetic body".into())])
        .await
        .unwrap();
    let rows = notes::transactions(&mut tx, notes::Of::Form(99614))
        .await
        .unwrap();
    assert_eq!(rows[0]["body"], "Updated synthetic body");
    tx.rollback().await.unwrap();
}

/// `AP6.107`, `AP6.119`, `AP6.131`, `AC4.171`, `AC4.179`. Insurance swap,
/// background service lookup, visit categories, SMART patient search and
/// DSI attributes all compare under `openemr_ci`.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn swap_background_categories_patient_search_and_dsi_compare_under_openemr_ci() {
    let policy = uuid!("00000000-0000-4000-8000-000000099620");
    let mut tx = fixture(
        r"
        CREATE TEMP TABLE list_options (LIKE public.list_options INCLUDING ALL) ON COMMIT DROP;
        INSERT INTO patient_data (id, pid, uuid, fname, lname) VALUES
          (99620, 99620, '00000000-0000-4000-8000-000000099621', 'José', 'García99620');
        INSERT INTO insurance_data (id, pid, uuid, type, date) VALUES
          (99620, 99620, '00000000-0000-4000-8000-000000099620', 'primary', '2026-01-01');
        INSERT INTO background_services (name, title, active, running, next_run, execute_interval, function, require_once, sort_order) VALUES
          ('Sýn_Bg_99620', 'Synthetic Service', 1, 0, '2020-01-01 00:00:00', 5, 'syn', '', 1);
        INSERT INTO openemr_postcalendar_categories (pc_catid, pc_constant_id, pc_catname, pc_cattype, pc_active, pc_seq, aco_spec) VALUES
          (99620, 'NO_SHÓW', 'Synthetic No Show', 0, 1, 1, ''),
          (99621, 'SYN_VISIT_99621', 'Synthetic Visit', 0, 1, 2, '');
        INSERT INTO list_options (list_id, option_id, title, seq, activity) VALUES
          ('DSI_ÉVIDENCE_SOURCE_ATTRIBUTES', 'Sýn_Attr', 'Synthetic Attribute', 1, 1);
        ",
    )
    .await;

    let latest = insurance_policies::latest(&mut tx, 99620, "PRÍMARY")
        .await
        .unwrap();
    assert_eq!(latest, Some((Some(policy), Some("2026-01-01".to_owned()))));

    let services = background::services(&mut tx, Some("syn_bg_99620"))
        .await
        .unwrap();
    assert_eq!(services.len(), 1);
    assert_eq!(services[0].name, "Sýn_Bg_99620");

    let cats = appointments::visit_categories(&mut tx, "admin")
        .await
        .unwrap();
    assert!(cats.iter().any(|c| c["pc_catid"] == 99621));
    assert!(!cats.iter().any(|c| c["pc_catid"] == 99620));

    let found = patient_search::search(&mut tx, Some("jose"), None, Some("garcia99620"), 10)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].fname.as_deref(), Some("José"));

    oauth_clients::insert_dsi_attributes(
        &mut tx,
        "syn-dsi-99620",
        1,
        &[("Sýn_Attr".to_owned(), "Synthetic value".to_owned())],
    )
    .await
    .unwrap();
    let dsi = oauth_clients::dsi_attributes(&mut tx, "syn-dsi-99620", 1)
        .await
        .unwrap();
    assert_eq!(
        dsi,
        vec![("Sýn_Attr".to_owned(), "Synthetic value".to_owned())]
    );
    tx.rollback().await.unwrap();
}
