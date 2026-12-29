//! Imported directory records and contact links (W-04).

use super::fixture;
use openemr_db::{fhir_care_teams, fhir_related_persons, fhir_roles};
use uuid::uuid;

/// FH7.175–FH7.176. Match each field and list, retaining the stored codes.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn role_and_specialty_are_for_the_same_user_and_facility() {
    let mut tx = fixture(
        r"
        INSERT INTO users (id, username) VALUES (99400, 'syn99400');
        INSERT INTO facility (id, name) VALUES (99400, 'Synthetic site');
        INSERT INTO list_options (list_id, option_id, title) VALUES
          ('US-core-provider-róle', 'Syn99400', 'Role'),
          ('us-core-provider-SPECIALTY', 'Syn99401', 'Specialty'),
          ('us-core-provider-specialty', 'Syn99402', 'Elsewhere');
        INSERT INTO facility_user_ids (id, uuid, uid, facility_id, field_id, field_value) VALUES
          (99400, '00000000-0000-4000-8000-000000099400', 99400, 99400, 'Provider_ID', '99400'),
          (99401, NULL, 99400, 99400, 'Róle_code', 'syn99400'),
          (99402, NULL, 99400, 99400, 'SPECIALTY_CODE', 'sýn99401'),
          (99403, NULL, 99400, 99401, 'specialty_code', 'Syn99402'),
          (99404, NULL, 99401, 99400, 'specialty_code', 'Syn99402');
    ",
    )
    .await;
    let ids = [vec![uuid!("00000000-0000-4000-8000-000000099400")]];
    let rows = fhir_roles::search(&mut tx, &ids, &[], &[vec!["SYN99401".into()]])
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["role_code"], "syn99400");
    assert_eq!(rows[0]["role_title"], "Role");
    assert_eq!(rows[0]["specialty_code"], "sýn99401");
    assert_eq!(rows[0]["specialty_title"], "Specialty");
    let other = fhir_roles::search(&mut tx, &ids, &[], &[vec!["Syn99402".into()]])
        .await
        .unwrap();
    assert_eq!(other, Vec::new());
    tx.rollback().await.unwrap();
}

/// FH7.106–FH7.107, FH7.109–FH7.111. Only a current relationship with
/// the team's patient qualifies. An unrelated active row cannot revive it.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn participants_belong_to_the_teams_patient() {
    let mut tx = fixture(
        r"
        INSERT INTO patient_data (id, pid, uuid) VALUES
          (99410, 99410, '00000000-0000-4000-8000-000000099410'),
          (99411, 99411, '00000000-0000-4000-8000-000000099411');
        INSERT INTO person (id, uuid) VALUES
          (99412, '00000000-0000-4000-8000-000000099412'),
          (99413, '00000000-0000-4000-8000-000000099413'),
          (99414, '00000000-0000-4000-8000-000000099414');
        INSERT INTO contact (id, foreign_id, foreign_table_name) VALUES
          (99410, 99410, 'PATIENT_dáta'), (99411, 99411, 'patient_data'),
          (99412, 99412, 'Pérson'), (99413, 99413, 'person'), (99414, 99414, 'person');
        INSERT INTO contact_relation
          (id, contact_id, target_table, target_id, relationship, active, end_date) VALUES
          (99410, 99410, 'PERSON', 99412, 'syn99410', 1, NULL),
          (99411, 99411, 'person', 99413, 'other', 1, NULL),
          (99412, 99410, 'person', 99414, 'ended', 1, '2000-01-01');
        INSERT INTO list_options (list_id, option_id, title) VALUES
          ('RELATED_person_relationship', 'Sýn99410', 'Relation'),
          ('CARE_team_roles', 'Sýn99411', 'Team role'),
          ('Physician_Type', 'Sýn99412', 'Provider type');
        INSERT INTO care_teams (id, pid) VALUES (99410, 99410);
        INSERT INTO users (id, username, physician_type) VALUES (99410, 'syn99410', 'syn99412');
        INSERT INTO facility (id, name) VALUES (99410, 'Inactive site');
        INSERT INTO care_team_member
          (id, care_team_id, role, contact_id, user_id, facility_id, status) VALUES
          (99410, 99410, 'syn99411', 99412, NULL, NULL, 'active'),
          (99411, 99410, 'syn99411', 99413, NULL, NULL, 'active'),
          (99412, 99410, 'syn99411', 99414, NULL, NULL, 'active'),
          (99413, 99410, 'syn99411', NULL, 99410, NULL, 'active'),
          (99414, 99410, 'syn99411', NULL, 99410, 99410, 'INACTIVE'),
          (99415, 99410, 'syn99411', 99412, NULL, NULL, 'Entered-In-Error');
    ",
    )
    .await;
    let members = fhir_care_teams::members(&mut tx, "99410").await.unwrap();
    assert_eq!(members.people.len(), 1);
    assert_eq!(
        members.people[0]["uuid"],
        "00000000-0000-4000-8000-000000099412"
    );
    assert_eq!(members.people[0]["role_title"], "Team role");
    assert_eq!(members.users.len(), 1);
    assert_eq!(members.users[0]["role_title"], "Team role");
    assert_eq!(members.users[0]["type_title"], "Provider type");
    assert_eq!(members.facilities, Vec::new());
    let patients = [vec![uuid!("00000000-0000-4000-8000-000000099410")]];
    let rows = fhir_related_persons::search(&mut tx, &[], &patients)
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["relationship"], "Sýn99410");
    assert_eq!(rows[0]["relation_title"], "Relation");
    assert_eq!(rows[1]["relationship"], "ended");
    assert!(rows[1]["current"].is_null());
    tx.rollback().await.unwrap();
}

/// FH7.110–FH7.111. Contact type and inactive markers use SQL comparisons.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn reached_uses_only_active_details_of_the_person() {
    let mut tx = fixture(
        r"
        INSERT INTO contact (id, foreign_id, foreign_table_name) VALUES
          (99420, 99420, 'Person'), (99421, 99420, 'patient_data');
        INSERT INTO contact_telecom (id, contact_id, value, status) VALUES
          (99420, 99420, 'current', 'A'), (99421, 99420, 'inactive', 'i'),
          (99422, 99421, 'different', 'A');
        INSERT INTO addresses (id, city) VALUES (99420, 'Synthetic city');
        INSERT INTO contact_address (id, contact_id, address_id, status) VALUES
          (99420, 99420, 99420, 'A'), (99421, 99420, 99420, 'i'), (99422, 99421, 99420, 'A');
    ",
    )
    .await;
    let reached = fhir_related_persons::reached(&mut tx, "99420")
        .await
        .unwrap();
    assert_eq!(reached.telecoms.len(), 1);
    assert_eq!(reached.telecoms[0]["value"], "current");
    assert_eq!(reached.addresses.len(), 1);
    assert_eq!(reached.addresses[0]["city"], "Synthetic city");
    tx.rollback().await.unwrap();
}
