//! Live FHIR reads and access checks (FH7).
use super::*;

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_conditions_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, PROBLEMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    // A physician reads medical records, but holds no such sensitivity.
    // (An administrator would: a superuser holds every ACL.)
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FCondition.rs").await;

    // A diagnosis of a sensitive encounter is hidden, and a link without a
    // uuid is given one (FH7.39, FH7.41).
    let all = format!("?patient={VERA}");
    assert_eq!(problems(&app, &staff, &all).await, ["Synthetic open"]);
    let hidden = "?_id=9a0e0000-0000-4000-8000-0000000000d2";
    assert_eq!(problems(&app, &staff, hidden).await, Vec::<String>::new());
    assert_eq!(
        problems(&app, &staff, "?_count=1&_offset=1").await.len(),
        1,
        "paged"
    );

    // A patient's token finds only that patient's, sensitive ones too.
    let actions = "&grant%5Bpatient-Condition%5D%5Bactions%5D%5B%5D=r\
                   &grant%5Bpatient-Condition%5D%5Bactions%5D%5B%5D=s";
    let category = |system: &str, code: &str| {
        let value = format!("http://{system}/CodeSystem/condition-category|{code}");
        format!(
            "&grant%5Bpatient-Condition%5D%5Bcategories%5D%5B%5D={}",
            openemr_server::authorize::form_encode(&value)
        )
    };
    let scope = "openid launch/patient patient/Patient.rs patient/Condition.rs";

    // Granted health concerns only, no problem or diagnosis is found, not
    // even by id (FH7.43).
    let concerns = category("hl7.org/fhir/us/core", "health-concern");
    let (narrow_client, tokens) =
        launched_for(&app, VERA, scope, &format!("{actions}{concerns}")).await;
    let narrow = tokens["access_token"].as_str().expect("token");
    assert!(
        tokens["scope"]
            .as_str()
            .expect("scope")
            .contains("Condition.rs?category="),
        "{tokens}"
    );
    assert_eq!(problems(&app, narrow, "").await, Vec::<String>::new());
    let (status, _) = fhir_get(
        &app,
        narrow,
        "/Condition/9a0e0000-0000-4000-8000-0000000000d1",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "outside the category");
    forget_client(&pool, &narrow_client).await;

    // A patient's token finds only that patient's, sensitive ones too.
    let grants = format!(
        "{actions}{}{}",
        category("terminology.hl7.org", "problem-list-item"),
        category("terminology.hl7.org", "encounter-diagnosis")
    );
    let (patient_client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    assert_eq!(
        problems(&app, vera, "").await,
        ["Synthetic secret", "Synthetic open"]
    );
    let other = "?patient=9a0e0000-0000-4000-8000-0000000000bb";
    assert_eq!(problems(&app, vera, other).await, Vec::<String>::new());
    let (status, _) = fhir_get(
        &app,
        vera,
        "/Condition/9a0e0000-0000-4000-8000-0000000000d3",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's (FH7.39)");

    forget_client(&pool, &id).await;
    forget_client(&pool, &patient_client).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const DOSES_GONE: &str = "
DELETE FROM immunizations WHERE id BETWEEN 9470 AND 9479;
DELETE FROM prescriptions WHERE id BETWEEN 9470 AND 9479;";

const ALLERGIES: &str = "
INSERT INTO lists (id, uuid, pid, type, title, activity) VALUES
  (9474, '9a0e0000-0000-4000-8000-0000000000e1', 9470, 'allergy', 'Synthetic own', 1),
  (9475, '9a0e0000-0000-4000-8000-0000000000e2', 9471, 'allergy', 'Synthetic other', 1);
DELETE FROM immunizations WHERE id BETWEEN 9470 AND 9479;
INSERT INTO immunizations (id, uuid, patient_id, update_date) VALUES
  (9474, '9a0e0000-0000-4000-8000-0000000000a1', 9470, LOCALTIMESTAMP(0)),
  (9475, '9a0e0000-0000-4000-8000-0000000000a2', 9471, LOCALTIMESTAMP(0));
DELETE FROM prescriptions WHERE id BETWEEN 9470 AND 9479;
INSERT INTO prescriptions (id, uuid, patient_id, drug, refills, size, txdate, usage_category_title, request_intent_title) VALUES
  (9474, '9a0e0000-0000-4000-8000-0000000000f4', 9470, 'Synthetic own', 3, '0.5', CURRENT_DATE, 'x', 'x'),
  (9475, '9a0e0000-0000-4000-8000-0000000000f5', 9471, 'Synthetic other', 0, '1', CURRENT_DATE, 'x', 'x');";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_allergies_and_immunizations_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, VISITS, ALLERGIES] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let actions = |resource: &str| {
        format!(
            "&grant%5Bpatient-{resource}%5D%5Bactions%5D%5B%5D=r\
             &grant%5Bpatient-{resource}%5D%5Bactions%5D%5B%5D=s"
        )
    };
    let grants = ["AllergyIntolerance", "Immunization", "MedicationRequest"]
        .map(actions)
        .concat();
    let scope = "openid launch/patient patient/Patient.rs patient/AllergyIntolerance.rs \
                 patient/Immunization.rs patient/MedicationRequest.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's, whether searched or read (FH7.44, FH7.50).
    for (resource, own, other) in [
        ("AllergyIntolerance", "e1", "e2"),
        ("Immunization", "a1", "a2"),
    ] {
        let full = |end: &str| format!("9a0e0000-0000-4000-8000-0000000000{end}");
        let (status, body) = fhir_get(&app, vera, &format!("/{resource}")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(bundled(&body), [full(own)]);
        let by_id = format!("/{resource}?_id={}", full(other));
        let (_, body) = fhir_get(&app, vera, &by_id).await;
        assert_eq!(body["total"], 0, "{body}");
        let (status, _) = fhir_get(&app, vera, &format!("/{resource}/{}", full(other))).await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "another patient's {resource}"
        );
    }

    // Prescriptions the same, and with their refills and part doses (FH7.57).
    let (_, body) = fhir_get(&app, vera, "/MedicationRequest").await;
    assert_eq!(
        bundled(&body),
        ["9a0e0000-0000-4000-8000-0000000000f4"],
        "{body}"
    );
    let sent = &body["entry"][0]["resource"];
    assert_eq!(sent["dispenseRequest"]["numberOfRepeatsAllowed"], 3);
    assert_eq!(
        sent["dosageInstruction"][0]["doseAndRate"][0]["doseQuantity"]["value"],
        0.5
    );
    let theirs = "9a0e0000-0000-4000-8000-0000000000f5";
    for query in [
        format!("?_id={theirs}"),
        "?patient=9a0e0000-0000-4000-8000-0000000000bb".to_owned(),
    ] {
        let (_, body) = fhir_get(&app, vera, &format!("/MedicationRequest{query}")).await;
        assert_eq!(body["total"], 0, "{query}: {body}");
    }
    let (status, _) = fhir_get(&app, vera, &format!("/MedicationRequest/{theirs}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    forget_client(&pool, &client).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, DOSES_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const READINGS: &str = "
INSERT INTO form_vitals (id, uuid, pid, date, pulse) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000071', 9470, '2025-01-02 10:00:00', 61),
  (9471, '9a0e0000-0000-4000-8000-000000000072', 9470, '2025-01-03 10:00:00', 62),
  (9472, '9a0e0000-0000-4000-8000-000000000073', 9471, '2025-01-05 10:00:00', 63);
INSERT INTO forms (id, pid, encounter, form_id, formdir, deleted) VALUES
  (9470, 9470, 94701, 9470, 'vitals', 0),
  (9471, 9470, 94702, 9471, 'vitals', 0),
  (9472, 9471, 94711, 9472, 'vitals', 0);
INSERT INTO procedure_order (procedure_order_id, patient_id, encounter_id, activity) VALUES
  (9470, 9470, 94701, 1), (9471, 9470, 94702, 1), (9472, 9471, 94711, 1);
INSERT INTO procedure_order_code (procedure_order_id, procedure_order_seq) VALUES
  (9470, 1), (9471, 1), (9472, 1);
INSERT INTO procedure_report (procedure_report_id, procedure_order_id, procedure_order_seq) VALUES
  (9470, 9470, 1), (9471, 9471, 1), (9472, 9472, 1);
INSERT INTO procedure_result (procedure_result_id, procedure_report_id, result_code, result, result_status) VALUES
  (9470, 9470, '2345-7', '91', 'final'), (9471, 9471, '2345-7', '92', 'final'),
  (9472, 9472, '2345-7', '93', 'final');
INSERT INTO history_data (id, uuid, pid, tobacco) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000081', 9470, '|currenttobacco|||7'),
  (9471, '9a0e0000-0000-4000-8000-000000000082', 9471, '|currenttobacco|||8');";

const READINGS_GONE: &str = "
DELETE FROM uuid_mapping WHERE target_uuid::text LIKE '9a0e0000-0000-4000-8000-00000000008%';
DELETE FROM history_data WHERE id BETWEEN 9470 AND 9479;
DELETE FROM uuid_mapping WHERE target_uuid::text LIKE '9a0e0000-0000-4000-8000-00000000007%';
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;
DELETE FROM form_vitals WHERE id BETWEEN 9470 AND 9479;
DELETE FROM procedure_result WHERE procedure_result_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_report WHERE procedure_report_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order_code WHERE procedure_order_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order WHERE procedure_order_id BETWEEN 9470 AND 9479;";

/// The values an observation search finds, in order.
async fn values(app: &axum::Router, token: &str, query: &str) -> Vec<i64> {
    let (status, body) = fhir_get(app, token, &format!("/Observation?{query}")).await;
    assert_eq!(status, StatusCode::OK, "{query}: {body}");
    let entries = body["entry"].as_array().cloned().unwrap_or_default();
    let mut found: Vec<i64> = entries
        .iter()
        .filter_map(|e| e["resource"]["valueQuantity"]["value"].as_i64())
        .collect();
    found.sort_unstable();
    found
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_vital_signs_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [READINGS_GONE, VISITS_GONE, VISITS, READINGS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FObservation.crus").await;
    let pulse = "code=8867-4";
    let lab = "category=laboratory";
    let all = format!("&patient={VERA}");
    // Those of a sensitive encounter are hidden (FH7.62), and forms with no
    // observation uuids are given them (FH7.63).
    assert_eq!(values(&app, &staff, &format!("{pulse}{all}")).await, [61]);
    assert_eq!(values(&app, &staff, &format!("{lab}{all}")).await, [91]);
    // Smoking belongs to no encounter.
    let packs = "code=401201003";
    assert_eq!(values(&app, &staff, &format!("{packs}{all}")).await, [7]);

    let actions = "&grant%5Bpatient-Observation%5D%5Bactions%5D%5B%5D=r\
                   &grant%5Bpatient-Observation%5D%5Bactions%5D%5B%5D=s";
    let category = |code: &str| {
        let value = format!("http://terminology.hl7.org/CodeSystem/observation-category|{code}");
        format!(
            "&grant%5Bpatient-Observation%5D%5Bcategories%5D%5B%5D={}",
            openemr_server::authorize::form_encode(&value)
        )
    };
    let scope = "openid launch/patient patient/Patient.rs patient/Observation.rs";
    let other = "&patient=9a0e0000-0000-4000-8000-0000000000bb";
    // Granted laboratory results only: those, and no vital sign.
    let grants = format!("{actions}{}", category("laboratory"));
    let (labs_client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let labs = tokens["access_token"].as_str().expect("token");
    assert!(
        tokens["scope"]
            .as_str()
            .expect("scope")
            .contains("Observation.rs?category="),
        "{tokens}"
    );
    assert_eq!(values(&app, labs, pulse).await, Vec::<i64>::new());
    assert_eq!(values(&app, labs, packs).await, Vec::<i64>::new());
    assert_eq!(values(&app, labs, lab).await, [91, 92]);
    assert_eq!(
        values(&app, labs, &format!("{lab}{other}")).await,
        Vec::<i64>::new()
    );
    forget_client(&pool, &labs_client).await;

    // Granted vital signs: the token's patient's only, sensitive ones too.
    let grants = format!("{actions}{}", category("vital-signs"));
    let (client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    assert_eq!(values(&app, vera, pulse).await, [61, 62]);
    assert_eq!(values(&app, vera, lab).await, Vec::<i64>::new());
    assert_eq!(values(&app, vera, packs).await, Vec::<i64>::new());
    // Granted social history, the token's patient's smoking and no other.
    let grants = format!("{actions}{}", category("social-history"));
    let (social_client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let social = tokens["access_token"].as_str().expect("token");
    assert_eq!(values(&app, social, packs).await, [7]);
    assert_eq!(
        values(&app, social, &format!("{packs}{other}")).await,
        Vec::<i64>::new()
    );
    forget_client(&pool, &social_client).await;
    assert_eq!(
        values(&app, vera, &format!("{pulse}{other}")).await,
        Vec::<i64>::new()
    );
    let theirs: uuid::Uuid = sqlx::query_scalar(
        "SELECT uuid FROM uuid_mapping WHERE target_uuid = '9a0e0000-0000-4000-8000-000000000071' \
           AND resource_path = 'category=vital-signs&code=8867-4'",
    )
    .fetch_one(&pool)
    .await
    .expect("mapped");
    let (status, body) = fhir_get(&app, vera, &format!("/Observation/{theirs}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    forget_client(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [READINGS_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const CLINICIANS: &str = "
DELETE FROM users WHERE id = 9476;
INSERT INTO users (id, uuid, username, active, npi, fname, lname, street, city, phone, phonew1, phonecell, email)
VALUES (9476, '9a0e0000-0000-4000-8000-000000000091', 'fh7_prac', 1, '9999999991', 'Pat', 'Synthetic',
  '1 Home Street', 'Synthetic City', '555-0101', '555-0102', '555-0103', 'home@example.org');";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_practitioners_show_patients_a_directory() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const PRACTITIONER: &str = "9a0e0000-0000-4000-8000-000000000091";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, CLINICIANS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Practitioner%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Practitioner%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Practitioner.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Name, NPI and work telephone; no home address, number or e-mail,
    // whether read or searched (FH7.75).
    let read = format!("/Practitioner/{PRACTITIONER}");
    let (status, body) = fhir_get(&app, vera, &read).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, searched) = fhir_get(&app, vera, "/Practitioner?family=synthetic&email=nobody").await;
    for seen in [&body, &searched["entry"][0]["resource"]] {
        assert_eq!(seen["name"][0]["family"], "Synthetic", "{seen}");
        assert_eq!(seen["identifier"][0]["value"], "9999999991");
        assert_eq!(
            seen["telecom"],
            serde_json::json!([{"system": "phone", "value": "555-0102", "use": "work"}])
        );
        assert!(seen.get("address").is_none(), "{seen}");
        let whole = seen.to_string();
        for private in [
            "Home Street",
            "Synthetic City",
            "555-0101",
            "555-0103",
            "home@",
        ] {
            assert!(!whole.contains(private), "{private}: {whole}");
        }
    }

    forget_client(&pool, &client).await;
    for sql in [
        VISITS_GONE,
        "DELETE FROM users WHERE id = 9476;",
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const HOMES: &str = "
UPDATE patient_data SET street = 'Own Home Street' WHERE id = 9470;
UPDATE patient_data SET street = 'Other Home Street' WHERE id = 9471;
DELETE FROM users WHERE id = 9476;
INSERT INTO users (id, uuid, username, active, street, phone)
VALUES (9476, '9a0e0000-0000-4000-8000-000000000091', 'fh7_home', 1, 'Staff Home Street', '555-0109');";

/// Every location a token is answered, as one text.
async fn places(app: &axum::Router, token: &str) -> String {
    let (status, body) = fhir_get(app, token, "/Location").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body.to_string()
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_locations_keep_homes_private() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, HOMES] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    // The staff user may see patients' demographics, not users' records.
    let (id, staff) = api_token(&live, "openid%20user%2FLocation.crus").await;
    let seen = places(&app, &staff).await;
    assert!(
        seen.contains("Own Home Street") && seen.contains("Other Home Street"),
        "{seen}"
    );
    assert!(
        !seen.contains("Staff Home Street") && !seen.contains("555-0109"),
        "{seen}"
    );

    // A patient's token has its own home and the facilities (FH7.84).
    let grants = "&grant%5Bpatient-Location%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Location%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Location.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    let seen = places(&app, vera).await;
    assert!(
        seen.contains("Own Home Street") && seen.contains("Synthetic Clinic"),
        "{seen}"
    );
    assert!(
        !seen.contains("Other Home Street") && !seen.contains("Staff Home"),
        "{seen}"
    );
    // Nor can it read one by its id.
    for (target, expected) in [
        (
            "9a0e0000-0000-4000-8000-0000000000bb",
            StatusCode::NOT_FOUND,
        ),
        (
            "9a0e0000-0000-4000-8000-000000000091",
            StatusCode::NOT_FOUND,
        ),
        ("9a0e0000-0000-4000-8000-0000000000ba", StatusCode::OK),
    ] {
        let location: uuid::Uuid = sqlx::query_scalar(
            "SELECT uuid FROM uuid_mapping WHERE target_uuid = $1::uuid AND resource = 'Location'",
        )
        .bind(target)
        .fetch_one(&pool)
        .await
        .expect("mapped");
        let (status, _) = fhir_get(&app, vera, &format!("/Location/{location}")).await;
        assert_eq!(status, expected, "{target}");
    }

    forget_client(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [
        VISITS_GONE,
        "DELETE FROM users WHERE id = 9476;",
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const OPERATIONS: &str = "
INSERT INTO lists (id, uuid, pid, type, title, activity) VALUES
  (9476, '9a0e0000-0000-4000-8000-000000000061', 9470, 'surgery', 'Synthetic open', 1),
  (9477, '9a0e0000-0000-4000-8000-000000000062', 9470, 'surgery', 'Synthetic secret', 1),
  (9478, '9a0e0000-0000-4000-8000-000000000063', 9471, 'surgery', 'Synthetic other', 1);
INSERT INTO issue_encounter (id, pid, list_id, encounter, resolved) VALUES
  (9477, 9470, 9477, 94702, 0);
INSERT INTO procedure_order (procedure_order_id, patient_id, encounter_id, activity) VALUES
  (9473, 9470, 94701, 1), (9474, 9470, 94702, 1), (9475, 9471, 94711, 1);
INSERT INTO procedure_order_code (procedure_order_id, procedure_order_seq, procedure_name, procedure_order_title) VALUES
  (9473, 1, 'Synthetic open', 'laboratory_test'), (9474, 1, 'Synthetic secret', 'laboratory_test'),
  (9475, 1, 'Synthetic other', 'laboratory_test');
INSERT INTO procedure_report (procedure_report_id, procedure_order_id, procedure_order_seq) VALUES
  (9473, 9473, 1), (9474, 9474, 1), (9475, 9475, 1);";

const REPORTS_GONE: &str = "
DELETE FROM procedure_report WHERE procedure_report_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order_code WHERE procedure_order_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order WHERE procedure_order_id BETWEEN 9470 AND 9479;";

/// The names of the procedures or reports a search finds.
async fn operations(app: &axum::Router, token: &str, search: &str) -> Vec<String> {
    let query = match search.strip_prefix("report") {
        Some(rest) => format!("/DiagnosticReport?category=LAB{rest}"),
        None => format!("/Procedure{search}"),
    };
    let (status, body) = fhir_get(app, token, &query).await;
    assert_eq!(status, StatusCode::OK, "{query}: {body}");
    let entries = body["entry"].as_array().cloned().unwrap_or_default();
    entries
        .iter()
        .map(|e| {
            e["resource"]["code"]["text"]
                .as_str()
                .unwrap_or("")
                .to_owned()
        })
        .collect()
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_procedures_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, REPORTS_GONE, VISITS, OPERATIONS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(
        &live,
        "openid%20user%2FProcedure.crus%20user%2FDiagnosticReport.crus",
    )
    .await;
    // A surgery of a sensitive encounter is hidden (FH7.87).
    let all = format!("?patient={VERA}");
    assert_eq!(operations(&app, &staff, &all).await, ["Synthetic open"]);
    let reports = format!("report&patient={VERA}");
    assert_eq!(operations(&app, &staff, &reports).await, ["Synthetic open"]);

    let grants = ["Procedure", "DiagnosticReport"]
        .map(|r| {
            format!(
                "&grant%5Bpatient-{r}%5D%5Bactions%5D%5B%5D=r\
                 &grant%5Bpatient-{r}%5D%5Bactions%5D%5B%5D=s"
            )
        })
        .concat();
    let scope = "openid launch/patient patient/Patient.rs patient/Procedure.rs \
                 patient/DiagnosticReport.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    assert_eq!(
        operations(&app, vera, "").await,
        ["Synthetic open", "Synthetic secret"]
    );
    let other = "?patient=9a0e0000-0000-4000-8000-0000000000bb";
    assert_eq!(operations(&app, vera, other).await, Vec::<String>::new());
    assert_eq!(
        operations(&app, vera, "report").await,
        ["Synthetic open", "Synthetic secret"]
    );
    let theirs = "report&patient=9a0e0000-0000-4000-8000-0000000000bb";
    assert_eq!(operations(&app, vera, theirs).await, Vec::<String>::new());
    let (status, _) = fhir_get(
        &app,
        vera,
        "/Procedure/9a0e0000-0000-4000-8000-000000000063",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's");

    forget_client(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [PROBLEMS_GONE, VISITS_GONE, REPORTS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const CHART: &str = "
UPDATE form_encounter SET reason = 'Synthetic open' WHERE id = 9470;
UPDATE form_encounter SET reason = 'Synthetic secret' WHERE id = 9471;
INSERT INTO lists (id, uuid, pid, type, title, activity) VALUES
  (9473, '9a0e0000-0000-4000-8000-0000000000d4', 9470, 'dental', 'Synthetic open', 1),
  (9474, '9a0e0000-0000-4000-8000-0000000000d5', 9470, 'dental', 'Synthetic secret', 1),
  (9475, '9a0e0000-0000-4000-8000-0000000000d6', 9470, 'medication', 'Synthetic medicine', 1);
INSERT INTO issue_encounter (id, pid, list_id, encounter, resolved) VALUES
  (9474, 9470, 9474, 94702, 0), (9475, 9470, 9475, 94702, 0);
UPDATE procedure_order SET uuid = '9a0e0000-0000-4000-8000-0000000000e1' WHERE procedure_order_id = 9473;
UPDATE procedure_order SET uuid = '9a0e0000-0000-4000-8000-0000000000e2' WHERE procedure_order_id = 9474;
INSERT INTO form_soap (id, pid, activity, subjective) VALUES
  (9470, 9470, 1, 'Synthetic open'), (9471, 9470, 1, 'Synthetic secret');
INSERT INTO form_vitals (id, pid, activity, date, note) VALUES
  (9470, 9470, 1, '2025-01-02', 'Synthetic open'), (9471, 9470, 1, '2025-01-03', 'Synthetic secret');
INSERT INTO forms (id, date, pid, encounter, form_id, formdir, deleted) VALUES
  (9470, '2025-01-02', 9470, 94701, 9470, 'soap', 0),
  (9471, '2025-01-03', 9470, 94702, 9471, 'soap', 0),
  (9472, '2025-01-02', 9470, 94701, 9470, 'vitals', 0),
  (9473, '2025-01-03', 9470, 94702, 9471, 'vitals', 0);
INSERT INTO documents (id, foreign_id, encounter_id, name, url, deleted, revision) VALUES
  (9470, 9470, 94701, 'Synthetic open', 'file:///none/9470/a', 0, now()),
  (9471, 9470, 94702, 'Synthetic secret', 'file:///none/9470/b', 0, now());
INSERT INTO categories_to_documents (category_id, document_id)
  SELECT id, d FROM categories, (VALUES (9470), (9471)) v (d) WHERE name = 'Medical Record';";

const CHART_GONE: &str = "
DELETE FROM categories_to_documents WHERE document_id IN (9470, 9471);
DELETE FROM documents WHERE id IN (9470, 9471);
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;
DELETE FROM form_vitals WHERE id IN (9470, 9471);
DELETE FROM form_soap WHERE id IN (9470, 9471);";

/// The standard API's reads of a patient's chart, each with whether it
/// reads the open visit alone, the sensitive one alone, or both.
const CHART_READS: [(&str, &str); 20] = [
    ("both", "patient/{p}/encounter"),
    (
        "open",
        "patient/{p}/encounter/9a0e0000-0000-4000-8000-0000000000c1",
    ),
    (
        "secret",
        "patient/{p}/encounter/9a0e0000-0000-4000-8000-0000000000c2",
    ),
    ("open", "patient/9470/encounter/94701/soap_note"),
    ("secret", "patient/9470/encounter/94702/soap_note"),
    ("secret", "patient/9470/encounter/94702/soap_note/9471"),
    ("open", "patient/9470/encounter/94701/vital"),
    ("secret", "patient/9470/encounter/94702/vital"),
    // Compared as numbers, as PHP does.
    ("secret", "patient/9470/encounter/094702/vital/9471"),
    ("both", "medical_problem"),
    ("both", "patient/{p}/medical_problem"),
    (
        "secret",
        "medical_problem/9a0e0000-0000-4000-8000-0000000000d2",
    ),
    (
        "secret",
        "patient/{p}/medical_problem/9a0e0000-0000-4000-8000-0000000000d2",
    ),
    ("both", "patient/9470/surgery"),
    ("secret", "patient/9470/surgery/9477"),
    ("both", "patient/9470/dental_issue"),
    ("secret", "patient/9470/dental_issue/9474"),
    ("both", "procedure"),
    ("secret", "procedure/9a0e0000-0000-4000-8000-0000000000e2"),
    ("both", "patient/9470/document?path=/Medical_Record"),
];

/// Every standard API read shows a visit's records only to who may see the
/// visit (`AP6.138`).
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn the_standard_api_hides_sensitive_visits() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let gone = [CHART_GONE, PROBLEMS_GONE, REPORTS_GONE, VISITS_GONE];
    for sql in gone
        .into_iter()
        .chain([VISITS, PROBLEMS, OPERATIONS, CHART])
    {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, token) = api_token(&live, GOLDEN_STAFF_SCOPE).await;
    let read = async |path: &str| {
        let path = path.replace("{p}", "9a0e0000-0000-4000-8000-0000000000ba");
        let path = format!("/apis/default/api/{path}");
        let request = Request::builder()
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .expect("request");
        let response = app.clone().oneshot(request).await.expect("answer");
        (response.status(), text(response).await)
    };

    for marked in [true, false] {
        if !marked {
            // The same records, once their visit is not marked.
            sqlx::raw_sql("UPDATE form_encounter SET sensitivity = 'normal' WHERE id = 9471")
                .execute(&pool)
                .await
                .expect("unmark");
        }
        for (of, path) in CHART_READS {
            let (status, body) = read(path).await;
            let (open, secret) = (of != "secret", of != "open" && !marked);
            assert_eq!(body.contains("Synthetic open"), open, "{path}: {body}");
            assert_eq!(body.contains("Synthetic secret"), secret, "{path}: {body}");
            assert!(
                status == StatusCode::OK || !(open || secret),
                "{path}: {status}"
            );
        }
        // The file is not there: a document that may be seen is 400.
        let (open, _) = read("patient/9470/document/9470").await;
        assert_eq!(open, StatusCode::BAD_REQUEST);
        let (secret, _) = read("patient/9470/document/9471").await;
        let refused = if marked {
            StatusCode::FORBIDDEN
        } else {
            StatusCode::BAD_REQUEST
        };
        assert_eq!(secret, refused);
        // A medicine is shown whatever visit it is from.
        let (_, body) = read("patient/9470/medication").await;
        assert!(body.contains("Synthetic medicine"), "{body}");

        // Nor does a change answer with what a read hides.
        let path = "/apis/default/api/patient/9a0e0000-0000-4000-8000-0000000000ba/\
                    medical_problem/9a0e0000-0000-4000-8000-0000000000d2";
        let request = Request::builder()
            .method("PUT")
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .body(Body::from(r#"{"begdate": "2025-01-03"}"#))
            .expect("request");
        let (status, _, body) = send(&app, request).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body.to_string().contains("Synthetic secret"),
            !marked,
            "{body}"
        );
    }

    forget_client(&pool, &id).await;
    for sql in gone.into_iter().chain([LOGIN_CLEANUP]) {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const AIMS: &str = "
INSERT INTO form_care_plan (id, pid, encounter, activity, description, care_plan_type, plan_status) VALUES
  (9476, 9470, '94701', 1, 'Synthetic open', 'goal', 'active'),
  (9477, 9470, '94702', 1, 'Synthetic secret', 'goal', 'active'),
  (9478, 9471, '94711', 1, 'Synthetic other', 'goal', 'active');
INSERT INTO forms (id, date, pid, encounter, form_id, formdir, deleted) VALUES
  (9476, '2025-01-02', 9470, 94701, 9476, 'care_plan', 0),
  (9477, '2025-01-03', 9470, 94702, 9477, 'care_plan', 0),
  (9478, '2025-01-05', 9471, 94711, 9478, 'care_plan', 0);
INSERT INTO form_care_plan (id, pid, encounter, activity, description, care_plan_type, plan_status) VALUES
  (9473, 9470, '94701', 1, 'Synthetic open', 'plan_of_care', 'active'),
  (9474, 9470, '94702', 1, 'Synthetic secret', 'plan_of_care', 'active'),
  (9475, 9471, '94711', 1, 'Synthetic other', 'plan_of_care', 'active');
INSERT INTO forms (id, date, pid, encounter, form_id, formdir, deleted) VALUES
  (9473, '2025-01-02', 9470, 94701, 9473, 'care_plan', 0),
  (9474, '2025-01-03', 9470, 94702, 9474, 'care_plan', 0),
  (9475, '2025-01-05', 9471, 94711, 9475, 'care_plan', 0);";

const AIMS_GONE: &str = "
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;
DELETE FROM form_care_plan WHERE id BETWEEN 9470 AND 9479;";

/// The words of the goals or care plans a search finds.
async fn aims(app: &axum::Router, token: &str, search: &str) -> Vec<String> {
    let query = match search.strip_prefix("plan") {
        Some(rest) => format!("/CarePlan{rest}"),
        None => format!("/Goal{search}"),
    };
    let (status, body) = fhir_get(app, token, &query).await;
    assert_eq!(status, StatusCode::OK, "{query}: {body}");
    let entries = body["entry"].as_array().cloned().unwrap_or_default();
    entries
        .iter()
        .map(|e| {
            let description = &e["resource"]["description"];
            let text = description
                .as_str()
                .or_else(|| description["text"].as_str());
            text.unwrap_or("").to_owned()
        })
        .collect()
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_goals_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [AIMS_GONE, VISITS_GONE, VISITS, AIMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    // Staff need admin/super for goals (FH7.1), which holds every
    // sensitivity; without it they are refused.
    let (id, staff) = api_token(&live, "openid%20user%2FGoal.rs%20user%2FCarePlan.rs").await;
    // A physician reads care plans, but not those of a sensitive encounter.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let plans = format!("plan?patient={VERA}");
    assert_eq!(aims(&app, &staff, &plans).await, ["Synthetic open"]);
    let (status, _) = fhir_get(&app, &staff, &format!("/Goal?patient={VERA}")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let all = format!("?patient={VERA}");
    assert_eq!(
        aims(&app, &staff, &all).await,
        ["Synthetic secret", "Synthetic open"]
    );

    // A goal is found by the status it is sent with (FH7.352).
    for (asked, found) in [
        ("active", 2),
        ("http://hl7.org/fhir/goal-status|active", 2),
        ("completed", 0),
        ("completed,active", 2),
    ] {
        let query = format!("?patient={VERA}&lifecycle-status={asked}");
        assert_eq!(aims(&app, &staff, &query).await.len(), found, "{asked}");
    }

    // Several ids find each form named, and a second `_id` holds too (FH7.97).
    let open = "9a0e0000-0000-4000-8000-0000000000c1-SK";
    let secret = "9a0e0000-0000-4000-8000-0000000000c2-SK";
    for (kind, first, second) in [("", 9476, 9477), ("plan", 9473, 9474)] {
        let both = format!("{kind}?_id={open}-{first},nope,{secret}-{second}");
        assert_eq!(
            aims(&app, &staff, &both).await,
            ["Synthetic secret", "Synthetic open"]
        );
        // The numbers of two forms are not each other's encounter's.
        let crossed = format!("{kind}?_id={open}-{second},{secret}-{first}");
        assert_eq!(
            aims(&app, &staff, &crossed).await,
            Vec::<String>::new(),
            "{crossed}"
        );
        let narrowed = format!("{both}&_id={open}-{first}");
        assert_eq!(aims(&app, &staff, &narrowed).await, ["Synthetic open"]);
    }

    let grants = ["Goal", "CarePlan"]
        .map(|r| {
            format!(
                "&grant%5Bpatient-{r}%5D%5Bactions%5D%5B%5D=r\
                 &grant%5Bpatient-{r}%5D%5Bactions%5D%5B%5D=s"
            )
        })
        .concat();
    let scope = "openid launch/patient patient/Patient.rs patient/Goal.rs patient/CarePlan.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    assert_eq!(
        aims(&app, vera, "").await,
        ["Synthetic secret", "Synthetic open"]
    );
    assert_eq!(
        aims(&app, vera, "plan").await,
        ["Synthetic secret", "Synthetic open"]
    );
    let theirs = "plan?patient=9a0e0000-0000-4000-8000-0000000000bb";
    assert_eq!(aims(&app, vera, theirs).await, Vec::<String>::new());
    let theirs = "/CarePlan/9a0e0000-0000-4000-8000-0000000000c4-SK-9475";
    let (status, _) = fhir_get(&app, vera, theirs).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's plan");
    let other = "9a0e0000-0000-4000-8000-0000000000c4-SK-9478";
    assert_eq!(
        aims(&app, vera, &format!("?_id={other}")).await,
        Vec::<String>::new()
    );
    let (status, _) = fhir_get(&app, vera, &format!("/Goal/{other}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's");
    let own = "/Goal/9a0e0000-0000-4000-8000-0000000000c1-SK-9476";
    let (status, body) = fhir_get(&app, vera, own).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    forget_client(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [AIMS_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_care_plan_lines_are_found_by_their_date() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    // One plan of two lines, dated apart.
    let lines = "
        INSERT INTO form_care_plan (id, pid, encounter, activity, description, care_plan_type,
            plan_status, date) VALUES
          (9479, 9470, '94701', 1, 'Synthetic early', 'plan_of_care', 'active', '2025-01-02'),
          (9479, 9470, '94701', 1, 'Synthetic later', 'plan_of_care', 'active', '2025-07-02');
        INSERT INTO forms (id, date, pid, encounter, form_id, formdir, deleted) VALUES
          (9479, '2025-01-02', 9470, 94701, 9479, 'care_plan', 0);";
    for sql in [AIMS_GONE, VISITS_GONE, VISITS, lines] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (id, staff) = api_token(&live, "openid%20user%2FCarePlan.rs").await;

    // Each line is compared, before the lines make the plan (FH7.313).
    let plans = |when: &str| format!("plan?patient={VERA}&_lastUpdated={when}");
    assert_eq!(
        aims(&app, &staff, &plans("ge2025")).await,
        ["Synthetic early\nSynthetic later"]
    );
    assert_eq!(
        aims(&app, &staff, &plans("2025-07")).await,
        ["Synthetic later"]
    );
    assert_eq!(
        aims(&app, &staff, &plans("lt2025-07")).await,
        ["Synthetic early"]
    );
    assert_eq!(
        aims(&app, &staff, &plans("2026")).await,
        Vec::<String>::new()
    );

    forget_client(&pool, &id).await;
    for sql in [AIMS_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const TEAMS: &str = "
DELETE FROM care_team_member WHERE care_team_id BETWEEN 9470 AND 9479;
DELETE FROM care_teams WHERE id BETWEEN 9470 AND 9479;
INSERT INTO care_teams (id, uuid, pid, team_name) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000051', 9470, 'Synthetic own'),
  (9471, '9a0e0000-0000-4000-8000-000000000052', 9471, 'Synthetic other');
INSERT INTO care_team_member (id, care_team_id, user_id, role, status) VALUES
  (9470, 9470, 9450, 'physician', 'active'),
  (9471, 9470, 9450, 'nurse', 'inactive'),
  (9472, 9470, 9450, 'nurse', 'entered-in-error');";

const TEAMS_GONE: &str = "
DELETE FROM care_team_member WHERE care_team_id BETWEEN 9470 AND 9479;
DELETE FROM care_teams WHERE id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_care_teams_list_who_is_on_them() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OTHER: &str = "9a0e0000-0000-4000-8000-000000000052";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, TEAMS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-CareTeam%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-CareTeam%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/CareTeam.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's team, and only those still on it (FH7.107).
    let (status, body) = fhir_get(&app, vera, "/CareTeam").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ["9a0e0000-0000-4000-8000-000000000051"]);
    let members = body["entry"][0]["resource"]["participant"]
        .as_array()
        .expect("participants");
    assert_eq!(members.len(), 1, "{body}");
    assert_eq!(members[0]["role"][0]["coding"][0]["code"], "158965000");
    let (status, _) = fhir_get(&app, vera, &format!("/CareTeam/{OTHER}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's");

    forget_client(&pool, &client).await;
    for sql in [TEAMS_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const KIN: &str = "
DELETE FROM contact_telecom WHERE contact_id BETWEEN 9470 AND 9479;
DELETE FROM contact_relation WHERE contact_id BETWEEN 9470 AND 9479;
DELETE FROM contact WHERE id BETWEEN 9470 AND 9479;
DELETE FROM person WHERE id BETWEEN 9470 AND 9479;
INSERT INTO person (id, uuid, first_name, last_name, ssn) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000061', 'Synthetic', 'Own', '000-00-0000'),
  (9471, '9a0e0000-0000-4000-8000-000000000062', 'Synthetic', 'Other', NULL),
  (9472, '9a0e0000-0000-4000-8000-000000000063', 'Synthetic', 'Shared', NULL);
INSERT INTO contact (id, foreign_table_name, foreign_id) VALUES
  (9470, 'patient_data', 9470), (9471, 'patient_data', 9471), (9472, 'person', 9470);
INSERT INTO contact_relation (id, contact_id, target_table, target_id, active, relationship, end_date) VALUES
  (9470, 9470, 'person', 9470, 1, 'MTH', '2020-01-01'),
  (9471, 9471, 'person', 9471, 1, 'BRO', NULL),
  (9472, 9471, 'person', 9472, 1, 'SIS', NULL),
  (9473, 9470, 'person', 9472, 1, 'FRND', NULL);
INSERT INTO contact_telecom (contact_id, value, status) VALUES
  (9472, '555-0001', 'A'), (9472, '555-0002', 'I');";

const KIN_GONE: &str = "
DELETE FROM contact_telecom WHERE contact_id BETWEEN 9470 AND 9479;
DELETE FROM contact_relation WHERE contact_id BETWEEN 9470 AND 9479;
DELETE FROM contact WHERE id BETWEEN 9470 AND 9479;
DELETE FROM person WHERE id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_related_persons_are_ones_own() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-000000000061";
    const OTHER: &str = "9a0e0000-0000-4000-8000-000000000062";
    const SHARED: &str = "9a0e0000-0000-4000-8000-000000000063";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, KIN] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-RelatedPerson%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-RelatedPerson%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/RelatedPerson.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's relations (FH7.109); a shared person is
    // related as to this patient.
    let (status, body) = fhir_get(&app, vera, "/RelatedPerson").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), [OWN, SHARED]);
    let own = &body["entry"][0]["resource"];
    let shared = &body["entry"][1]["resource"];
    assert_eq!(own["active"], false, "ended: {body}");
    assert_eq!(shared["relationship"][0]["coding"][0]["code"], "FRND");
    assert_eq!(
        shared["patient"]["reference"],
        format!("Patient/{VERA}"),
        "{body}"
    );
    // The inactive telephone and the social security number are not sent.
    let text = body.to_string();
    assert!(!text.contains("555-0002"), "{text}");
    assert!(!text.contains("000-00-0000"), "{text}");
    let (status, _) = fhir_get(&app, vera, &format!("/RelatedPerson/{OTHER}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's");

    forget_client(&pool, &client).await;
    for sql in [KIN_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const DEVICES: &str = "
DELETE FROM lists WHERE id BETWEEN 9470 AND 9479;
INSERT INTO lists (id, uuid, pid, type, title, enddate, activity, verification) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000071', 9470, 'medical_device', 'Synthetic in place', NULL, 1, ''),
  (9471, '9a0e0000-0000-4000-8000-000000000072', 9470, 'medical_device', 'Synthetic removed', '2020-01-01', 1, ''),
  (9472, '9a0e0000-0000-4000-8000-000000000073', 9470, 'medical_device', 'Synthetic mistake', NULL, 1, 'entered-in-error'),
  (9473, '9a0e0000-0000-4000-8000-000000000074', 9471, 'medical_device', 'Synthetic other', NULL, 1, '');";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_devices_say_what_and_whether() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OTHER: &str = "9a0e0000-0000-4000-8000-000000000074";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, DEVICES] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Device%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Device%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Device.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's, each saying whether it is still there
    // (FH7.114, FH7.116).
    let (status, body) = fhir_get(&app, vera, "/Device").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let said: Vec<(&str, &str)> = body["entry"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| {
            let resource = &e["resource"];
            (
                resource["deviceName"][0]["name"].as_str().expect("name"),
                resource["status"].as_str().expect("status"),
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            ("Synthetic in place", "active"),
            ("Synthetic removed", "inactive"),
            ("Synthetic mistake", "entered-in-error"),
        ]
    );
    let (status, _) = fhir_get(&app, vera, &format!("/Device/{OTHER}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's");

    forget_client(&pool, &client).await;
    for sql in [
        "DELETE FROM lists WHERE id BETWEEN 9470 AND 9479",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const SAMPLES: &str = "
DELETE FROM procedure_specimen WHERE procedure_specimen_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order WHERE procedure_order_id BETWEEN 9470 AND 9479;
INSERT INTO procedure_order (procedure_order_id, patient_id, activity) VALUES
  (9470, 9470, 1), (9471, 9470, 0), (9472, 9471, 1);
INSERT INTO procedure_specimen (procedure_specimen_id, uuid, procedure_order_id, procedure_order_seq, deleted) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000081', 9470, 1, 0),
  (9471, '9a0e0000-0000-4000-8000-000000000082', 9470, 1, 1),
  (9472, '9a0e0000-0000-4000-8000-000000000083', 9471, 1, 0),
  (9473, '9a0e0000-0000-4000-8000-000000000084', 9472, 1, 0);";

const SAMPLES_GONE: &str = "
DELETE FROM procedure_specimen WHERE procedure_specimen_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order WHERE procedure_order_id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_specimens_are_ones_own() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, SAMPLES] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Specimen%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Specimen%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Specimen.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's, and neither a deleted one nor one of a
    // deleted order (FH7.118, FH7.120).
    let (status, body) = fhir_get(&app, vera, "/Specimen").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ["9a0e0000-0000-4000-8000-000000000081"]);
    for hidden in ["82", "83", "84"] {
        let path = format!("/Specimen/9a0e0000-0000-4000-8000-0000000000{hidden}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }

    forget_client(&pool, &client).await;
    for sql in [SAMPLES_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const ORDERED: &str = "
DELETE FROM procedure_order_code WHERE procedure_order_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order WHERE procedure_order_id BETWEEN 9470 AND 9479;
INSERT INTO procedure_order (procedure_order_id, uuid, patient_id, encounter_id, activity) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000091', 9470, 0, 1),
  (9471, '9a0e0000-0000-4000-8000-000000000092', 9470, 0, 0),
  (9472, '9a0e0000-0000-4000-8000-000000000093', 9471, 0, 1);
INSERT INTO procedure_order_code (procedure_order_id, procedure_order_seq, procedure_name) VALUES
  (9470, 1, 'Synthetic first test'), (9470, 2, 'Synthetic second test');";

const ORDERED_GONE: &str = "
DELETE FROM procedure_order_code WHERE procedure_order_id BETWEEN 9470 AND 9479;
DELETE FROM procedure_order WHERE procedure_order_id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_service_requests_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-000000000091";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, ORDERED] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-ServiceRequest%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-ServiceRequest%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/ServiceRequest.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's, not a deleted one, and every test of the
    // order (FH7.122, FH7.124).
    let (status, body) = fhir_get(&app, vera, "/ServiceRequest").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), [OWN]);
    let own = &body["entry"][0]["resource"];
    assert_eq!(own["code"]["text"], "Synthetic first test", "{body}");
    assert_eq!(own["orderDetail"][0]["text"], "Synthetic second test");
    assert!(own.get("authoredOn").is_none(), "no date: {body}");
    for hidden in ["92", "93"] {
        let path = format!("/ServiceRequest/9a0e0000-0000-4000-8000-0000000000{hidden}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }

    // A sensitive encounter hides its order from staff who may not see it.
    sqlx::raw_sql(
        "UPDATE procedure_order SET encounter_id = 94702 WHERE procedure_order_id = 9470",
    )
    .execute(&pool)
    .await
    .expect("sensitive");
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FServiceRequest.crus").await;
    let (status, body) = fhir_get(&app, &staff, &format!("/ServiceRequest/{OWN}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    forget_staff(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [ORDERED_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const REFERRED: &str = "
DELETE FROM task WHERE id BETWEEN 9470 AND 9479;
DELETE FROM lbt_data WHERE form_id BETWEEN 9470 AND 9479;
DELETE FROM transactions WHERE id BETWEEN 9470 AND 9479;
UPDATE users SET uuid = '9a0e0000-0000-4000-8000-0000000000a9' WHERE id = 9450;
INSERT INTO transactions (id, uuid, title, pid) VALUES
  (9470, '9a0e0000-0000-4000-8000-0000000000e1', 'LBTref', 9470),
  (9471, '9a0e0000-0000-4000-8000-0000000000e2', 'LBTref', 9470),
  (9472, '9a0e0000-0000-4000-8000-0000000000e3', 'LBTref', 9470),
  (9473, '9a0e0000-0000-4000-8000-0000000000e4', 'LBTref', 9471),
  (9474, '9a0e0000-0000-4000-8000-0000000000e5', 'LBTptreq', 9470);
INSERT INTO lbt_data (form_id, field_id, field_value) VALUES
  (9470, 'refer_to', '9450'), (9471, 'refer_to', '9450'), (9472, 'refer_to', '9450'),
  (9470, 'refer_date', 'soon'), (9470, 'refer_related_code', 'Synthetic words');
INSERT INTO task (id, status, status_reason, code, focus_type, focus_uuid, owner_uuid) VALUES
  (9470, 'rejected', NULL, 'fulfill', 'ServiceRequest', '9a0e0000-0000-4000-8000-0000000000e1',
   '9a0e0000-0000-4000-8000-0000000000a9'),
  (9471, 'cancelled', 'The referral was deleted.', 'fulfill', 'ServiceRequest',
   '9a0e0000-0000-4000-8000-0000000000e2', '9a0e0000-0000-4000-8000-0000000000a9'),
  (9472, 'completed', NULL, 'fulfill', 'ServiceRequest', '9a0e0000-0000-4000-8000-0000000000e3',
   '9a0e0000-0000-4000-8000-0000000000a9');";

const REFERRED_GONE: &str = "
DELETE FROM task WHERE id BETWEEN 9470 AND 9479;
DELETE FROM lbt_data WHERE form_id BETWEEN 9470 AND 9479;
DELETE FROM transactions WHERE id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_referrals_say_what_became_of_them() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, REFERRED] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-ServiceRequest%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-ServiceRequest%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/ServiceRequest.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's referrals, and no other transaction
    // (FH7.122, FH7.126). A rejected one is not active (FH7.127); a task that
    // OpenEMR set aside does not count.
    let (status, body) = fhir_get(&app, vera, "/ServiceRequest").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let said: Vec<&str> = body["entry"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| e["resource"]["status"].as_str().expect("status"))
        .collect();
    assert_eq!(said, ["revoked", "active", "completed"], "{body}");
    let first = &body["entry"][0]["resource"];
    assert_eq!(first["code"]["text"], "Synthetic words", "{body}");
    assert!(first.get("authoredOn").is_none(), "no date: {body}");
    let other = "/ServiceRequest/9a0e0000-0000-4000-8000-0000000000e4";
    let (status, _) = fhir_get(&app, vera, other).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's");

    forget_client(&pool, &client).await;
    for sql in [REFERRED_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const NOTED: &str = "
DELETE FROM form_clinical_notes WHERE id BETWEEN 9470 AND 9479;
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;
INSERT INTO form_clinical_notes (id, uuid, form_id, pid, activity, description, clinical_notes_category) VALUES
  (9470, '9a0e0000-0000-4000-8000-0000000001a1', 9470, 9470, 1, 'Synthetic own', 'RADIÓLOGY'),
  (9471, '9a0e0000-0000-4000-8000-0000000001a2', 9471, 9470, 1, 'Synthetic deleted', 'radiology'),
  (9472, '9a0e0000-0000-4000-8000-0000000001a3', 9472, 9470, 0, 'Synthetic inactive', 'radiology'),
  (9473, '9a0e0000-0000-4000-8000-0000000001a4', 9473, 9470, 1, 'Synthetic secret', 'radiology'),
  (9474, '9a0e0000-0000-4000-8000-0000000001a5', 9474, 9471, 1, 'Synthetic other', 'radiology');
INSERT INTO forms (id, form_id, pid, encounter, deleted, formdir) VALUES
  (9470, 9470, 9470, 94701, 0, 'CLÍNICAL_NOTES'),
  (9471, 9471, 9470, 94701, 1, 'clinical_notes'),
  (9472, 9472, 9470, 94701, 0, 'clinical_notes'),
  (9473, 9473, 9470, 94702, 0, 'clinical_notes'),
  (9474, 9474, 9471, 94711, 0, 'clinical_notes');
UPDATE form_clinical_notes SET code = 'LÓINC:51848-0 ' WHERE id IN (9470, 9471, 9472, 9474);";

const NOTED_GONE: &str = "
DELETE FROM form_clinical_notes WHERE id BETWEEN 9470 AND 9479;
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_note_reports_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-0000000001a1";
    const SECRET: &str = "9a0e0000-0000-4000-8000-0000000001a4";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, NOTED] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-DiagnosticReport%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-DiagnosticReport%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/DiagnosticReport.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // The token's patient's notes, not a deleted or inactive one (FH7.130).
    let (status, body) = fhir_get(&app, vera, "/DiagnosticReport?category=LP29684-5").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), [OWN, SECRET]);
    // FH7.128, FH7.327. The category and the first code both route to
    // notes. Only the current note of this patient matches the code.
    for query in ["category=lp29684-5&code=51848-0", "code=51848-0"] {
        let path = format!("/DiagnosticReport?{query}");
        let (status, body) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(bundled(&body), [OWN], "{path}");
    }
    for hidden in ["a2", "a3", "a5"] {
        let path = format!("/DiagnosticReport/9a0e0000-0000-4000-8000-0000000001{hidden}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }
    let (status, _) = fhir_get(&app, vera, "/DiagnosticReport?category=nonsense").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);

    // A sensitive encounter hides its note from staff who may not see it.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FDiagnosticReport.crus").await;
    let search = format!("/DiagnosticReport?category=LP29684-5&patient={VERA}");
    let (status, body) = fhir_get(&app, &staff, &search).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), [OWN]);

    forget_staff(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [NOTED_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_note_documents_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    // The same notes, with no category or one without a code.
    let uncategorised = "UPDATE form_clinical_notes SET clinical_notes_category = \
        CASE id WHEN 9470 THEN 'synthetic_uncoded' ELSE '' END WHERE id BETWEEN 9470 AND 9479";
    for sql in [VISITS_GONE, VISITS, NOTED, uncategorised] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-DocumentReference%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-DocumentReference%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/DocumentReference.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // The token's patient's notes, not a deleted or inactive one (FH7.134).
    let (status, body) = fhir_get(&app, vera, "/DocumentReference?category=clinical-note").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        bundled(&body),
        [
            "9a0e0000-0000-4000-8000-0000000001a4",
            "9a0e0000-0000-4000-8000-0000000001a1"
        ]
    );
    for hidden in ["a2", "a3", "a5"] {
        let path = format!("/DocumentReference/9a0e0000-0000-4000-8000-0000000001{hidden}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }
    // FH7.328. The same type filter applies when there is no report code.
    let (status, body) = fhir_get(&app, vera, "/DocumentReference?type=51848-0").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ["9a0e0000-0000-4000-8000-0000000001a1"]);
    // A category not built is refused rather than answered in part.
    let (status, _) = fhir_get(&app, vera, "/DocumentReference?category=advance-directive").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);

    forget_client(&pool, &client).await;
    for sql in [NOTED_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const FILED: &str = "
DELETE FROM categories_to_documents WHERE document_id BETWEEN 9470 AND 9479;
DELETE FROM documents WHERE id BETWEEN 9470 AND 9479;
DELETE FROM categories WHERE id = 9470;
INSERT INTO categories (id, name, parent, lft, rght, aco_spec) VALUES
  (9470, 'Synthetic guarded', 1, 9470, 9471, 'admin|super');
INSERT INTO documents (id, uuid, type, url, path_depth, foreign_id, name, mimetype, deleted, date_expires, revision, owner)
SELECT n, ('9a0e0000-0000-4000-8000-0000000002' || lpad((n - 9469)::text, 2, '0'))::uuid, 'file_url',
  'file:///synthetic/documents/9470/file-' || n, 1,
  CASE n WHEN 9475 THEN 9471 ELSE 9470 END, 'synthetic.txt', 'text/plain',
  CASE n WHEN 9472 THEN 1 ELSE 0 END,
  CASE n WHEN 9473 THEN TIMESTAMP '2020-01-01' END, CURRENT_TIMESTAMP, 1
FROM generate_series(9470, 9475) AS n;
INSERT INTO categories_to_documents (category_id, document_id) VALUES (9470, 9471);";

const FILED_GONE: &str = "
DELETE FROM categories_to_documents WHERE document_id BETWEEN 9470 AND 9479;
DELETE FROM documents WHERE id BETWEEN 9470 AND 9479;
DELETE FROM categories WHERE id = 9470;
DELETE FROM gacl_aco_map WHERE section_value = 'admin' AND value = 'users' AND acl_id IN
  (SELECT acl_id FROM gacl_aro_groups_map WHERE group_id = 12);";

/// The status and body of a file's download.
async fn downloaded(app: &axum::Router, token: &str, number: u8) -> (StatusCode, Vec<u8>) {
    use tower::ServiceExt as _;
    let uri = format!("/apis/default/fhir/Binary/9a0e0000-0000-4000-8000-0000000002{number:02}");
    let request = axum::http::Request::get(uri)
        .header("authorization", format!("Bearer {token}"))
        .body(axum::body::Body::empty())
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("body");
    (status, body.to_vec())
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_filed_documents_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    // The verifier's NPI, before any token names them.
    let verifier = "UPDATE users SET npi = '1000000001' WHERE id = 9450";
    for sql in [FILED_GONE, VISITS_GONE, VISITS, FILED, verifier] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    // Every file but one is there.
    let folder = live.site.path().join("documents/9470");
    std::fs::create_dir_all(&folder).expect("folder");
    for number in [9470, 9471, 9472, 9473, 9475] {
        std::fs::write(folder.join(format!("file-{number}")), "Synthetic").expect("file");
    }
    let grants = "&grant%5Bpatient-DocumentReference%5D%5Bactions%5D%5B%5D=s\
                  &grant%5Bpatient-Binary%5D%5Bactions%5D%5B%5D=r";
    let scope = "openid launch/patient patient/Patient.rs patient/DocumentReference.s \
                 patient/Binary.r";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // The token's patient's, not a deleted or expired one (FH7.136).
    let (status, body) = fhir_get(&app, vera, "/DocumentReference").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let own = ["01", "02", "05"].map(|n| format!("9a0e0000-0000-4000-8000-0000000002{n}"));
    assert_eq!(bundled(&body), own);
    assert_eq!(
        downloaded(&app, vera, 1).await,
        (StatusCode::OK, b"Synthetic".to_vec())
    );
    // Deleted, expired, unreadable and another's give nothing (FH7.138).
    for number in [3, 4, 5, 6] {
        let (status, body) = downloaded(&app, vera, number).await;
        assert_eq!((status, body.len()), (StatusCode::NOT_FOUND, 0), "{number}");
    }

    // A verification counts only for a directive unchanged since (FH7.141).
    let directives = "
        INSERT INTO categories_to_documents (category_id, document_id) VALUES (9, 9470), (7, 9474);
        UPDATE documents SET date = '2020-01-01', revision = '2020-01-01' WHERE id = 9470;
        UPDATE documents SET date = '2022-01-01' WHERE id = 9474;
        UPDATE patient_data SET ad_reviewed = '2021-01-01', advance_directive_user_authenticator = 9450
          WHERE pid = 9470;";
    sqlx::raw_sql(directives)
        .execute(&pool)
        .await
        .expect("directives");
    let (status, body) = fhir_get(&app, vera, "/DocumentReference?category=42348-3").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let attested: Vec<(&str, bool)> = body["entry"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| {
            let resource = &e["resource"];
            let kind = resource["type"]["coding"][0]["code"]
                .as_str()
                .expect("kind");
            (kind, resource.get("authenticator").is_some())
        })
        .collect();
    assert_eq!(attested, [("84095-9", false), ("86533-7", true)], "{body}");

    // Staff need the access of the category a file is filed in.
    for sql in [
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)",
        "INSERT INTO gacl_aco_map (acl_id, section_value, value) \
           SELECT acl_id, 'admin', 'users' FROM gacl_aro_groups_map WHERE group_id = 12 \
           ORDER BY acl_id LIMIT 1",
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("physician");
    }
    let (id, staff) = api_token(&live, "openid%20user%2FBinary.r").await;
    assert_eq!(downloaded(&app, &staff, 1).await.0, StatusCode::OK);
    let (status, body) = downloaded(&app, &staff, 2).await;
    assert_eq!((status, body.len()), (StatusCode::UNAUTHORIZED, 0));

    // That they are on file is observed of this patient alone (FH7.153); the
    // do not resuscitate order is among them (FH7.154).
    let (watcher, observer) = api_token(&live, "openid%20user%2FObservation.crus").await;
    let search = format!("/Observation?category=observation-adi-documentation&patient={VERA}");
    let (status, body) = fhir_get(&app, &observer, &search).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut codes: Vec<&str> = body["entry"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| {
            e["resource"]["code"]["coding"][0]["code"]
                .as_str()
                .expect("code")
        })
        .collect();
    codes.sort_unstable();
    assert_eq!(codes, ["75320-2", "78823-2"], "{body}");
    forget_staff(&pool, &watcher).await;

    forget_staff(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [FILED_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const ENTERED: &str = "
DELETE FROM form_observation WHERE id BETWEEN 9470 AND 9479;
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;
INSERT INTO form_observation (id, uuid, form_id, pid, activity, code, ob_type, ob_value) VALUES
  (9470, '9a0e0000-0000-4000-8000-0000000003a1', 9470, 9470, 1, '8716-3', 'laboratory', 'own'),
  (9471, '9a0e0000-0000-4000-8000-0000000003a2', 9471, 9470, 1, '8716-3', 'laboratory', 'deleted form'),
  (9472, '9a0e0000-0000-4000-8000-0000000003a3', 9470, 9470, 0, '8716-3', 'laboratory', 'inactive'),
  (9473, '9a0e0000-0000-4000-8000-0000000003a4', 9473, 9471, 1, '8716-3', 'laboratory', 'other'),
  (9474, '9a0e0000-0000-4000-8000-0000000003a5', 9470, 9470, 1, '8716-3', 'exam', 'out of scope');
INSERT INTO forms (id, form_id, pid, deleted, formdir) VALUES
  (9470, 9470, 9470, 0, 'observation'),
  (9471, 9471, 9470, 1, 'observation'),
  (9473, 9473, 9471, 0, 'observation');";

const ENTERED_GONE: &str = "
DELETE FROM form_history_sdoh WHERE id BETWEEN 9470 AND 9479;
DELETE FROM employer_data WHERE id BETWEEN 9470 AND 9479;
DELETE FROM patient_treatment_intervention_preferences WHERE id BETWEEN 9470 AND 9479;
DELETE FROM form_observation WHERE id BETWEEN 9470 AND 9479;
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_observation_entries_are_limited() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-0000000003a1";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, ENTERED] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let lab =
        form_encode_test("http://terminology.hl7.org/CodeSystem/observation-category|laboratory");
    let grants = format!(
        "&grant%5Bpatient-Observation%5D%5Bactions%5D%5B%5D=r\
         &grant%5Bpatient-Observation%5D%5Bactions%5D%5B%5D=s\
         &grant%5Bpatient-Observation%5D%5Bcategories%5D%5B%5D={lab}"
    );
    let scope = "openid launch/patient patient/Patient.rs patient/Observation.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // The token's patient's, not inactive or of a deleted form (FH7.142), and
    // nothing outside the category its scope is limited to (FH7.43).
    let (status, body) = fhir_get(&app, vera, "/Observation?category=laboratory").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), [OWN]);
    let (status, _) = fhir_get(&app, vera, &format!("/Observation/{OWN}")).await;
    assert_eq!(status, StatusCode::OK, "read by id");
    for hidden in ["a2", "a3", "a4", "a5"] {
        let path = format!("/Observation/9a0e0000-0000-4000-8000-0000000003{hidden}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }
    let (_, body) = fhir_get(&app, vera, "/Observation?category=exam").await;
    assert_eq!(bundled(&body), Vec::<&str>::new(), "out of scope: {body}");
    let (status, _) = fhir_get(&app, vera, "/Observation?category=sdoh").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    // Nor a preference, which the scope's category does not take in (FH7.145).
    let wishes = "
        DELETE FROM patient_treatment_intervention_preferences WHERE id BETWEEN 9470 AND 9479;
        INSERT INTO patient_treatment_intervention_preferences
          (id, uuid, patient_id, observation_code, value_type, value_boolean) VALUES
          (9470, '9a0e0000-0000-4000-8000-0000000003b1', 9470, '81329-5', 'boolean', 0),
          (9471, '9a0e0000-0000-4000-8000-0000000003b2', 9471, '81329-5', 'boolean', 1);";
    sqlx::raw_sql(wishes).execute(&pool).await.expect("wishes");
    let (status, _) = fhir_get(
        &app,
        vera,
        "/Observation/9a0e0000-0000-4000-8000-0000000003b1",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "out of scope");
    let (id, staff) = api_token(&live, "openid%20user%2FObservation.crus").await;
    let search = format!("/Observation?category=treatment-intervention-preference&patient={VERA}");
    let (status, body) = fhir_get(&app, &staff, &search).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ["9a0e0000-0000-4000-8000-0000000003b1"]);
    assert_eq!(
        body["entry"][0]["resource"]["valueBoolean"], false,
        "{body}"
    );
    // Work and orientation are social history: another patient's are not
    // reached, nor either by a scope limited to laboratory (FH7.148).
    let private = "
        UPDATE patient_data SET sexual_orientation = '20430005' WHERE pid IN (9470, 9471);
        DELETE FROM employer_data WHERE id BETWEEN 9470 AND 9479;
        INSERT INTO employer_data (id, uuid, pid, occupation) VALUES
          (9470, '9a0e0000-0000-4000-8000-0000000003c1', 9470, 'synthetic'),
          (9471, '9a0e0000-0000-4000-8000-0000000003c2', 9471, 'synthetic');";
    sqlx::raw_sql(private)
        .execute(&pool)
        .await
        .expect("private");
    let (_, body) = fhir_get(&app, vera, "/Observation?code=11341-5,76690-7").await;
    assert_eq!(bundled(&body), Vec::<&str>::new(), "out of scope: {body}");
    let search = format!("/Observation?code=11341-5&patient={VERA}");
    let (_, body) = fhir_get(&app, &staff, &search).await;
    assert_eq!(bundled(&body), ["9a0e0000-0000-4000-8000-0000000003c1"]);
    let search = format!("/Observation?code=76690-7&patient={VERA}");
    let (_, body) = fhir_get(&app, &staff, &search).await;
    assert_eq!(bundled(&body).len(), 1, "{body}");
    // Pregnancy, too: only this patient's (FH7.151).
    let screened = "
        DELETE FROM form_history_sdoh WHERE id BETWEEN 9470 AND 9479;
        INSERT INTO form_history_sdoh (id, uuid, pid, pregnancy_status) VALUES
          (9470, '9a0e0000-0000-4000-8000-0000000003d1', 9470, 'pregnant'),
          (9471, '9a0e0000-0000-4000-8000-0000000003d2', 9471, 'pregnant');";
    sqlx::raw_sql(screened)
        .execute(&pool)
        .await
        .expect("screened");
    let (_, body) = fhir_get(&app, vera, "/Observation?code=82810-3").await;
    assert_eq!(bundled(&body), Vec::<&str>::new(), "out of scope: {body}");
    let search = format!("/Observation?code=82810-3&patient={VERA}");
    let (_, body) = fhir_get(&app, &staff, &search).await;
    assert_eq!(bundled(&body).len(), 1, "{body}");
    found_by_id(&app, &staff, VERA).await;
    forget_staff(&pool, &id).await;

    forget_client(&pool, &client).await;
    for sql in [ENTERED_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

/// Each social history observation of `patient` is found by its id alone, and
/// only it (`FH7.61`).
async fn found_by_id(app: &axum::Router, token: &str, patient: &str) {
    for code in ["11341-5", "76690-7", "82810-3"] {
        let search = format!("/Observation?code={code}&patient={patient}");
        let (_, body) = fhir_get(app, token, &search).await;
        let id = bundled(&body)[0].to_owned();
        let (_, body) = fhir_get(app, token, &format!("/Observation?_id={id}")).await;
        assert_eq!(bundled(&body), [id.as_str()], "{code}: {body}");
    }
}

const PRESSURES: &str = "
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;
DELETE FROM form_vitals WHERE id BETWEEN 9470 AND 9479;
INSERT INTO form_vitals (id, pid, date, bps, bpd) VALUES
  (9470, 9470, LOCALTIMESTAMP - interval '1 hour', '120', '80'),
  (9471, 9470, LOCALTIMESTAMP - interval '2 hours', '130', '90'),
  (9472, 9470, LOCALTIMESTAMP - interval '3 hours', '200', '150'),
  (9473, 9470, LOCALTIMESTAMP - interval '4 hours', '0', '0'),
  (9474, 9471, LOCALTIMESTAMP - interval '1 hour', '180', '110');
INSERT INTO forms (id, form_id, pid, encounter, deleted, formdir) VALUES
  (9470, 9470, 9470, 94701, 0, 'vitals'),
  (9471, 9471, 9470, 94701, 0, 'vitals'),
  (9472, 9472, 9470, 94701, 1, 'vitals'),
  (9473, 9473, 9470, 94701, 0, 'vitals'),
  (9474, 9474, 9471, 94711, 0, 'vitals');";

const PRESSURES_GONE: &str = "
DELETE FROM forms WHERE id BETWEEN 9470 AND 9479;
DELETE FROM form_vitals WHERE id BETWEEN 9470 AND 9479;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_average_pressures_are_of_real_readings() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PRESSURES_GONE, VISITS_GONE, VISITS, PRESSURES] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FObservation.crus").await;

    // The last five, the last three days' and the encounter's, of the two
    // real readings of this patient alone (FH7.155, FH7.157).
    let search = format!("/Observation?code=96607-7&patient={VERA}");
    let (status, body) = fhir_get(&app, &staff, &search).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let entries = body["entry"].as_array().expect("entries");
    assert_eq!(entries.len(), 3, "{body}");
    for entry in entries {
        let resource = &entry["resource"];
        assert_eq!(resource["component"][0]["valueQuantity"]["value"], 125.0);
        assert_eq!(resource["component"][1]["valueQuantity"]["value"], 85.0);
        assert_eq!(resource["derivedFrom"].as_array().map(Vec::len), Some(2));
    }
    // Each is read again by the id it was given.
    for one in bundled(&body) {
        let (status, read) = fhir_get(&app, &staff, &format!("/Observation/{one}")).await;
        assert_eq!(status, StatusCode::OK, "{read}");
        assert_eq!(read["component"][0]["valueQuantity"]["value"], 125.0);
    }
    // A sensitive encounter's readings are not averaged for one who may not
    // see them.
    let hide = "UPDATE forms SET encounter = 94702 WHERE id = 9471";
    sqlx::raw_sql(hide).execute(&pool).await.expect("sensitive");
    let (_, body) = fhir_get(&app, &staff, &search).await;
    let systolic: Vec<f64> = body["entry"]
        .as_array()
        .expect("entries")
        .iter()
        .filter_map(|e| e["resource"]["component"][0]["valueQuantity"]["value"].as_f64())
        .collect();
    assert_eq!(systolic, [120.0, 120.0, 120.0], "{body}");

    forget_staff(&pool, &id).await;
    for sql in [PRESSURES_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const POLICIES: &str = "
DELETE FROM insurance_data WHERE id BETWEEN 9470 AND 9479;
DELETE FROM insurance_companies WHERE id = 9470;
INSERT INTO insurance_companies (id, name) VALUES (9470, 'Synthetic Insurer');
INSERT INTO insurance_data (id, uuid, pid, provider, type, date_end, subscriber_ss) VALUES
  (9470, '9a0e0000-0000-4000-8000-0000000004a1', 9470, '9470', 'primary', '2020-01-01', '000-00-0000'),
  (9471, '9a0e0000-0000-4000-8000-0000000004a2', 9471, '9470', 'primary', NULL, NULL),
  (9472, '9a0e0000-0000-4000-8000-0000000004a3', 9470, '999999', 'secondary', NULL, NULL);";

const POLICIES_GONE: &str = "
DELETE FROM insurance_data WHERE id BETWEEN 9470 AND 9479;
DELETE FROM insurance_companies WHERE id = 9470;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_coverage_is_ones_own() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, POLICIES_GONE, POLICIES] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Coverage%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Coverage%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Coverage.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's, with an insurer; an ended one says so
    // though it has no start, and nothing of the subscriber is sent
    // (FH7.158-FH7.160).
    let (status, body) = fhir_get(&app, vera, "/Coverage").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ["9a0e0000-0000-4000-8000-0000000004a1"]);
    assert_eq!(
        body["entry"][0]["resource"]["status"], "cancelled",
        "{body}"
    );
    assert!(!body.to_string().contains("000-00-0000"), "{body}");
    for hidden in ["a2", "a3"] {
        let path = format!("/Coverage/9a0e0000-0000-4000-8000-0000000004{hidden}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }

    forget_client(&pool, &client).await;
    for sql in [POLICIES_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const BOOKED: &str = "
DELETE FROM openemr_postcalendar_events WHERE pc_eid BETWEEN 9470 AND 9479;
INSERT INTO openemr_postcalendar_events (pc_eid, uuid, pc_pid, pc_eventdate, pc_apptstatus, pc_hometext, pc_multiple) VALUES
  (9470, '9a0e0000-0000-4000-8000-0000000005a1', '9470', '2025-03-10', 'x', 'Synthetic private note', 0),
  (9471, '9a0e0000-0000-4000-8000-0000000005a2', '9471', '2025-03-10', '-', NULL, 0),
  (9472, '9a0e0000-0000-4000-8000-0000000005a3', '', '2025-03-10', '-', NULL, 0);";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_appointments_are_ones_own() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, BOOKED] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Appointment%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Appointment%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Appointment.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Only the token's patient's, saying it was cancelled, without the
    // comment (FH7.162, FH7.163).
    let (status, body) = fhir_get(&app, vera, "/Appointment?date=2025-03-10").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ["9a0e0000-0000-4000-8000-0000000005a1"]);
    assert_eq!(
        body["entry"][0]["resource"]["status"], "cancelled",
        "{body}"
    );
    assert!(!body.to_string().contains("private note"), "{body}");
    for hidden in ["a2", "a3"] {
        let path = format!("/Appointment/9a0e0000-0000-4000-8000-0000000005{hidden}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }

    forget_client(&pool, &client).await;
    for sql in [
        "DELETE FROM openemr_postcalendar_events WHERE pc_eid BETWEEN 9470 AND 9479",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_provenance_shows_no_more_than_its_target() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-0000000006a1";
    const OTHER: &str = "9a0e0000-0000-4000-8000-0000000006a2";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let allergies = "
        UPDATE facility SET primary_business_entity = 1 WHERE id = 9470;
        DELETE FROM lists WHERE id BETWEEN 9470 AND 9479;
        INSERT INTO lists (id, uuid, pid, type, title) VALUES
          (9470, '9a0e0000-0000-4000-8000-0000000006a1', 9470, 'allergy', 'Synthetic own'),
          (9471, '9a0e0000-0000-4000-8000-0000000006a2', 9471, 'allergy', 'Synthetic other');";
    for sql in [VISITS_GONE, VISITS, allergies] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Provenance%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Provenance%5D%5Bactions%5D%5B%5D=s\
                  &grant%5Bpatient-AllergyIntolerance%5D%5Bactions%5D%5B%5D=r";
    let scope = "openid launch/patient patient/Patient.rs patient/Provenance.rs \
                 patient/AllergyIntolerance.r";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // Of one's own record, by either spelling of the id (FH7.166).
    for key in [
        format!("AllergyIntolerance-PSK-{OWN}"),
        format!("AllergyIntolerance:{OWN}"),
    ] {
        let (status, body) = fhir_get(&app, vera, &format!("/Provenance/{key}")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body["target"][0]["reference"],
            format!("AllergyIntolerance/{OWN}")
        );
    }
    // Not of another patient's, nor of a kind of record the token cannot
    // read (FH7.167).
    let path = format!("/Provenance/AllergyIntolerance-PSK-{OTHER}");
    let (status, _) = fhir_get(&app, vera, &path).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another patient's");
    let (status, _) = fhir_get(&app, vera, "/Provenance/Condition-PSK-x").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "no scope for the target");
    let path =
        format!("/Provenance?_id=AllergyIntolerance-PSK-{OWN},AllergyIntolerance-PSK-{OTHER}");
    let (status, body) = fhir_get(&app, vera, &path).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), [format!("AllergyIntolerance-PSK-{OWN}")]);
    let (status, _) = fhir_get(&app, vera, "/Provenance").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);

    forget_client(&pool, &client).await;
    for sql in [
        "DELETE FROM lists WHERE id BETWEEN 9470 AND 9479",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_searches_include_provenance_only_with_its_scope() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-0000000006a3";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let allergies = "
        UPDATE facility SET primary_business_entity = 1 WHERE id = 9470;
        DELETE FROM lists WHERE id BETWEEN 9480 AND 9489;
        INSERT INTO lists (id, uuid, pid, type, title) VALUES
          (9480, '9a0e0000-0000-4000-8000-0000000006a3', 9470, 'allergy', 'Synthetic own');";
    for sql in [VISITS_GONE, VISITS, allergies] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grant = |kind: &str| {
        format!(
            "&grant%5Bpatient-{kind}%5D%5Bactions%5D%5B%5D=r\
             &grant%5Bpatient-{kind}%5D%5Bactions%5D%5B%5D=s"
        )
    };
    let search = "/AllergyIntolerance?_revinclude=Provenance:target";
    let mut clients = Vec::new();

    // With the scope, each resource is followed by its provenance (FH7.308).
    let grants = [
        grant("Provenance"),
        grant("AllergyIntolerance"),
        grant("Observation"),
        format!(
            "&grant%5Bpatient-Observation%5D%5Bcategories%5D%5B%5D={}",
            openemr_server::authorize::form_encode(
                "http://terminology.hl7.org/CodeSystem/observation-category|laboratory"
            )
        ),
    ]
    .concat();
    let scope = "openid launch/patient patient/Patient.rs patient/Provenance.rs \
                 patient/AllergyIntolerance.rs patient/Observation.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    clients.push(client);
    let vera = tokens["access_token"].as_str().expect("token");
    let (status, body) = fhir_get(&app, vera, search).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        bundled(&body),
        [OWN.to_owned(), format!("AllergyIntolerance-PSK-{OWN}")]
    );
    assert_eq!(body["total"], 2);
    // A search OpenEMR pages in parts is paged whole, provenances with the
    // resources (FH7.310).
    let paged = format!("/Observation?patient={VERA}&_revinclude=Provenance:target&_count=1");
    let (status, body) = fhir_get(&app, vera, &paged).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["total"].as_u64().is_some_and(|n| n <= 1), "{body}");

    // Without it, the search is answered as if none was asked for.
    let grants = grant("AllergyIntolerance");
    let scope = "openid launch/patient patient/Patient.rs patient/AllergyIntolerance.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, &grants).await;
    clients.push(client);
    let vera = tokens["access_token"].as_str().expect("token");
    let (status, body) = fhir_get(&app, vera, search).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), [OWN]);

    for client in &clients {
        forget_client(&pool, client).await;
    }
    for sql in [
        "DELETE FROM lists WHERE id BETWEEN 9480 AND 9489",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_patients_are_found_by_when_they_changed() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    // Changed at 10:00 UTC, kept in the server's time as OpenEMR keeps it.
    let changed = "UPDATE patient_data SET last_updated =
        ('2025-03-01 10:00:00+00'::timestamptz AT TIME ZONE current_setting('TimeZone'))
        WHERE id = 9470";
    for sql in [VISITS_GONE, VISITS, changed] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Patient%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Patient%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // A value's period runs from its first to its last instant, in the zone
    // it names (FH7.312).
    for (value, found) in [
        ("2025-03-01T10:00Z", true),
        ("gt2025-03-01T10:00Z", false),
        ("ge2025-03-01T10:00Z", true),
        ("lt2025-03-01T10:00:00.001Z", true),
        ("lt2025-03-01T10:00:00Z", false),
        ("eq2025-03-01T15:00%2B05:00", true),
        ("eq2025-03-01T10:00%2B05:00", false),
        ("ne2025-03-01T10:00Z", false),
        ("le2025-03-01T09:59:59.999Z", false),
        // A year and a zone at the ends of what the database has.
        ("0000-00-00", false),
        ("gt0000", true),
        ("lt9999-12-31T23:59:59-15:59", true),
    ] {
        let path = format!("/Patient?_lastUpdated={value}");
        let (status, body) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::OK, "{value}: {body}");
        let expected: &[&str] = if found { &[VERA] } else { &[] };
        assert_eq!(bundled(&body), expected, "{value}");
    }
    let path = "/Patient?_lastUpdated=2025-03-01T10:00%2B99:99";
    let (status, body) = fhir_get(&app, vera, path).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "no such zone: {body}");
    let (status, _) = fhir_get(&app, vera, "/Patient?_lastUpdated=2025-03").await;
    assert_eq!(status, StatusCode::OK);
    // A date is never searched as missing, as OpenEMR (FH7.321).
    let (status, body) = fhir_get(&app, vera, "/Patient?_lastUpdated:missing=true").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), Vec::<&str>::new());

    forget_client(&pool, &client).await;
    for sql in [VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_medications_hold_nothing_of_patients() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const DRUG: &str = "9a0e0000-0000-4000-8000-0000000007a1";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    // Another patient's prescription of the drug carries a code.
    let drug = "
        DELETE FROM prescriptions WHERE id = 9470;
        DELETE FROM drugs WHERE drug_id = 9470;
        INSERT INTO drugs (drug_id, uuid, name) VALUES
          (9470, '9a0e0000-0000-4000-8000-0000000007a1', 'Synthetic drug');
        INSERT INTO prescriptions (id, patient_id, drug_id, rxnorm_drugcode, txdate,
          usage_category_title, request_intent_title)
          VALUES (9470, 9471, 9470, '4444444', '2025-01-01', '', '');";
    for sql in [VISITS_GONE, VISITS, drug] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Medication%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Medication%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Medication.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    let (status, body) = fhir_get(&app, vera, &format!("/Medication/{DRUG}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["code"]["text"], "Synthetic drug");
    assert!(!body.to_string().contains("4444444"), "{body}");
    let (status, _) = fhir_get(&app, vera, "/Medication").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "not every drug");

    forget_client(&pool, &client).await;
    for sql in [
        "DELETE FROM prescriptions WHERE id = 9470; DELETE FROM drugs WHERE drug_id = 9470",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_dispenses_stay_with_their_patient() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-0000000008a1";
    const OTHER: &str = "9a0e0000-0000-4000-8000-0000000008a2";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    // The patient's own sale names the other patient's prescription.
    let sales = "
        DELETE FROM prescriptions WHERE id = 9470;
        DELETE FROM drug_sales WHERE sale_id IN (9470, 9471);
        INSERT INTO prescriptions (id, patient_id, dosage, drug_dosage_instructions, txdate,
          usage_category_title, request_intent_title)
          VALUES (9470, 9471, '1', 'Synthetic secret', '2025-01-01', '', '');
        INSERT INTO drug_sales (sale_id, uuid, drug_id, inventory_id, prescription_id, pid,
          sale_date, quantity) VALUES
          (9470, '9a0e0000-0000-4000-8000-0000000008a1', 0, 0, 9470, 9470, '2025-01-02', 1),
          (9471, '9a0e0000-0000-4000-8000-0000000008a2', 0, 0, 0, 9471, '2025-01-03', 1);";
    for sql in [VISITS_GONE, VISITS, sales] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-MedicationDispense%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-MedicationDispense%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/MedicationDispense.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    let (status, body) = fhir_get(&app, vera, &format!("/MedicationDispense/{OWN}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.get("authorizingPrescription").is_none(), "{body}");
    assert!(!body.to_string().contains("Synthetic secret"), "{body}");
    let (status, _) = fhir_get(&app, vera, &format!("/MedicationDispense/{OTHER}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for query in ["", "?patient=9a0e0000-0000-4000-8000-0000000000bb"] {
        let (status, body) = fhir_get(&app, vera, &format!("/MedicationDispense{query}")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(!body.to_string().contains(OTHER), "{body}");
    }

    forget_client(&pool, &client).await;
    for sql in [
        "DELETE FROM prescriptions WHERE id = 9470; \
         DELETE FROM drug_sales WHERE sale_id IN (9470, 9471)",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_person_without_the_directory_right() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::raw_sql(
        "DELETE FROM users WHERE id = 9470; \
         INSERT INTO users (id, uuid, username, fname, lname) VALUES \
           (9470, '9a0e0000-0000-4000-8000-0000000009a1', '', 'Other', 'Synthetic')",
    )
    .execute(&pool)
    .await
    .expect("fixture");
    let (client, token) = api_token(&live, "openid%20user%2FPerson.rs").await;
    let own: String = sqlx::query_scalar("SELECT uuid::text FROM users WHERE id = 9450")
        .fetch_one(&pool)
        .await
        .expect("uuid");

    let (status, body) = fhir_get(&app, &token, &format!("/Person/{own}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], own.as_str());
    for path in ["/Person/9a0e0000-0000-4000-8000-0000000009a1", "/Person"] {
        let (status, body) = fhir_get(&app, &token, path).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
    }

    forget_client(&pool, &client).await;
    for sql in ["DELETE FROM users WHERE id = 9470", LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_groups_are_not_for_patients() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Group%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Group%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Group.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    for path in ["/Group", "/Group/9a0e0000-0000-4000-8000-0000000000bb"] {
        let (status, body) = fhir_get(&app, vera, path).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
    }

    forget_client(&pool, &client).await;
    for sql in [VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_tasks_stay_with_their_patient() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const OWN: &str = "9a0e0000-0000-4000-8000-0000000000b1";
    const OTHER: &str = "9a0e0000-0000-4000-8000-0000000000b2";
    const NONE: &str = "9a0e0000-0000-4000-8000-0000000000b3";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let tasks = "
        DELETE FROM task WHERE id BETWEEN 9470 AND 9479;
        INSERT INTO task (id, uuid, status, patient_id) VALUES
          (9470, '9a0e0000-0000-4000-8000-0000000000b1', 'requested', 9470),
          (9471, '9a0e0000-0000-4000-8000-0000000000b2', 'requested', 9471),
          (9472, '9a0e0000-0000-4000-8000-0000000000b3', 'requested', NULL);";
    for sql in [VISITS_GONE, VISITS, tasks] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Task%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Task%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Task.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    let (status, body) = fhir_get(&app, vera, &format!("/Task/{OWN}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for hidden in [OTHER, NONE] {
        let (status, _) = fhir_get(&app, vera, &format!("/Task/{hidden}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }
    for query in [
        "",
        "?status=requested",
        "?patient=9a0e0000-0000-4000-8000-0000000000bb",
    ] {
        let (status, body) = fhir_get(&app, vera, &format!("/Task{query}")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let found = bundled(&body);
        assert!(
            !found.contains(&OTHER) && !found.contains(&NONE),
            "{query}: {body}"
        );
        assert_eq!(found.contains(&OWN), !query.contains("patient="), "{query}");
    }

    forget_client(&pool, &client).await;
    for sql in [
        "DELETE FROM task WHERE id BETWEEN 9470 AND 9479",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

const PICTURES: &str = "
DELETE FROM categories_to_documents WHERE document_id BETWEEN 9470 AND 9479;
DELETE FROM documents WHERE id BETWEEN 9470 AND 9479;
DELETE FROM categories WHERE id = 9470;
INSERT INTO categories (id, name, parent, lft, rght, aco_spec) VALUES
  (9470, 'Synthetic guarded', 1, 9470, 9471, 'admin|super');
INSERT INTO documents (id, uuid, type, url, path_depth, foreign_id, name, mimetype, deleted, revision, owner) VALUES
  (9470, '9a0e0000-0000-4000-8000-000000000501', 'file_url', 'file:///s/1', 1, 9470, 'a.jpg', 'image/jpeg', 0, CURRENT_TIMESTAMP, 1),
  (9471, '9a0e0000-0000-4000-8000-000000000502', 'file_url', 'file:///s/2', 1, 9470, 'b.png', 'image/png', 0, CURRENT_TIMESTAMP, 1),
  (9472, '9a0e0000-0000-4000-8000-000000000503', 'file_url', 'file:///s/3', 1, 9470, 'c.txt', 'text/plain', 0, CURRENT_TIMESTAMP, 1),
  (9473, '9a0e0000-0000-4000-8000-000000000504', 'file_url', 'file:///s/4', 1, 9471, 'd.jpg', 'image/jpeg', 0, CURRENT_TIMESTAMP, 1),
  (9474, '9a0e0000-0000-4000-8000-000000000505', 'file_url', 'file:///s/5', 1, 9470, 'e.jpg', 'image/jpeg', 1, CURRENT_TIMESTAMP, 1);
INSERT INTO categories_to_documents (category_id, document_id) VALUES (9470, 9471);";

const PICTURES_GONE: &str = "
DELETE FROM categories_to_documents WHERE document_id BETWEEN 9470 AND 9479;
DELETE FROM documents WHERE id BETWEEN 9470 AND 9479;
DELETE FROM categories WHERE id = 9470;";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_media_stays_with_its_patient() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let ids = |n: &[u8]| -> Vec<String> {
        n.iter()
            .map(|n| format!("9a0e0000-0000-4000-8000-0000000005{n:02}"))
            .collect()
    };
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [PICTURES_GONE, VISITS_GONE, VISITS, PICTURES] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-Media%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-Media%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/Media.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // The token's patient's images and videos: no text, no deleted, no other.
    let (status, body) = fhir_get(&app, vera, "/Media").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ids(&[1, 2]));
    for hidden in [3, 4, 5] {
        let path = format!("/Media/9a0e0000-0000-4000-8000-0000000005{hidden:02}");
        let (status, _) = fhir_get(&app, vera, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    }

    // Staff see what their access to the categories allows.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FMedia.rs").await;
    let (status, body) = fhir_get(&app, &staff, "/Media").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ids(&[1, 4]), "not the guarded category's");
    let (status, _) = fhir_get(&app, &staff, "/Media/9a0e0000-0000-4000-8000-000000000502").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "guarded");

    forget_staff(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [PICTURES_GONE, VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_responses_stay_with_their_patient() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let ids = |n: &[u8]| -> Vec<String> {
        n.iter()
            .map(|n| format!("9a0e0000-0000-4000-8000-0000000006{n:02}"))
            .collect()
    };
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    // Of the patient: one plain, one made during a sensitive visit; another's.
    let answers = "
        DELETE FROM questionnaire_response WHERE id BETWEEN 9470 AND 9479;
        INSERT INTO questionnaire_response (id, uuid, patient_id, encounter, create_time, questionnaire_response) VALUES
          (9470, '9a0e0000-0000-4000-8000-000000000601', 9470, NULL, '2025-01-01 10:00:00', '{}'),
          (9471, '9a0e0000-0000-4000-8000-000000000602', 9470, 94702, '2025-01-02 10:00:00', '{}'),
          (9472, '9a0e0000-0000-4000-8000-000000000603', 9471, 94711, '2025-01-03 10:00:00', '{}'),
          (9473, '9a0e0000-0000-4000-8000-000000000604', 9470, 94711, '2025-01-04 10:00:00', '{}');";
    for sql in [VISITS_GONE, VISITS, answers] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-QuestionnaireResponse%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-QuestionnaireResponse%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/QuestionnaireResponse.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");

    // The patient's own, the sensitive one too, and never another's, even
    // where the answer names another patient's visit.
    let (status, body) = fhir_get(&app, vera, "/QuestionnaireResponse").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ids(&[4, 2, 1]));
    let (status, _) = fhir_get(
        &app,
        vera,
        "/QuestionnaireResponse/9a0e0000-0000-4000-8000-000000000603",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, body) = fhir_get(
        &app,
        vera,
        "/QuestionnaireResponse?patient=9a0e0000-0000-4000-8000-0000000000bb",
    )
    .await;
    assert_eq!(bundled(&body), Vec::<&str>::new(), "{body}");

    // Staff do not see what a sensitive visit holds.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FQuestionnaireResponse.rs").await;
    let (status, body) = fhir_get(&app, &staff, "/QuestionnaireResponse").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ids(&[4, 3, 1]), "not the sensitive visit's");

    forget_staff(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [
        "DELETE FROM questionnaire_response WHERE id BETWEEN 9470 AND 9479",
        VISITS_GONE,
        LOGIN_CLEANUP,
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_value_sets_are_for_administrators() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let grants = "&grant%5Bpatient-ValueSet%5D%5Bactions%5D%5B%5D=r\
                  &grant%5Bpatient-ValueSet%5D%5Bactions%5D%5B%5D=s";
    let scope = "openid launch/patient patient/Patient.rs patient/ValueSet.rs";
    let (client, tokens) = launched_for(&app, VERA, scope, grants).await;
    let vera = tokens["access_token"].as_str().expect("token");
    for path in ["/ValueSet", "/ValueSet/drug_form"] {
        let (status, body) = fhir_get(&app, vera, path).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
    }

    // A physician has no `admin/super`.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (id, staff) = api_token(&live, "openid%20user%2FValueSet.rs").await;
    let (status, body) = fhir_get(&app, &staff, "/ValueSet/drug_form").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // FH7.196. A list id is an SQL token. The calendar id is a PHP string.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (status, body) = fhir_get(&app, &staff, "/ValueSet/DRUG_FORM").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], "drug_form");
    let (status, body) = fhir_get(&app, &staff, "/ValueSet?_id=APPOINTMENT-TYPE,DrUg_FoRm").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bundled(&body), ["drug_form"]);
    let (status, body) = fhir_get(&app, &staff, "/ValueSet/appointment-type").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], "appointment-type");

    forget_staff(&pool, &id).await;
    forget_client(&pool, &client).await;
    for sql in [VISITS_GONE, LOGIN_CLEANUP] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
}

/// Everything a token bound to `own` can and cannot reach (`FH7.28`).
async fn only_its_patient(app: &axum::Router, token: &str, own: &str, other: &str) {
    for id in [own.to_owned(), own.to_uppercase()] {
        let (status, body) = fhir_get(app, token, &format!("/Patient/{id}")).await;
        assert_eq!(
            (status, body["id"].as_str()),
            (StatusCode::OK, Some(own)),
            "{body}"
        );
    }
    for id in [other, "90000000-0000-4000-8000-000000000000", "nope"] {
        let (status, body) = fhir_get(app, token, &format!("/Patient/{id}")).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "another patient: {body}");
        assert_eq!(body["message"], "patient id invalid");
    }
    let (_, body) = fhir_get(app, token, "/Patient").await;
    assert_eq!(bundled(&body), [own], "the list is only one's own: {body}");
    for query in [
        format!("?_id={other}"),
        "?family=Otherpatient".to_owned(),
        format!("?_id={other}&_count=10"),
    ] {
        let (status, body) = fhir_get(app, token, &format!("/Patient{query}")).await;
        assert_eq!(status, StatusCode::OK, "{query}");
        assert_eq!(bundled(&body), Vec::<&str>::new(), "{query}");
    }
    let (_, body) = fhir_get(app, token, &format!("/Patient?_id={own},{other}")).await;
    assert_eq!(bundled(&body), [own]);
    // No other resource, and none of another patient through it.
    let (status, _) = fhir_get(app, token, "/Coverage").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "no scope for it");
}

/// The binding is read at each request: with the user's access gone, or the
/// stored context, nothing is reached (`FH7.27`).
async fn binding_is_read_each_time(
    app: &axum::Router,
    pool: &sqlx::PgPool,
    access: &str,
    own: &str,
) {
    let jti = |c: &str| {
        use base64::Engine as _;
        let payload = c.split('.').nth(1).expect("jwt");
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(payload)
            .expect("base64");
        let claims: serde_json::Value = serde_json::from_slice(&bytes).expect("claims");
        claims["jti"].as_str().expect("jti").to_owned()
    };
    // Take the user's groups away, then give them back.
    let groups: Vec<(i32, i32)> = sqlx::query_as(
        "SELECT group_id::int4, aro_id::int4 FROM gacl_groups_aro_map WHERE aro_id IN \
         (SELECT id FROM gacl_aro WHERE value = 'ac4_oli')",
    )
    .fetch_all(pool)
    .await
    .expect("groups");
    for (group, aro) in &groups {
        sqlx::query("DELETE FROM gacl_groups_aro_map WHERE group_id = $1 AND aro_id = $2")
            .bind(group)
            .bind(aro)
            .execute(pool)
            .await
            .expect("revoke");
    }
    let (status, _) = fhir_get(app, access, &format!("/Patient/{own}")).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "no longer allowed patients"
    );
    for (group, aro) in &groups {
        sqlx::query("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES ($1, $2)")
            .bind(group)
            .bind(aro)
            .execute(pool)
            .await
            .expect("restore");
    }
    let (status, _) = fhir_get(app, access, &format!("/Patient/{own}")).await;
    assert_eq!(status, StatusCode::OK, "allowed again");
    for context in [
        "{}",
        "[]",
        r#"{"patient":"90000000-0000-4000-8000-000000000000"}"#,
    ] {
        sqlx::query("UPDATE api_token SET context = $1 WHERE token = $2")
            .bind(context)
            .bind(jti(access))
            .execute(pool)
            .await
            .expect("context");
        let (status, _) = fhir_get(app, access, &format!("/Patient/{own}")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{context}");
        let (status, _) = fhir_get(app, access, "/Patient").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{context}");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_patient_token_reaches_only_its_patient() {
    const OWN: &str = "9a0e0000-0000-4000-8000-0000000000aa";
    const OTHER: &str = "9a0e0000-0000-4000-8000-0000000000ab";
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::query("INSERT INTO patient_data (id, pid, uuid, fname, lname) VALUES (9460, 9460, $1::uuid, 'Quinn', 'Ownpatient'), (9461, 9461, $2::uuid, 'Robin', 'Otherpatient')")
        .bind(OWN)
        .bind(OTHER)
        .execute(&pool)
        .await
        .expect("patients");
    let scope = "openid launch/patient patient/Patient.rs";
    let search = "&grant%5Bpatient-Patient%5D%5Bactions%5D%5B%5D=s";
    let (id, tokens) = launched_for(&app, OWN, scope, search).await;
    assert_eq!(tokens["patient"], OWN);
    let access = tokens["access_token"].as_str().expect("token");

    only_its_patient(&app, access, OWN, OTHER).await;

    binding_is_read_each_time(&app, &pool, access, OWN).await;

    forget_client(&pool, &id).await;
    sqlx::query("DELETE FROM patient_data WHERE id IN (9460, 9461)")
        .execute(&pool)
        .await
        .expect("cleanup");
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
}

/// The rows of `spec/fhir`'s route table: method, path, and what becomes of
/// a token in a patient's context.
fn fhir_table() -> Vec<(&'static str, &'static str, &'static str)> {
    let rows: Vec<_> = include_str!("../../../spec/fhir/index.md")
        .lines()
        .filter_map(|line| {
            let cells: Vec<_> = line
                .split('|')
                .map(|c| c.trim().trim_matches('`'))
                .collect();
            match cells.as_slice() {
                ["", number, method, path, _, context, ""] if number.parse::<u32>().is_ok() => {
                    Some((*method, *path, *context))
                }
                _ => None,
            }
        })
        .collect();
    assert_eq!(rows.len(), 136);
    rows
}

/// Each route as the table says it treats a patient's context (`FH7.3`,
/// `FH7.5`), asked with every read scope a patient can grant.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn every_fhir_route_keeps_to_the_tokens_patient() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const WALT: &str = "9a0e0000-0000-4000-8000-0000000000bb";
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let gone = [CHART_GONE, PROBLEMS_GONE, REPORTS_GONE, VISITS_GONE];
    for sql in gone
        .into_iter()
        .chain([VISITS, PROBLEMS, OPERATIONS, CHART])
    {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let mut scope = "openid launch/patient".to_owned();
    let mut grants = String::new();
    let newer = ["Media", "MedicationDispense", "Specimen"];
    for resource in openemr_core::oauth::FHIR_V1_READ.into_iter().chain(newer) {
        use std::fmt::Write as _;
        write!(scope, " patient/{resource}.rs").expect("scope");
        for letter in ["r", "s"] {
            write!(
                grants,
                "&grant%5Bpatient-{resource}%5D%5Bactions%5D%5B%5D={letter}"
            )
            .expect("grants");
        }
    }
    // These two are granted by category.
    for (resource, category) in [
        ("Condition", "condition-category|problem-list-item"),
        ("Observation", "observation-category|vital-signs"),
    ] {
        use std::fmt::Write as _;
        let value = format!("http://terminology.hl7.org/CodeSystem/{category}");
        let value = openemr_server::authorize::form_encode(&value);
        write!(
            grants,
            "&grant%5Bpatient-{resource}%5D%5Bcategories%5D%5B%5D={value}"
        )
        .expect("grants");
    }
    let (client, tokens) = launched_for(&app, VERA, &scope, &grants).await;
    let token = tokens["access_token"].as_str().expect("token");
    let mut wrong = Vec::new();
    for (method, path, context) in fhir_table() {
        let one = path.contains(':');
        let asked = path.replace(":uuid", WALT).replace(":id", WALT);
        let asked = asked.replace(":operation", "none");
        let query = match path {
            "/fhir/Observation" => "?category=vital-signs",
            // Searched by id alone (FH7.166).
            "/fhir/Provenance" => "?_id=,",
            _ => "",
        };
        let url = format!("/apis/default{asked}{query}");
        let request = Request::builder()
            .method(method)
            .uri(url)
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .expect("request");
        let response = app.clone().oneshot(request).await.expect("answer");
        let status = response.status();
        let text = text(response).await;
        let held = match context {
            "its patient" | "its own record" if one || method != "GET" => {
                !status.is_success() && !text.contains("Walt")
            }
            "its patient" => {
                status == StatusCode::OK
                    && !text.contains(WALT)
                    && !text.contains("9a0e0000-0000-4000-8000-0000000000c4")
            }
            "any" | "directory view" | "no restriction" if one => {
                ![StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&status)
            }
            "any" | "directory view" | "no restriction" => status == StatusCode::OK,
            _ => [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&status),
        };
        if !held {
            let shown: String = text.chars().take(160).collect();
            wrong.push(format!("{method} {path} ({context}): {status} {shown}"));
        }
    }
    let (status, _) = fhir_get(&app, token, &format!("/Patient/{VERA}")).await;

    forget_client(&pool, &client).await;
    for sql in gone.into_iter().chain([LOGIN_CLEANUP]) {
        sqlx::raw_sql(sql).execute(&pool).await.expect("cleanup");
    }
    assert_eq!(status, StatusCode::OK, "its own record");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_describes_what_is_built() {
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let app = live.app.clone();
    let get = async |path: &str| {
        let path = format!("/apis/default/fhir{path}");
        let (status, headers, body) = api_call(&app, None, "GET", &path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers["content-type"], "application/json", "{path}");
        body
    };
    let smart = get("/.well-known/smart-configuration").await;
    assert_eq!(
        smart["issuer"], "https://emr.example/oauth2/default",
        "FH7.23"
    );
    assert_eq!(
        smart["token_endpoint"],
        "https://emr.example/oauth2/default/token"
    );
    assert_eq!(
        smart["response_types_supported"],
        serde_json::json!(["code"])
    );
    let statement = get("/metadata").await;
    assert_eq!(statement["resourceType"], "CapabilityStatement", "FH7.24");
    assert_eq!(
        statement["implementation"]["url"],
        "https://emr.example/apis/default/fhir"
    );
    assert_eq!(statement["date"].as_str().map(str::len), Some(10));
    let (status, _, _) =
        api_call(&app, None, "GET", "/apis/default/fhir/OperationDefinition").await;
    assert_eq!(status, StatusCode::OK, "FH7.199");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_every_search_parameter_claimed_is_answered() {
    const VERA: &str = "Patient/9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, _, statement) = api_call(&app, None, "GET", "/apis/default/fhir/metadata").await;
    let resources = statement["rest"][0]["resource"]
        .as_array()
        .expect("resources")
        .clone();
    let scope = std::iter::once("openid".to_owned())
        .chain(
            resources
                .iter()
                .filter_map(|r| r["type"].as_str().map(|t| format!("user/{t}.rs"))),
        )
        .collect::<Vec<_>>()
        .join("%20");
    let (id, token) = api_token(&live, &scope).await;
    for resource in &resources {
        let kind = resource["type"].as_str().expect("type");
        for parameter in resource["searchParam"].as_array().expect("parameters") {
            let name = parameter["name"].as_str().expect("name");
            let value = match (kind, name, parameter["type"].as_str()) {
                ("Observation", "category", _) => "vital-signs",
                ("DiagnosticReport", "category", _) => "LAB",
                ("DocumentReference", "category", _) => "clinical-note",
                (_, "active", _) => "true",
                (_, _, Some("date")) => "ge2020",
                (_, _, Some("reference")) => VERA,
                _ => "x",
            };
            // An observation search names its category (FH7.61).
            let category = if kind == "Observation" && name != "category" {
                "category=vital-signs&"
            } else {
                ""
            };
            let path = format!("/apis/default/fhir/{kind}?{category}{name}={value}");
            let (status, _, body) = api_call(&app, Some(&token), "GET", &path).await;
            assert_ne!(status, StatusCode::NOT_IMPLEMENTED, "FH7.25: {path} {body}");
        }
    }
    forget_client(&pool, &id).await;
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
}

/// `FH7.11`: a route not built says so only to a caller who may use it, and
/// is audited. `Questionnaire`'s create is such a route.
async fn not_built_is_said_after_the_checks(pool: &sqlx::PgPool, app: &axum::Router, token: &str) {
    let post = async |token: Option<&str>, mark: &str| {
        let path = format!("/apis/default/fhir/Questionnaire?mark={mark}");
        let (status, _, _) = api_call(app, token, "POST", &path).await;
        let rows = api_rows(pool, &path).await;
        let named: Vec<_> = rows.into_iter().map(|r| (r.method, r.request)).collect();
        (status, named)
    };
    let row = |resource: &str| vec![("POST".to_owned(), resource.to_owned())];
    assert_eq!(
        post(None, "none").await,
        (StatusCode::UNAUTHORIZED, row("")),
        "no token"
    );
    assert_eq!(
        post(Some(token), "acl").await,
        (StatusCode::FORBIDDEN, row("Questionnaire")),
        "admin/super"
    );
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(pool)
        .await
        .expect("administrator");
    assert_eq!(
        post(Some(token), "built").await,
        (StatusCode::NOT_IMPLEMENTED, row("Questionnaire"))
    );
    sqlx::raw_sql("DELETE FROM gacl_groups_aro_map WHERE group_id = 11 AND aro_id = 9450")
        .execute(pool)
        .await
        .expect("no administrator");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_requests_pass_the_same_gate() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
        ("api_log_option", "2"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let scope = "openid%20user%2FPatient.rs%20user%2FCoverage.crus%20user%2FGroup.cruds\
                 %20user%2FQuestionnaire.write";
    let (id, token) = api_token(&live, scope).await;
    let call = async |token: Option<&str>, method: &str, path: &str| {
        let path = format!("/apis/default/fhir{path}");
        let (status, _, body) = api_call(&app, token, method, &path).await;
        (status, body)
    };

    // The public paths need no token (FH7.7).
    for (path, expected) in [
        ("/metadata", StatusCode::OK),
        ("/.well-known/smart-configuration", StatusCode::OK),
        ("/OperationDefinition", StatusCode::OK),
    ] {
        let (status, _) = call(None, "GET", path).await;
        assert_eq!(status, expected, "FH7.7: {path}");
    }
    let (status, _) = call(None, "GET", "/Patient").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "FH7.8");
    // No api: scope is needed; the resource scope and the ACL are.
    let (status, body) = call(Some(&token), "GET", "/Patient").await;
    assert_eq!(status, StatusCode::OK, "FH7.8, FH7.17: {body}");
    assert_eq!(body["resourceType"], "Bundle");
    let (status, body) = call(Some(&token), "GET", "/Coverage").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "FH7.2 admin/super: {body}");
    let (status, _) = call(Some(&token), "GET", "/Encounter").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "FH7.10");
    let (status, body) = call(Some(&token), "POST", "/Group").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "FH7.4");
    assert_eq!(body["issue"][0]["code"], "not-supported");

    let rows = api_rows(&pool, "/apis/default/fhir/Patient").await;
    assert!(
        rows.iter()
            .any(|r| r.request == "Patient" && r.client_id == id),
        "FH7.11: {rows:?}"
    );

    not_built_is_said_after_the_checks(&pool, &app, &token).await;

    // A site is checked before the token, for a public path too.
    for path in ["/apis/nosite/fhir/Patient", "/apis/nosite/fhir/metadata"] {
        let (status, _, body) = api_call(&app, Some(&token), "GET", path).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "FH7.6: {path}");
        let message = body["message"].as_str().expect("message");
        assert!(message.contains("api site error"), "FH7.6: {message}");
    }
    // A client limited to an address book entry has its routes alone, and on
    // those the same checks: this token holds no scope for a Task (FH7.11).
    exec(
        &pool,
        "UPDATE oauth_clients SET address_book_uuid = \
         '9a0e0000-0000-4000-8000-0000000000ab' WHERE client_id = $1",
        &id,
    )
    .await;
    for (path, wanted) in [
        ("/Patient", StatusCode::FORBIDDEN),
        ("/Encounter", StatusCode::FORBIDDEN),
        ("/Task", StatusCode::UNAUTHORIZED),
    ] {
        let (status, _) = call(Some(&token), "GET", path).await;
        assert_eq!(status, wanted, "FH7.11: {path}");
    }
    exec(
        &pool,
        "UPDATE oauth_clients SET address_book_uuid = NULL WHERE client_id = $1",
        &id,
    )
    .await;

    // Off with the FHIR setting alone.
    exec(
        &pool,
        "UPDATE globals SET gl_value = $1 WHERE gl_name = 'rest_fhir_api'",
        "0",
    )
    .await;
    for path in ["/Patient", "/metadata", "/.well-known/smart-configuration"] {
        let (status, body) = call(Some(&token), "GET", path).await;
        assert_eq!(
            (status, body["message"].as_str()),
            (StatusCode::NOT_FOUND, Some("Route not found")),
            "FH7.6: {path}"
        );
    }

    forget_client(&pool, &id).await;
    sqlx::raw_sql(LOGIN_CLEANUP)
        .execute(&pool)
        .await
        .expect("cleanup");
}

/// `FH7.349`: conditions are found by what they are sent as, and by the
/// encounter of a diagnosis, but not by one the user may not see.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_conditions_are_found_by_code_status_onset_and_encounter() {
    const MORE: &str = "
UPDATE lists SET diagnosis = 'ICD10:E11.9;SNOMED-CT:44054006', begdate = '2024-03-05', verification = 'confirmed'
 WHERE id = 9470;
INSERT INTO lists (id, uuid, pid, type, title, activity, diagnosis, begdate, enddate) VALUES
  (9473, '9a0e0000-0000-4000-8000-0000000000d4', 9470, 'medical_problem', 'Synthetic ended', 1, 'ICD10:I10',
   '2020-01-01', '2021-01-01'),
  (9474, '9a0e0000-0000-4000-8000-0000000000d5', 9470, 'medical_problem', 'Synthetic visit', 1, 'ICD10:J45.909',
   '2025-01-02', NULL);
INSERT INTO issue_encounter (id, pid, list_id, encounter, resolved) VALUES (9471, 9470, 9474, 94701, 0);";
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [
        PROBLEMS_GONE,
        VISITS_GONE,
        VISITS,
        PROBLEMS,
        MORE,
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)",
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let (_, staff) = api_token(&live, "openid%20user%2FCondition.rs").await;
    let vera = "?patient=9a0e0000-0000-4000-8000-0000000000ba";
    let (open, ended, visit) = ("Synthetic open", "Synthetic ended", "Synthetic visit");
    for (query, wanted) in [
        ("&code=E11.9", vec![open]),
        ("&code=http://snomed.info/sct|44054006", vec![open]),
        ("&code=http://snomed.info/sct|E11.9", vec![]),
        ("&code=I10,J45.909", vec![visit, ended]),
        ("&clinical-status=active", vec![visit, open]),
        ("&clinical-status=inactive", vec![ended]),
        ("&verification-status=confirmed", vec![visit, open]),
        ("&verification-status=unconfirmed", vec![ended]),
        (
            "&onset-date=ge2024&clinical-status=active",
            vec![visit, open],
        ),
        ("&onset-date=2024-03-05", vec![open]),
        ("&onset-date=ge2020&onset-date=lt2021", vec![ended]),
        (
            "&encounter=9a0e0000-0000-4000-8000-0000000000c1",
            vec![visit],
        ),
        (
            "&encounter:Encounter=9a0e0000-0000-4000-8000-0000000000c1",
            vec![visit],
        ),
        // The visit is one this user may not see.
        (
            "&encounter=Encounter/9a0e0000-0000-4000-8000-0000000000c2",
            vec![],
        ),
        ("&clinical-status=active&_count=1&_offset=1", vec![open]),
        ("&code=", vec![visit, open, ended]),
    ] {
        let found = problems(&app, &staff, &format!("{vera}{query}")).await;
        assert_eq!(found, wanted, "{query}");
    }
    let (status, _) = fhir_get(&app, &staff, "/Condition?onset-date=nope").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = fhir_get(&app, &staff, "/Condition?code:not=x").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
}

/// `FH7.350`: orders and referrals are found by what they are sent as, and
/// paged after that.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_service_requests_are_found_by_status_code_and_date() {
    const MORE: &str = "
UPDATE procedure_order SET order_status = 'complete', date_ordered = '2025-01-02 09:00:00',
       procedure_order_type = 'laboratory_test' WHERE procedure_order_id = 9470;
UPDATE procedure_order_code SET procedure_code = 'LOINC:24323-8'
 WHERE procedure_order_id = 9470 AND procedure_order_seq = 2;
INSERT INTO procedure_order (procedure_order_id, uuid, patient_id, encounter_id, activity, order_status) VALUES
  (9473, '9a0e0000-0000-4000-8000-000000000094', 9470, 0, 1, 'pending');
INSERT INTO procedure_order_code (procedure_order_id, procedure_order_seq, procedure_name, procedure_code) VALUES
  (9473, 1, 'Synthetic local', 'LOCAL7');
UPDATE lbt_data SET field_value = '2025-02-03' WHERE form_id = 9470 AND field_id = 'refer_date';";
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [
        VISITS_GONE,
        VISITS,
        ORDERED,
        REFERRED,
        MORE,
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)",
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let (_, staff) = api_token(&live, "openid%20user%2FServiceRequest.rs").await;
    // Orders 91 (complete) and 94 (pending); referrals e1 (rejected), e2
    // (its task cancelled) and e3 (completed).
    for (query, wanted) in [
        ("&status=completed", vec!["91", "e3"]),
        ("&status=revoked", vec!["e1"]),
        (
            "&status=http://hl7.org/fhir/request-status|completed&_count=1&_offset=1",
            vec!["e3"],
        ),
        ("&status=http://snomed.info/sct|completed", vec![]),
        ("&code=24323-8", vec!["91"]),
        ("&code=http://loinc.org|24323-8", vec!["91"]),
        ("&code=local7", vec!["94"]),
        ("&code=|local7", vec!["94"]),
        ("&category=3457005&status=completed", vec!["e3"]),
        ("&category=108252007", vec!["91", "94"]),
        ("&authored=ge2025", vec!["91", "e1"]),
        ("&authored=2025-02-03", vec!["e1"]),
        ("&authored=ge2025&intent=order&_count=1", vec!["91"]),
        ("&intent=plan", vec![]),
    ] {
        let path = format!("/ServiceRequest?patient=9a0e0000-0000-4000-8000-0000000000ba{query}");
        let (status, body) = fhir_get(&app, &staff, &path).await;
        assert_eq!(status, StatusCode::OK, "{query}: {body}");
        let ids = bundled(&body);
        let found: Vec<&str> = ids.iter().map(|id| &id[34..]).collect();
        assert_eq!(found, wanted, "{query}");
    }
    for (query, wanted) in [
        ("authored=nope", StatusCode::BAD_REQUEST),
        ("status:not=active", StatusCode::NOT_IMPLEMENTED),
    ] {
        let (status, _) = fhir_get(&app, &staff, &format!("/ServiceRequest?{query}")).await;
        assert_eq!(status, wanted, "{query}");
    }
}
