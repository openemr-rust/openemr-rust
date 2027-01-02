//! Live FHIR writes and access checks (FH7).
use super::*;

/// `POST` and `PUT /fhir/Patient` (FH7.203, FH7.204): what the golden
/// cases cannot see, the fields stored.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_patients_are_written() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (_, staff) = api_token(
        &live,
        "openid%20user%2FPatient.crus%20user%2FPractitioner.crus",
    )
    .await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let (status, _, created) = write(
        "POST",
        "/Patient".to_owned(),
        serde_json::json!({
            "resourceType": "Patient",
            "name": [{"use": "official", "family": "Zzfhirwrite", "given": ["Golden", "M"], "prefix": ["Dr."]}],
            "gender": "Female",
            "birthDate": "1980-02-03",
            "active": false,
            "deceasedDateTime": "2020-05-06T07:08:09+02:00",
            "address": [{"line": ["1 Main St", "Apt 2"], "city": "Springfield", "state": "IL", "postalCode": "62701"}],
            "telecom": [{"system": "phone", "value": "555-0102", "use": "mobile"}, {"system": "email", "value": "d@direct.example", "use": "mobile"}],
            "identifier": [{"type": {"coding": [{"code": "SS"}]}, "value": "123-45-6789"}, {"type": {"coding": [{"code": "PT"}]}, "value": "ZZ-1"}]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let uuid = created["uuid"].as_str().expect("uuid").to_owned();
    let row: (String, String, String, String, String, String, String, String, String, String, i16, bool) = sqlx::query_as(
        "SELECT fname, mname, lname, title, street, city, phone_cell, email_direct, ss, pubpid, active::int2,
                deceased_date = to_char('2020-05-06T07:08:09+02:00'::timestamptz, 'YYYY-MM-DD HH24:MI:SS')::timestamp
           FROM patient_data WHERE uuid = $1::uuid",
    )
    .bind(&uuid)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(
        row,
        (
            "Golden".into(),
            "M".into(),
            "Zzfhirwrite".into(),
            "Dr.".into(),
            "1 Main St\nApt 2".into(),
            "Springfield".into(),
            "555-0102".into(),
            "d@direct.example".into(),
            "123-45-6789".into(),
            "ZZ-1".into(),
            0,
            true
        )
    );

    // The update answers the patient as it is read.
    let (status, _, updated) = write(
        "PUT",
        format!("/Patient/{uuid}"),
        serde_json::json!({
            "resourceType": "Patient",
            "name": [{"use": "official", "family": "Zzfhirwritten", "given": ["Golden"]}],
            "gender": "Female",
            "birthDate": "1980-02-04",
            "deceasedBoolean": false
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    let (_, read) = fhir_get(&app, &staff, &format!("/Patient/{uuid}")).await;
    assert_eq!(updated, read);
    assert_eq!(read["name"][0]["family"], "Zzfhirwritten");
    assert_eq!(read["birthDate"], "1980-02-04");
    assert_eq!(read["deceasedBoolean"], false);
    sqlx::query("DELETE FROM patient_data WHERE uuid = $1::uuid")
        .bind(&uuid)
        .execute(&pool)
        .await
        .expect("cleaned");
}

/// `POST /fhir/Practitioner` (FH7.209, FH7.211): the fields stored and the
/// user name OpenEMR makes.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_practitioners_are_written() {
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    let (_, staff) = api_token(&live, "openid%20user%2FPractitioner.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    // An administrator.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (status, _, made) = write(
        "POST",
        "/Practitioner".to_owned(),
        serde_json::json!({
            "resourceType": "Practitioner",
            "name": [{"use": "official", "family": "Zzfhirdoc", "given": ["Golden"]}],
            "identifier": [{"system": "http://hl7.org/fhir/sid/us-npi", "value": "1234567893"}],
            "telecom": [{"system": "phone", "value": "555-0103", "use": "work"}],
            "address": [{"line": ["1 A"], "city": "C"}, {"line": ["2 B"], "city": "D"}]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let (username, phonew1, city): (String, String, String) =
        sqlx::query_as("SELECT username, phonew1, city FROM users WHERE uuid = $1::uuid")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .expect("stored");
    assert!(
        username.starts_with("ZzfhirdocGolden") && username.len() == 15 + 13,
        "{username}"
    );
    assert_eq!((phonew1.as_str(), city.as_str()), ("555-0103", "D"));
    sqlx::query("DELETE FROM users WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_conditions_are_written() {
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
    // A physician writes medical records.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (_, staff) = api_token(&live, "openid%20user%2FCondition.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let subject = serde_json::json!({ "reference": format!("https://emr.example/apis/default/fhir/Patient/{VERA}") });
    let (status, _, made) = write(
        "POST",
        "/Condition".to_owned(),
        serde_json::json!({
            "resourceType": "Condition",
            "subject": subject,
            "code": { "coding": [{ "system": "http://snomed.info/sct", "code": "44054006" }], "text": "Zz written" },
            "clinicalStatus": { "coding": [{ "code": "resolved" }] },
            "onsetDateTime": "2020-01-02T23:30:00-05:00",
            "note": [{ "text": "One" }, { "text": "Two" }],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let stored: (String, String, String, i32, String, String) = sqlx::query_as(
        "SELECT type, title, diagnosis, outcome, comments, \
           (begdate::date = ('2020-01-02T23:30:00-05:00'::timestamptz)::date)::text \
         FROM lists WHERE uuid = $1::uuid",
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(
        stored,
        (
            "medical_problem".to_owned(),
            "Zz written".to_owned(),
            "SNOMED-CT:44054006".to_owned(),
            1,
            "One\n\nTwo".to_owned(),
            "true".to_owned()
        )
    );
    // A change that sets no column is refused, naming only an incident.
    let bare = serde_json::json!({ "resourceType": "Condition", "subject": subject });
    let (status, _, refused) = write("PUT", format!("/Condition/{id}"), bare).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{refused}");
    let text = refused["issue"][0]["details"]["text"]
        .as_str()
        .expect("text");
    assert!(
        text.starts_with(
            "The resource could not be updated: see server logs for details (incident "
        ),
        "{text}"
    );
    let changed = serde_json::json!({
        "resourceType": "Condition",
        "id": id,
        "subject": subject,
        "code": { "text": "Zz changed" },
    });
    let (status, _, answered) = write("PUT", format!("/Condition/{id}"), changed).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    assert_eq!(answered["code"]["text"], "Zz changed");
    // What the change leaves out stays as it was.
    assert_eq!(answered["clinicalStatus"]["coding"][0]["code"], "resolved");
    assert!(answered["recordedDate"].is_string(), "{answered}");
    sqlx::query("DELETE FROM lists WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_allergies_are_written() {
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
    // A physician, who may name only themself as the recorder.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (me, username): (String, String) = sqlx::query_as(
        "UPDATE users SET uuid = coalesce(uuid, gen_random_uuid()) WHERE id = 9450 \
         RETURNING uuid::text, username",
    )
    .fetch_one(&pool)
    .await
    .expect("own uuid");
    let other = "9a0e0000-0000-4000-8000-0000000000f1";
    sqlx::raw_sql(
        "DELETE FROM users WHERE id = 9451; \
         INSERT INTO users (id, username, uuid) \
         VALUES (9451, 'zz_other', '9a0e0000-0000-4000-8000-0000000000f1')",
    )
    .execute(&pool)
    .await
    .expect("another practitioner");
    let (_, staff) = api_token(&live, "openid%20user%2FAllergyIntolerance.crs").await;
    let post = |body: serde_json::Value| {
        let request = Request::builder()
            .method("POST")
            .uri("/apis/default/fhir/AllergyIntolerance")
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let allergy = |recorder: &str| {
        serde_json::json!({
            "resourceType": "AllergyIntolerance",
            "patient": { "reference": format!("Patient/{VERA}") },
            "code": { "text": "Zz latex" },
            "clinicalStatus": { "coding": [{ "code": "inactive" }] },
            "criticality": "low",
            "reaction": [{ "manifestation": [{ "coding": [{ "system": "http://snomed.info/sct", "code": "247472004" }] }] }],
            "recorder": { "reference": format!("Practitioner/{recorder}") },
        })
    };
    let (status, _, refused) = post(allergy(other)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    let (status, _, made) = post(allergy(&me)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let stored: (String, String, String, String, String, bool) = sqlx::query_as(
        "SELECT type, title, severity_al, reaction, \"user\", enddate::date = CURRENT_DATE \
         FROM lists WHERE uuid = $1::uuid",
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(
        stored,
        (
            "allergy".to_owned(),
            "Zz latex".to_owned(),
            "mild".to_owned(),
            "SNOMED-CT:247472004".to_owned(),
            username,
            true
        )
    );
    sqlx::query("DELETE FROM lists WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
    sqlx::raw_sql("DELETE FROM users WHERE id = 9451")
        .execute(&pool)
        .await
        .expect("cleaned");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_immunizations_are_written() {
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
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let me: String = sqlx::query_scalar(
        "UPDATE users SET uuid = coalesce(uuid, gen_random_uuid()) WHERE id = 9450 \
         RETURNING uuid::text",
    )
    .fetch_one(&pool)
    .await
    .expect("own uuid");
    let (_, staff) = api_token(&live, "openid%20user%2FImmunization.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let patient = serde_json::json!({ "reference": format!("Patient/{VERA}") });
    let (status, _, made) = write(
        "POST",
        "/Immunization".to_owned(),
        serde_json::json!({
            "resourceType": "Immunization",
            "status": "completed",
            "patient": patient,
            "vaccineCode": { "coding": [{ "code": "207" }] },
            "occurrenceDateTime": "2025-05-01",
            "doseQuantity": { "value": 0.5, "code": "mL" },
            "performer": [{ "actor": { "reference": format!("Practitioner/{me}") } }],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let changed = serde_json::json!({
        "resourceType": "Immunization",
        "patient": patient,
        "note": [{ "text": "Zz left arm" }],
    });
    let (status, _, answered) = write("PUT", format!("/Immunization/{id}"), changed).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    let stored: (String, String, Option<i64>, String) = sqlx::query_as(
        "SELECT cvx_code, amount_administered_unit, administered_by_id, note \
         FROM immunizations WHERE uuid = $1::uuid",
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .expect("stored");
    let unit: String = sqlx::query_scalar(
        "SELECT option_id FROM list_options WHERE list_id = 'drug_units' AND title = 'mL'",
    )
    .fetch_one(&pool)
    .await
    .expect("unit");
    assert_eq!(
        stored,
        ("207".to_owned(), unit, Some(9450), "Zz left arm".to_owned())
    );
    sqlx::query("DELETE FROM immunizations WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_goals_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const VISIT: &str = "9a0e0000-0000-4000-8000-0000000000c1";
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
    // An administrator: goals are written with `admin/super`.
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(&live, "openid%20user%2FGoal.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let goal = |text: &str| {
        serde_json::json!({
            "resourceType": "Goal",
            "lifecycleStatus": "active",
            "description": { "text": text },
            "subject": { "reference": format!("Patient/{VERA}") },
            "startDate": "2025-03",
            "extension": [{
                "url": "http://hl7.org/fhir/StructureDefinition/encounter-associatedEncounter",
                "valueReference": { "reference": format!("Encounter/{VISIT}") },
            }],
        })
    };
    let (status, _, made) = write("POST", "/Goal".to_owned(), goal("Zz walk")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    assert_eq!(id, format!("{VISIT}-SK-{}", made["form_id"]));
    // FH7.238. An imported goal must still belong to the visit's patient.
    sqlx::raw_sql("UPDATE form_encounter SET pid = 9471 WHERE encounter = 94701")
        .execute(&pool)
        .await
        .expect("conflicting encounter");
    let (status, _, refused) = write("PUT", format!("/Goal/{id}"), goal("Wrong visit")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    assert!(
        refused["validationErrors"]["subject"].is_string(),
        "{refused}"
    );
    sqlx::raw_sql("UPDATE form_encounter SET pid = 9470 WHERE encounter = 94701")
        .execute(&pool)
        .await
        .expect("original encounter");
    // The body may name the id it is sent to, and no other.
    let named = |named: &str| {
        let mut body = goal("Zz run");
        body["id"] = serde_json::json!(named);
        body
    };
    let (status, _, refused) = write("PUT", format!("/Goal/{id}"), named(VISIT)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    let (status, _, changed) = write("PUT", format!("/Goal/{id}"), named(&id)).await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    assert_eq!(changed["id"], id.as_str(), "{changed}");
    assert_eq!(changed["lifecycleStatus"], "active", "{changed}");
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT description, plan_status, to_char(date, 'YYYY-MM-DD') FROM form_care_plan \
         WHERE id = $1 AND care_plan_type = 'goal'",
    )
    .bind(made["form_id"].as_i64().expect("form id"))
    .fetch_all(&pool)
    .await
    .expect("stored");
    assert_eq!(
        rows,
        vec![(
            "Zz run".to_owned(),
            "active".to_owned(),
            "2025-03-01".to_owned()
        )]
    );
    sqlx::query("DELETE FROM form_care_plan WHERE id = $1")
        .bind(made["form_id"].as_i64().expect("form id"))
        .execute(&pool)
        .await
        .expect("cleaned");
    sqlx::query("DELETE FROM forms WHERE form_id = $1 AND formdir = 'care_plan'")
        .bind(made["form_id"].as_i64().expect("form id"))
        .execute(&pool)
        .await
        .expect("cleaned");
}

/// FH7.238, FH7.243. Replace just the imported plan lines. The goal
/// sharing the form number must survive.
async fn import_plan_with_goal(pool: &sqlx::PgPool, form: i64) {
    for sql in [
        "UPDATE forms SET formdir = 'CARE_PLÁN' WHERE form_id = $1 AND formdir = 'care_plan'",
        "UPDATE form_care_plan SET care_plan_type = 'PLÁN_OF_CARE' WHERE id = $1",
        "INSERT INTO form_care_plan (id, pid, encounter, care_plan_type, description) \
         VALUES ($1, 9470, '94701', 'GÓAL', 'Synthetic goal')",
    ] {
        sqlx::query(sql)
            .bind(form)
            .execute(pool)
            .await
            .expect("imported plan");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_care_plans_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const VISIT: &str = "9a0e0000-0000-4000-8000-0000000000c1";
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
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (_, staff) = api_token(&live, "openid%20user%2FCarePlan.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let plan = |when: &str| {
        serde_json::json!({
            "resourceType": "CarePlan",
            "status": "active",
            "intent": "plan",
            "subject": { "reference": format!("Patient/{VERA}") },
            "encounter": { "reference": format!("Encounter/{VISIT}") },
            "period": { "start": "2025-07" },
            "activity": [
                { "detail": { "code": { "text": "Zz walk" }, "scheduledString": when } },
                { "detail": { "description": "Zz rest", "status": "scheduled" } },
            ],
        })
    };
    let (status, _, made) = write("POST", "/CarePlan".to_owned(), plan("daily")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let form = made["form_id"].as_i64().expect("form id");
    import_plan_with_goal(&pool, form).await;
    let (status, _, changed) = write("PUT", format!("/CarePlan/{id}"), plan("2025-08-15")).await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    let rows: Vec<(String, String, Option<String>, String)> = sqlx::query_as(
        "SELECT codetext || description, plan_status, to_char(proposed_date, 'YYYY-MM-DD'), \
           to_char(date, 'YYYY-MM-DD') \
         FROM form_care_plan WHERE id = $1 AND care_plan_type COLLATE openemr_ci = 'plan_of_care' ORDER BY codetext DESC",
    )
    .bind(form)
    .fetch_all(&pool)
    .await
    .expect("stored");
    assert_eq!(
        rows,
        vec![
            (
                "Zz walk".to_owned(),
                "active".to_owned(),
                Some("2025-08-15".to_owned()),
                "2025-07-01".to_owned()
            ),
            (
                "Zz rest".to_owned(),
                "scheduled".to_owned(),
                None,
                "2025-07-01".to_owned()
            ),
        ]
    );
    let goal: String = sqlx::query_scalar(
        "SELECT description FROM form_care_plan WHERE id = $1 AND care_plan_type = 'GÓAL'",
    )
    .bind(form)
    .fetch_one(&pool)
    .await
    .expect("goal");
    assert_eq!(goal, "Synthetic goal");
    for sql in [
        "DELETE FROM form_care_plan WHERE id = $1",
        "DELETE FROM forms WHERE form_id = $1 AND formdir = 'CARE_PLÁN'",
    ] {
        sqlx::query(sql)
            .bind(form)
            .execute(&pool)
            .await
            .expect("cleaned");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_care_teams_are_written() {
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
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let me: String = sqlx::query_scalar(
        "UPDATE users SET uuid = coalesce(uuid, gen_random_uuid()) WHERE id = 9450 \
         RETURNING uuid::text",
    )
    .fetch_one(&pool)
    .await
    .expect("own uuid");
    let (_, staff) = api_token(&live, "openid%20user%2FCareTeam.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let team = |members: serde_json::Value| {
        serde_json::json!({
            "resourceType": "CareTeam",
            "name": "Zz team",
            "subject": { "reference": format!("Patient/{VERA}") },
            "participant": members,
        })
    };
    let member = serde_json::json!([{
        "member": { "reference": format!("Practitioner/{me}") },
        "role": [{ "coding": [{ "code": "NÚRSE" }] }],
    }]);
    let (status, _, made) = write("POST", "/CareTeam".to_owned(), team(member)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["providers"][0]["role"], "NÚRSE");
    // FH7.247. Preserve the input role and resolve its title independently.
    assert_eq!(made["providers"][0]["role_title"], "Nurse");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let team_id = made["id"].as_i64().expect("id");
    let (status, _, changed) = write(
        "PUT",
        format!("/CareTeam/{id}"),
        team(serde_json::json!([])),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    let members: Vec<(String, Option<i64>)> = sqlx::query_as(
        "SELECT status, created_by::bigint FROM care_team_member WHERE care_team_id = $1",
    )
    .bind(team_id)
    .fetch_all(&pool)
    .await
    .expect("members");
    assert_eq!(members, vec![("inactive".to_owned(), Some(9450))]);
    for sql in [
        "DELETE FROM care_team_member WHERE care_team_id = $1",
        "DELETE FROM care_teams WHERE id = $1",
    ] {
        sqlx::query(sql)
            .bind(team_id)
            .execute(&pool)
            .await
            .expect("cleaned");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_practitioner_roles_are_written() {
    const CLINIC: &str = "9a0e0000-0000-4000-8000-0000000000f0";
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
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let me: String = sqlx::query_scalar(
        "UPDATE users SET uuid = coalesce(uuid, gen_random_uuid()) WHERE id = 9450 \
         RETURNING uuid::text",
    )
    .fetch_one(&pool)
    .await
    .expect("own uuid");
    let (_, staff) = api_token(&live, "openid%20user%2FPractitionerRole.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let role = |code: &str| {
        serde_json::json!({
            "resourceType": "PractitionerRole",
            "practitioner": { "reference": format!("Practitioner/{me}") },
            "organization": { "reference": format!("Organization/{CLINIC}") },
            "code": [{ "coding": [{ "code": code }] }],
        })
    };
    let (status, _, made) = write("POST", "/PractitionerRole".to_owned(), role("225800000X")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    // FH7.252–FH7.253. An imported marker still prevents a duplicate,
    // and PUT must reuse its sibling even when both field names vary.
    sqlx::query(
        "UPDATE facility_user_ids SET field_id = upper(field_id) \
         WHERE uid = 9450 AND facility_id = 9470",
    )
    .execute(&pool)
    .await
    .expect("imported field names");
    let (status, _, again) =
        write("POST", "/PractitionerRole".to_owned(), role("225800000X")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{again}");
    // A role code is matched without regard to case, as MySQL compares, and
    // stored as its list writes it, so that it is read back (FH7.252).
    let (status, _, changed) =
        write("PUT", format!("/PractitionerRole/{id}"), role("102l00000x")).await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT field_id, field_value FROM facility_user_ids WHERE uid = 9450 \
         AND facility_id = 9470 ORDER BY field_id",
    )
    .fetch_all(&pool)
    .await
    .expect("stored");
    assert_eq!(
        rows,
        vec![
            ("PROVIDER_ID".to_owned(), "9450".to_owned()),
            ("ROLE_CODE".to_owned(), "102L00000X".to_owned()),
        ]
    );
    sqlx::query("DELETE FROM facility_user_ids WHERE uid = 9450 AND facility_id = 9470")
        .execute(&pool)
        .await
        .expect("cleaned");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_persons_are_written() {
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
    let (_, staff) = api_token(&live, "openid%20user%2FPerson.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let person = serde_json::json!({
        "resourceType": "Person",
        "identifier": [{ "system": "http://hl7.org/fhir/sid/us-npi", "value": "1234567893" }],
        "name": [{ "family": "Zzperson", "given": ["Golden"], "prefix": "Dr." }],
        "address": [{ "line": ["1 Main", "Apt 2"], "city": "Lakeside" }],
    });
    let (status, _, made) = write("POST", "/Person".to_owned(), person).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let changed = serde_json::json!({
        "resourceType": "Person",
        "telecom": [{ "system": "email", "value": "zz@example.org" }],
    });
    let (status, _, answered) = write("PUT", format!("/Person/{id}"), changed).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    let stored: (String, String, String, String, String) =
        sqlx::query_as("SELECT npi, lname, title, street, email FROM users WHERE uuid = $1::uuid")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .expect("stored");
    // A prefix given as text is read as PHP indexes a string: its first letter.
    assert_eq!(
        stored,
        (
            "1234567893".to_owned(),
            "Zzperson".to_owned(),
            "D".to_owned(),
            "1 Main".to_owned(),
            "zz@example.org".to_owned()
        )
    );
    sqlx::query("DELETE FROM users WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_medications_are_written() {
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
    let (_, staff) = api_token(&live, "openid%20user%2FMedication.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let drug = serde_json::json!({
        "resourceType": "Medication",
        "status": "active",
        "code": { "text": "Zz salve" },
    });
    let (status, _, made) = write("POST", "/Medication".to_owned(), drug).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let changed = serde_json::json!({
        "resourceType": "Medication",
        "status": "inactive",
        "code": { "coding": [{ "system": "http://www.nlm.nih.gov/research/umls/rxnorm", "code": "197361" }] },
        "form": { "coding": [{ "code": "C28944" }] },
    });
    let (status, _, answered) = write("PUT", format!("/Medication/{id}"), changed).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    let stored: (String, i32, Option<String>, String) = sqlx::query_as(
        "SELECT name, active::int, drug_code, form FROM drugs WHERE uuid = $1::uuid",
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(
        stored,
        (
            "Zz salve".to_owned(),
            0,
            Some("RXCUI:197361".to_owned()),
            "10".to_owned()
        )
    );
    sqlx::query("DELETE FROM drugs WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_devices_are_written() {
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
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(&live, "openid%20user%2FDevice.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let device = serde_json::json!({
        "resourceType": "Device",
        "patient": { "reference": format!("Patient/{VERA}") },
        "type": { "text": "Zz implant" },
        "manufacturer": "Acme/Médical",
    });
    let (status, _, made) = write("POST", "/Device".to_owned(), device).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let changed = serde_json::json!({ "resourceType": "Device", "lotNumber": "L1" });
    let (status, _, answered) = write("PUT", format!("/Device/{id}"), changed).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    assert_eq!(answered["lotNumber"], "L1");
    let stored: (String, String) =
        sqlx::query_as("SELECT title, udi_data FROM lists WHERE uuid = $1::uuid")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .expect("stored");
    // The change replaces the stored elements, as OpenEMR's does.
    assert_eq!(
        stored,
        (
            "Zz implant".to_owned(),
            r#"{"standard_elements":{"lotNumber":"L1"}}"#.to_owned()
        )
    );
    sqlx::query("DELETE FROM lists WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_tasks_are_written() {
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
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(&live, "openid%20user%2FTask.crus").await;
    let write =
        |method: &'static str, path: String, version: Option<&str>, body: serde_json::Value| {
            let mut request = Request::builder()
                .method(method)
                .uri(format!("/apis/default/fhir{path}"))
                .header("authorization", format!("Bearer {staff}"))
                .header("content-type", "application/json");
            if let Some(version) = version {
                request = request.header("if-match", version);
            }
            send(
                &app,
                request.body(Body::from(body.to_string())).expect("request"),
            )
        };
    let task = |status: &str| {
        serde_json::json!({
            "resourceType": "Task",
            "status": status,
            "intent": "order",
            "for": { "reference": format!("Patient/{VERA}") },
            "input": [{ "type": { "text": "Note" }, "valueString": "Call back" }],
        })
    };
    let (status, headers, made) = write("POST", "/Task".to_owned(), None, task("requested")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(
        headers.get("etag").map(|v| v.to_str().unwrap_or_default()),
        Some("W/\"1\"")
    );
    let id = made["id"].as_str().expect("id").to_owned();
    let (status, _, changed) = write(
        "PUT",
        format!("/Task/{id}"),
        Some("W/\"1\""),
        task("in-progress"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    assert_eq!(changed["meta"]["versionId"], "2");
    // The version read before the change is now stale.
    let (status, _, stale) = write(
        "PUT",
        format!("/Task/{id}"),
        Some("W/\"1\""),
        task("completed"),
    )
    .await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED, "{stale}");
    sqlx::raw_sql(
        "DELETE FROM task_input WHERE task_id IN (SELECT id FROM task WHERE patient_id = 9470); \
         DELETE FROM task WHERE patient_id = 9470;",
    )
    .execute(&pool)
    .await
    .expect("cleaned");
}

/// FH7.237, FH7.282, FH7.299. One deleted visit form outweighs a live
/// one. Rows from another patient or directory are unrelated.
async fn deleted_visit(pool: &sqlx::PgPool) -> serde_json::Value {
    sqlx::raw_sql(
        "INSERT INTO forms (id, form_id, pid, encounter, formdir, deleted) VALUES \
          (99510, 9470, 9470, 94701, 'newpatient', 0), \
          (99511, 9470, 9470, 94701, 'NewPátient', 1), \
          (99512, 9472, 9471, 94703, 'NewPátient', 1), \
          (99513, 9472, 9470, 94703, 'vitals', 1)",
    )
    .execute(pool)
    .await
    .expect("synthetic visit forms");
    serde_json::json!({"reference": "Encounter/9a0e0000-0000-4000-8000-0000000000c1"})
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_medication_requests_are_written() {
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
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(&live, "openid%20user%2FMedicationRequest.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let order = |status: &str| {
        serde_json::json!({
            "resourceType": "MedicationRequest",
            "status": status,
            "intent": "order",
            "subject": { "reference": format!("Patient/{VERA}") },
            "medicationCodeableConcept": { "text": "Synthetic tablets" },
            "dosageInstruction": [{ "text": "One daily" }],
        })
    };
    let mut deleted = order("active");
    deleted["encounter"] = deleted_visit(&pool).await;
    let (status, _, refused) = write("POST", "/MedicationRequest".to_owned(), deleted).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    assert!(
        refused["validationErrors"]["encounter"].is_string(),
        "{refused}"
    );
    let (status, _, made) = write("POST", "/MedicationRequest".to_owned(), order("active")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let (status, _, answered) =
        write("PUT", format!("/MedicationRequest/{id}"), order("stopped")).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    let stored: (Option<i32>, Option<String>) = sqlx::query_as(
        "SELECT active, drug_dosage_instructions FROM prescriptions WHERE uuid = $1::uuid",
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(stored, (Some(0), Some("One daily".to_owned())));
    sqlx::query("DELETE FROM prescriptions WHERE uuid = $1::uuid")
        .bind(&id)
        .execute(&pool)
        .await
        .expect("cleaned");
}

/// FH7.59, FH7.295–FH7.296. The imported link and reordered mapping
/// must identify the same reading for POST, PUT and its GET response.
async fn import_vital_mapping(pool: &sqlx::PgPool, id: &str) {
    sqlx::query(
        "UPDATE uuid_mapping SET resource_path = 'code=29463%2D7&category=vital-signs' \
         WHERE uuid = $1::uuid",
    )
    .bind(id)
    .execute(pool)
    .await
    .expect("imported path");
    sqlx::raw_sql("UPDATE forms SET formdir = 'VÍTALS' WHERE formdir = 'vitals' AND id <> 99480")
        .execute(pool)
        .await
        .expect("imported form directory");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_vital_signs_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const VISIT: &str = "9a0e0000-0000-4000-8000-0000000000c1";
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
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(&live, "openid%20user%2FObservation.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let weight = |kilograms: f64| {
        serde_json::json!({
            "resourceType": "Observation",
            "status": "final",
            "category": [{ "coding": [{ "system": "http://terminology.hl7.org/CodeSystem/observation-category", "code": "vital-signs" }] }],
            "code": { "coding": [{ "system": "http://loinc.org", "code": "29463-7" }] },
            "subject": { "reference": format!("Patient/{VERA}") },
            "encounter": { "reference": format!("Encounter/{VISIT}") },
            "effectiveDateTime": "2026-04-01T09:00:00Z",
            "valueQuantity": { "value": kilograms, "unit": "kg" },
        })
    };
    // FH7.295. A mislinked form cannot make POST take another patient's row.
    sqlx::raw_sql(
        "INSERT INTO form_vitals (id, pid, uuid, date) \
           VALUES (99480, 9471, gen_random_uuid(), '2026-04-01 09:00:00'); \
         INSERT INTO forms (id, form_id, pid, encounter, formdir) \
           VALUES (99480, 99480, 9470, 94701, 'vitals')",
    )
    .execute(&pool)
    .await
    .expect("conflicting link in the isolated database");
    let (status, _, made) = write("POST", "/Observation".to_owned(), weight(70.0)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let owner: i64 = sqlx::query_scalar("SELECT pid FROM form_vitals WHERE id = 99480")
        .fetch_one(&pool)
        .await
        .expect("original owner");
    assert_eq!(owner, 9471);
    import_vital_mapping(&pool, &id).await;
    // A second reading of the same vital sign at the same time is refused.
    let (status, _, again) = write("POST", "/Observation".to_owned(), weight(71.0)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{again}");
    assert!(again.to_string().contains(&id), "{again}");
    let (status, _, answered) = write("PUT", format!("/Observation/{id}"), weight(72.0)).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    assert_eq!(answered["id"], id);
    let stored: String = sqlx::query_scalar(
        "SELECT weight::text FROM form_vitals WHERE pid = 9470 ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .expect("stored");
    // Stored in pounds, as OpenEMR stores weight.
    assert_eq!(stored, "158.732829");
    // FH7.295. A deleted encounter stays deleted with an imported spelling.
    sqlx::raw_sql(
        "INSERT INTO forms (id, form_id, pid, encounter, formdir, deleted) \
           VALUES (99481, 9470, 9470, 94701, 'NewPátient', 1)",
    )
    .execute(&pool)
    .await
    .expect("deleted encounter");
    let (status, _, refused) = write("PUT", format!("/Observation/{id}"), weight(73.0)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    assert!(
        refused["validationErrors"]["encounter"].is_string(),
        "{refused}"
    );
    sqlx::raw_sql(
        "DELETE FROM forms WHERE id = 99481 OR (formdir COLLATE openemr_ci = 'vitals' AND pid = 9470); \
         DELETE FROM form_vitals WHERE pid = 9470 OR id = 99480;",
    )
    .execute(&pool)
    .await
    .expect("cleaned");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_encounters_are_written() {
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
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)")
        .execute(&pool)
        .await
        .expect("administrator");
    let (_, staff) = api_token(&live, "openid%20user%2FEncounter.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let visit = |reason: &str| {
        serde_json::json!({
            "resourceType": "Encounter",
            "status": "finished",
            "class": { "code": "AMB" },
            "subject": { "reference": format!("Patient/{VERA}") },
            "period": { "start": "2026-03-01T10:00:00Z" },
            "reasonCode": [{ "text": reason }],
        })
    };
    let (status, _, made) = write("POST", "/Encounter".to_owned(), visit("First visit")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["reason"], "First visit");
    let id = made["euuid"].as_str().expect("euuid").to_owned();
    let (status, _, answered) = write("PUT", format!("/Encounter/{id}"), visit("Changed")).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    assert_eq!(answered["resourceType"], "Encounter");
    let reason: String =
        sqlx::query_scalar("SELECT reason FROM form_encounter WHERE uuid = $1::uuid")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .expect("stored");
    assert_eq!(reason, "Changed");
    for sql in [
        "DELETE FROM forms WHERE formdir = 'newpatient' AND encounter = \
         (SELECT encounter FROM form_encounter WHERE uuid = $1::uuid)",
        "DELETE FROM form_encounter WHERE uuid = $1::uuid",
    ] {
        sqlx::query(sql)
            .bind(&id)
            .execute(&pool)
            .await
            .expect("cleaned");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_service_requests_are_written() {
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
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (_, staff) = api_token(&live, "openid%20user%2FServiceRequest.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let order = |codes: serde_json::Value| {
        serde_json::json!({
            "resourceType": "ServiceRequest",
            "status": "active",
            "intent": "order",
            "subject": { "reference": format!("Patient/{VERA}") },
            "code": { "coding": codes },
        })
    };
    let glucose = serde_json::json!([{ "system": "http://loinc.org", "code": "2345-7", "display": "Glucose" }]);
    let mut deleted = order(glucose.clone());
    deleted["encounter"] = deleted_visit(&pool).await;
    let (status, _, refused) = write("POST", "/ServiceRequest".to_owned(), deleted).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    assert!(
        refused["validationErrors"]["encounter"].is_string(),
        "{refused}"
    );
    let mut active = order(glucose);
    active["encounter"] =
        serde_json::json!({"reference": "Encounter/9a0e0000-0000-4000-8000-0000000000c3"});
    let (status, _, made) = write("POST", "/ServiceRequest".to_owned(), active).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let two = serde_json::json!([
        { "system": "http://loinc.org", "code": "718-7", "display": "Hemoglobin" },
        { "system": "http://loinc.org", "code": "4548-4" },
    ]);
    let (status, _, answered) = write("PUT", format!("/ServiceRequest/{id}"), order(two)).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    assert_eq!(answered["resourceType"], "ServiceRequest");
    // The change replaces the order's codes.
    let codes: Vec<String> = sqlx::query_scalar(
        "SELECT c.procedure_code FROM procedure_order_code c \
         JOIN procedure_order o ON o.procedure_order_id = c.procedure_order_id \
         WHERE o.uuid = $1::uuid ORDER BY c.procedure_order_seq",
    )
    .bind(&id)
    .fetch_all(&pool)
    .await
    .expect("stored");
    assert_eq!(codes, ["718-7", "4548-4"]);
    for sql in [
        "DELETE FROM procedure_order_code WHERE procedure_order_id = \
         (SELECT procedure_order_id FROM procedure_order WHERE uuid = $1::uuid)",
        "DELETE FROM procedure_order WHERE uuid = $1::uuid",
    ] {
        sqlx::query(sql)
            .bind(&id)
            .execute(&pool)
            .await
            .expect("cleaned");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_coverages_are_written() {
    const ZED: &str = "9a0e0000-0000-4000-8000-0000000099c1";
    const PAYER: &str = "9a0e0000-0000-4000-8000-0000000099c2";
    const SETUP: &str = "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450); \
         DELETE FROM insurance_data WHERE pid = 9971; \
         DELETE FROM patient_data WHERE pid = 9971; \
         DELETE FROM insurance_companies WHERE id = 9971; \
         INSERT INTO patient_data (id, pid, uuid, fname, lname, dob, sex, street, postal_code, city, state) \
         VALUES (9971, 9971, '9a0e0000-0000-4000-8000-0000000099c1', 'Zed', 'Zzcover', '1970-01-02', \
           'Male', '1 Cover St', '90210', 'Lakeside', 'CA'); \
         INSERT INTO insurance_companies (id, uuid, name) \
         VALUES (9971, '9a0e0000-0000-4000-8000-0000000099c2', 'Zz Payer');";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    sqlx::raw_sql(SETUP)
        .execute(&pool)
        .await
        .expect("patient and payer");
    let (_, staff) = api_token(&live, "openid%20user%2FCoverage.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let policy = |plan: &str| {
        serde_json::json!({
            "resourceType": "Coverage",
            "beneficiary": { "reference": format!("Patient/{ZED}") },
            "payor": [{ "reference": format!("Organization/{PAYER}") }],
            "subscriberId": "ZC-1",
            "relationship": { "coding": [{ "code": "self" }] },
            "order": 1,
            "period": { "start": "2024-01-01" },
            "class": [{ "type": { "coding": [{ "code": "plan" }] }, "value": plan }],
        })
    };
    let (status, _, made) = write("POST", "/Coverage".to_owned(), policy("First Plan")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    // The subscriber, the patient, is filled from the patient.
    assert_eq!(made["subscriber_street"], "1 Cover St");
    assert_eq!(made["accept_assignment"], "TRUE");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    let (status, _, answered) =
        write("PUT", format!("/Coverage/{id}"), policy("Second Plan")).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    assert_eq!(answered["resourceType"], "Coverage");
    let plan: String =
        sqlx::query_scalar("SELECT plan_name FROM insurance_data WHERE uuid = $1::uuid")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .expect("stored");
    assert_eq!(plan, "Second Plan");
    sqlx::raw_sql(
        "DELETE FROM insurance_data WHERE pid = 9971; \
         DELETE FROM patient_data WHERE pid = 9971; \
         DELETE FROM insurance_companies WHERE id = 9971;",
    )
    .execute(&pool)
    .await
    .expect("cleaned");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_appointments_are_written() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const CLINIC: &str = "9a0e0000-0000-4000-8000-0000000097a1";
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
    sqlx::raw_sql(
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450); \
         DELETE FROM facility WHERE id = 9971; \
         INSERT INTO facility (id, uuid, name) \
         VALUES (9971, '9a0e0000-0000-4000-8000-0000000097a1', 'Zz Appointment Clinic');",
    )
    .execute(&pool)
    .await
    .expect("physician and clinic");
    let (_, staff) = api_token(&live, "openid%20user%2FAppointment.crus").await;
    let body = serde_json::json!({
        "resourceType": "Appointment",
        "status": "booked",
        "start": "2027-03-04T09:30:00Z",
        "end": "2027-03-04T10:15:00Z",
        "comment": "<i>Fasting</i>",
        "participant": [
            { "actor": { "reference": format!("Patient/{VERA}") } },
            { "actor": { "reference": format!("Location/{CLINIC}") } },
        ],
    });
    let request = Request::builder()
        .method("POST")
        .uri("/apis/default/fhir/Appointment")
        .header("authorization", format!("Bearer {staff}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("request");
    let (status, _, made) = send(&app, request).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["pc_apptstatus"], "*");
    assert_eq!(made["pc_duration"], 2700);
    assert_eq!(made["pc_hometext"], "Fasting");
    assert_eq!(made["pc_facility"], 9971);
    let eid = made["pc_eid"].as_i64().expect("pc_eid");
    let stored: (String, i32, String) = sqlx::query_as(
        "SELECT pc_title, pc_billing_location::int, pc_endtime::text \
         FROM openemr_postcalendar_events WHERE pc_eid = $1",
    )
    .bind(eid)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(
        stored,
        ("Office Visit".to_owned(), 9971, "10:15:00".to_owned())
    );
    for sql in [
        "DELETE FROM openemr_postcalendar_events WHERE pc_eid = $1",
        "DELETE FROM facility WHERE id = 9971 AND $1 > 0",
    ] {
        sqlx::query(sql)
            .bind(eid)
            .execute(&pool)
            .await
            .expect("cleaned");
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn fhir_related_persons_are_written() {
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
    sqlx::raw_sql("INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (12, 9450)")
        .execute(&pool)
        .await
        .expect("physician");
    let (_, staff) = api_token(&live, "openid%20user%2FRelatedPerson.crus").await;
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let kin = |phone: &str| {
        serde_json::json!({
            "resourceType": "RelatedPerson",
            "patient": { "reference": format!("Patient/{VERA}") },
            "relationship": [{ "coding": [{ "system": "http://terminology.hl7.org/CodeSystem/v3-RoleCode", "code": "MTH" }] }],
            "name": [{ "family": "Zzkin", "given": ["Ann"] }],
            "telecom": [{ "value": phone }],
            "address": [{ "line": ["1 Kin St"], "city": "Lakeside" }],
        })
    };
    let (status, _, made) = write("POST", "/RelatedPerson".to_owned(), kin("555-0001")).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let id = made["uuid"].as_str().expect("uuid").to_owned();
    // FH7.268–FH7.270. Imported table names match on read and write,
    // but submitted relationships are exact PHP array keys.
    sqlx::raw_sql(
        "UPDATE contact SET foreign_table_name = upper(foreign_table_name); \
         UPDATE contact_relation SET target_table = upper(target_table)",
    )
    .execute(&pool)
    .await
    .expect("imported contacts in the isolated database");
    let mut update = kin("555-0002");
    update["relationship"][0]["coding"][0]["code"] = serde_json::json!("mth");
    let path = format!("/RelatedPerson/{id}");
    let (status, _, refused) = write("PUT", path.clone(), update.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    update["relationship"][0]["coding"][0]["code"] = serde_json::json!("FTH");
    update["active"] = serde_json::json!(false);
    let (status, _, answered) = write("PUT", path, update).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    assert_eq!(answered["relationship"][0]["coding"][0]["code"], "FTH");
    assert_eq!(answered["active"], false);
    // The change replaces the person's telephones and addresses.
    let points: (Vec<String>, i64) = sqlx::query_as(
        "SELECT array(SELECT t.value FROM contact_telecom t WHERE t.contact_id = c.id), \
           (SELECT count(*) FROM contact_address a WHERE a.contact_id = c.id) \
         FROM contact c JOIN person p ON c.foreign_table_name = 'PERSON' AND c.foreign_id = p.id \
         WHERE p.uuid = $1::uuid",
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .expect("stored");
    assert_eq!(points, (vec!["555-0002".to_owned()], 1));
    for sql in [
        "DELETE FROM contact_relation WHERE target_table = 'PERSON' \
         AND target_id = (SELECT id FROM person WHERE uuid = $1::uuid)",
        "DELETE FROM person WHERE uuid = $1::uuid",
    ] {
        sqlx::query(sql)
            .bind(&id)
            .execute(&pool)
            .await
            .expect("cleaned");
    }
}

async fn assert_w04_immunization_dose_units(
    app: &axum::Router,
    pool: &sqlx::PgPool,
    staff: &str,
    patient: &str,
) {
    let imm = |dose: serde_json::Value| {
        serde_json::json!({
            "resourceType": "Immunization",
            "status": "completed",
            "vaccineCode": { "coding": [{ "system": "http://hl7.org/fhir/sid/cvx", "code": "208" }] },
            "patient": { "reference": format!("Patient/{patient}") },
            "occurrenceDateTime": "2026-01-02T10:00:00Z",
            "doseQuantity": dose,
        })
    };
    let post = |body: serde_json::Value| {
        let request = Request::builder()
            .method("POST")
            .uri("/apis/default/fhir/Immunization")
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(app, request)
    };
    // Exact code mismatch (wrong case) and inactive unit must both be refused.
    for dose in [
        serde_json::json!({ "value": 1, "code": "syntheticunit" }),
        serde_json::json!({ "value": 1, "unit": "InactiveUnit" }),
    ] {
        let (status, _, refused) = post(imm(dose)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    }
    // Unit text without code matches ASCII case-insensitively under 'DRÚG_UNITS'.
    let (status, _, made) = post(imm(
        serde_json::json!({ "value": 1, "unit": "syntheticunit" }),
    ))
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let imm_uuid = made["uuid"].as_str().expect("uuid");
    let stored_unit: Option<String> = sqlx::query_scalar(
        "SELECT amount_administered_unit FROM immunizations WHERE uuid = $1::uuid",
    )
    .bind(imm_uuid)
    .fetch_one(pool)
    .await
    .expect("stored unit");
    assert_eq!(stored_unit.as_deref(), Some("99630"));
}

async fn assert_w04_other_fhir_writes(
    app: &axum::Router,
    staff: &str,
    patient: &str,
    (dev_uuid, org_uuid, fac_uuid): (&str, &str, &str),
) {
    let write = |method: &'static str, path: String, body: serde_json::Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(app, request)
    };
    let (status, _, updated) = write(
        "PUT",
        format!("/Device/{dev_uuid}"),
        serde_json::json!({
            "resourceType": "Device",
            "id": dev_uuid,
            "patient": { "reference": format!("Patient/{patient}") },
            "type": { "text": "Updated synthetic implant" },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");

    let (status, _, dup) = write(
        "POST",
        "/RelatedPerson".to_owned(),
        serde_json::json!({
            "resourceType": "RelatedPerson",
            "patient": { "reference": format!("Patient/{patient}") },
            "relationship": [{ "coding": [{ "system": "http://terminology.hl7.org/CodeSystem/v3-RoleCode", "code": "MTH" }] }],
            "name": [{ "family": "garcia99630", "given": ["jose"] }],
            "birthDate": "1980-01-01",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{dup}");
    assert!(
        dup["validationErrors"]["duplicate"]
            .as_str()
            .is_some_and(|s| s.contains("99630")),
        "{dup}"
    );

    let (status, _, appt) = write(
        "POST",
        "/Appointment".to_owned(),
        serde_json::json!({
            "resourceType": "Appointment",
            "status": "booked",
            "appointmentType": { "coding": [{ "code": "syn_appt_99630", "display": "Synthetic Appt" }] },
            "start": "2026-06-01T10:00:00Z",
            "end": "2026-06-01T10:30:00Z",
            "comment": "Synthetic visit",
            "participant": [
                { "actor": { "reference": format!("Patient/{patient}") } },
                { "actor": { "reference": format!("Location/{fac_uuid}") } },
            ],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{appt}");
    assert_eq!(appt["pc_catid"], 99630, "{appt}");

    let (status, _, refused) = write(
        "POST",
        "/Task".to_owned(),
        serde_json::json!({
            "resourceType": "Task",
            "status": "requested",
            "intent": "order",
            "for": { "reference": format!("Patient/{patient}") },
            "owner": { "reference": format!("Practitioner/{org_uuid}") },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
}

/// `FH7.231`, `FH7.265`, `FH7.268`, `FH7.272`, `FH7.303` (`W-04`):
/// immunization `drug_units` (`list_id` collated, `DoseUnit::optionFor`
/// exact on `code` and ASCII case-insensitive on `unit`), device updates,
/// related-person duplicate checks, appointment categories and Task
/// Practitioner checks against `external_org`.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn w04_fhir_writes_match_collated_lists_and_exact_dose_codes() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const DEV_UUID: &str = "00000000-0000-4000-8000-000000099630";
    const ORG_UUID: &str = "00000000-0000-4000-8000-000000099631";
    const FAC_UUID: &str = "00000000-0000-4000-8000-000000099632";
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
    sqlx::raw_sql(
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450); \
         INSERT INTO list_options (list_id, option_id, title, seq, activity) VALUES \
           ('DRÚG_UNITS', '99630', 'SyntheticUnit', 1, 1), \
           ('DRÚG_UNITS', '99631', 'InactiveUnit', 2, 0); \
         INSERT INTO lists (id, pid, uuid, type, title, activity) VALUES \
           (99630, (SELECT pid FROM patient_data WHERE uuid = '9a0e0000-0000-4000-8000-0000000000ba'::uuid), \
            '00000000-0000-4000-8000-000000099630'::uuid, 'MÉDICAL_DEVICE', 'Synthetic implant', 1); \
         INSERT INTO person (id, uuid, first_name, last_name, birth_date, active) VALUES \
           (99630, '00000000-0000-4000-8000-000000099633'::uuid, 'José', 'García99630', '1980-01-01', 1); \
         INSERT INTO openemr_postcalendar_categories (pc_catid, pc_constant_id, pc_catname, pc_cattype, pc_active, pc_seq) VALUES \
           (99630, 'SYN_APPT_99630', 'Synthetic Appt', 0, 1, 1); \
         INSERT INTO facility (id, uuid, name) VALUES \
           (99630, '00000000-0000-4000-8000-000000099632'::uuid, 'Synthetic Clinic'); \
         INSERT INTO users (id, uuid, username, organization, abook_type, active) VALUES \
           (99631, '00000000-0000-4000-8000-000000099631'::uuid, '', 'External Org', 'ÉXTERNAL_ORG', 1);",
    )
    .execute(&pool)
    .await
    .expect("synthetic rows");

    let (_, staff) = api_token(
        &live,
        "openid%20user%2FImmunization.crus%20user%2FDevice.crus%20user%2FRelatedPerson.crus%20user%2FAppointment.crus%20user%2FTask.crus",
    )
    .await;
    assert_w04_immunization_dose_units(&app, &pool, &staff, VERA).await;
    assert_w04_other_fhir_writes(&app, &staff, VERA, (DEV_UUID, ORG_UUID, FAC_UUID)).await;
}

/// A referral of Vera's by the staff user to another practitioner, and its
/// own task.
const REFERRAL: &str = "
INSERT INTO users (id, uuid, username, password, fname, lname, npi, active) VALUES
  (9486, '9a0e0000-0000-4000-8000-0000000000d6', 'fh7_recipient', '', 'Synthetic', 'Recipient', '9999999986', 1);
INSERT INTO transactions (id, uuid, title, pid, date) VALUES
  (9486, '9a0e0000-0000-4000-8000-0000000000d7', 'LBTref', 9470, '2026-01-02 00:00:00');
INSERT INTO lbt_data (form_id, field_id, field_value) VALUES
  (9486, 'refer_from', '9450'), (9486, 'refer_to', '9486'), (9486, 'refer_date', '2026-01-02');
INSERT INTO task (id, uuid, status, intent, code, code_system, patient_id, focus_type, focus_uuid, owner_type, owner_uuid, version) VALUES
  (9486, '9a0e0000-0000-4000-8000-0000000000d8', 'requested', 'order', 'fulfill', 'http://hl7.org/fhir/CodeSystem/task-code', 9470,
   'ServiceRequest', '9a0e0000-0000-4000-8000-0000000000d7', 'Practitioner', '9a0e0000-0000-4000-8000-0000000000d6', 1);";

/// `FH7.342`, `FH7.343`: a referral's own task keeps what ties it to the
/// referral, and its referrer is told what became of it.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_referrals_task_is_answered_and_its_referrer_told() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
        ("fhir_referral_tasks", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [
        PROBLEMS_GONE,
        VISITS_GONE,
        VISITS,
        PROBLEMS,
        REFERRAL,
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)",
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let (_, staff) = api_token(&live, "openid%20user%2FTask.crus").await;
    let put = |body: serde_json::Value| {
        let request = Request::builder()
            .method("PUT")
            .uri("/apis/default/fhir/Task/9a0e0000-0000-4000-8000-0000000000d8")
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json");
        send(
            &app,
            request.body(Body::from(body.to_string())).expect("request"),
        )
    };
    let task = |status: &str, reason: &str| {
        serde_json::json!({
            "resourceType": "Task", "status": status, "intent": "order",
            "statusReason": { "text": reason },
            "code": { "coding": [{ "system": "http://hl7.org/fhir/CodeSystem/task-code", "code": "fulfill" }] },
            "for": { "reference": format!("Patient/{VERA}") },
            "focus": { "reference": "ServiceRequest/9a0e0000-0000-4000-8000-0000000000d7" },
            "owner": { "reference": "Practitioner/9a0e0000-0000-4000-8000-0000000000d6" },
        })
    };
    let notes = async || -> Vec<(String, String, String, i16, i16)> {
        sqlx::query_as(
            "SELECT regexp_replace(body, '^[-0-9]+ [0-9:]+ ', ''), assigned_to, title, authorized, activity \
             FROM pnotes WHERE pid = 9470 AND title = 'Referral' ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .expect("notes")
    };

    let mut moved = task("accepted", "");
    moved["owner"] =
        serde_json::json!({ "reference": "Practitioner/9a0e0000-0000-4000-8000-0000000000a9" });
    moved["code"] = serde_json::Value::Null;
    let (status, _, refused) = put(moved).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    let errors = &refused["validationErrors"];
    assert_eq!(
        errors["code"], "Task.code can't change on a referral's Task",
        "{refused}"
    );
    assert!(errors["owner"].is_string(), "{refused}");
    assert_eq!(notes().await, [], "nothing changed, so no one is told");

    let (status, _, accepted) = put(task("accepted", "")).await;
    assert_eq!(status, StatusCode::OK, "{accepted}");
    // Neither the same status again nor one with no notice says anything.
    for status in ["accepted", "in-progress"] {
        assert_eq!(put(task(status, "")).await.0, StatusCode::OK);
    }
    let (status, _, rejected) = put(task("rejected", "No  room\nthis month")).await;
    assert_eq!(status, StatusCode::OK, "{rejected}");
    let (from, to): (String, String) =
        sqlx::query_as("SELECT username, username FROM users WHERE id = 9450")
            .fetch_one(&pool)
            .await
            .expect("staff");
    let said = |what: &str| {
        let body = format!(
            "({from} to {to}) The Task for the referral to Synthetic Recipient made on 2026-01-02 was marked {what}"
        );
        (body, to.clone(), "Referral".to_owned(), 0, 1)
    };
    assert_eq!(
        notes().await,
        [said("accepted."), said("rejected: No room this month")]
    );

    // With the setting off the task still changes, and no one is told.
    sqlx::raw_sql("UPDATE globals SET gl_value = '0' WHERE gl_name = 'fhir_referral_tasks'; UPDATE task SET status = 'requested' WHERE id = 9486")
        .execute(&pool)
        .await
        .expect("off");
    assert_eq!(put(task("completed", "")).await.0, StatusCode::OK);
    assert_eq!(notes().await.len(), 2);

    untold_and_unlocked(&pool, &put, &task, &notes).await;
}

/// A task whose owner the referral does not name tells no one, and one whose
/// referral is gone is locked in nothing.
async fn untold_and_unlocked<S, T, N>(pool: &sqlx::PgPool, put: &S, task: &T, notes: &N)
where
    S: AsyncFn(serde_json::Value) -> (StatusCode, axum::http::HeaderMap, serde_json::Value),
    T: Fn(&str, &str) -> serde_json::Value,
    N: AsyncFn() -> Vec<(String, String, String, i16, i16)>,
{
    sqlx::raw_sql("UPDATE globals SET gl_value = '1' WHERE gl_name = 'fhir_referral_tasks'; UPDATE lbt_data SET field_value = '9450' WHERE form_id = 9486 AND field_id = 'refer_to'; UPDATE task SET status = 'requested' WHERE id = 9486")
        .execute(pool)
        .await
        .expect("sent elsewhere");
    let (status, _, failed) = put(task("failed", "")).await;
    assert_eq!(status, StatusCode::OK, "{failed}");
    assert_eq!(notes().await.len(), 2);

    // With the referral gone, its task is any other: nothing is locked.
    sqlx::raw_sql("DELETE FROM transactions WHERE id = 9486; UPDATE task SET status = 'requested' WHERE id = 9486")
        .execute(pool)
        .await
        .expect("gone");
    let mut free = task("accepted", "");
    free["code"] = serde_json::Value::Null;
    // It names the gone referral no longer: a task cannot name what is not.
    free["focus"] = serde_json::Value::Null;
    let (status, _, freed) = put(free).await;
    assert_eq!(status, StatusCode::OK, "{freed}");
}

/// Another's task and referral, and one sent to the entry with no task.
const OTHERS: &str = "
INSERT INTO transactions (id, uuid, title, pid, date) VALUES
  (9487, '9a0e0000-0000-4000-8000-0000000000da', 'LBTref', 9470, '2026-01-03 00:00:00'),
  (9488, '9a0e0000-0000-4000-8000-0000000000db', 'LBTref', 9470, '2026-01-04 00:00:00');
INSERT INTO lbt_data (form_id, field_id, field_value) VALUES
  (9487, 'refer_to', '9486'), (9488, 'refer_to', '9450');
INSERT INTO task (id, uuid, status, intent, code, patient_id, focus_type, focus_uuid, owner_type, owner_uuid, version)
  SELECT 9488, '9a0e0000-0000-4000-8000-0000000000d9', 'requested', 'order', 'fulfill', 9470,
   'ServiceRequest', '9a0e0000-0000-4000-8000-0000000000db', 'Practitioner', uuid, 1 FROM users WHERE id = 9450;
INSERT INTO procedure_order (procedure_order_id, uuid, patient_id, date_ordered) VALUES
  (9486, '9a0e0000-0000-4000-8000-0000000000dc', 9470, '2026-01-05');";
const OWN: &str = "9a0e0000-0000-4000-8000-0000000000d8";
const OTHER: &str = "9a0e0000-0000-4000-8000-0000000000d9";
const REFERRED: &str = "9a0e0000-0000-4000-8000-0000000000d7";

/// `AP6.15`, `FH7.344`, `FH7.345`: a client limited to an address book
/// entry reads that entry's tasks and the referrals sent to it, and answers
/// its tasks, and is given nothing else.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_address_book_client_has_its_own_tasks_and_referrals() {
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
    for sql in [
        PROBLEMS_GONE,
        VISITS_GONE,
        VISITS,
        PROBLEMS,
        "UPDATE users SET uuid = coalesce(uuid, gen_random_uuid()) WHERE id = 9450",
        REFERRAL,
        OTHERS,
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)",
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let (_, staff) = api_token(
        &live,
        "openid%20user%2FTask.crus%20user%2FServiceRequest.crus%20user%2FPatient.rs",
    )
    .await;
    let (_, all) = fhir_get(&app, &staff, "/Task").await;
    assert_eq!(bundled(&all), [OWN, OTHER], "{all}");
    let (_, all) = fhir_get(&app, &staff, "/ServiceRequest").await;
    assert_eq!(
        bundled(&all).len(),
        4,
        "an order and three referrals: {all}"
    );

    sqlx::raw_sql(
        "UPDATE oauth_clients SET address_book_uuid = '9a0e0000-0000-4000-8000-0000000000d6'",
    )
    .execute(&pool)
    .await
    .expect("limited");
    for (path, found) in [
        ("/Task".to_owned(), vec![OWN]),
        (format!("/Task?_id={OTHER}"), vec![]),
        (format!("/Task?patient={VERA}"), vec![OWN]),
        ("/ServiceRequest".to_owned(), vec![REFERRED]),
    ] {
        let (status, body) = fhir_get(&app, &staff, &path).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        assert_eq!(bundled(&body), found, "{path}");
    }
    for (path, wanted) in [
        (format!("/Task/{OWN}"), StatusCode::OK),
        (format!("/Task/{OTHER}"), StatusCode::NOT_FOUND),
        (format!("/ServiceRequest/{REFERRED}"), StatusCode::OK),
        (
            "/ServiceRequest/9a0e0000-0000-4000-8000-0000000000da".to_owned(),
            StatusCode::NOT_FOUND,
        ),
        (
            "/ServiceRequest/9a0e0000-0000-4000-8000-0000000000dc".to_owned(),
            StatusCode::NOT_FOUND,
        ),
        ("/Patient".to_owned(), StatusCode::FORBIDDEN),
        (format!("/Patient/{VERA}"), StatusCode::FORBIDDEN),
    ] {
        let (status, body) = fhir_get(&app, &staff, &path).await;
        assert_eq!(status, wanted, "{path}: {body}");
    }

    writes_are_limited_to_the_entry(&app, &staff, VERA).await;
}

/// `FH7.345`: the client may answer the entry's task, and that alone.
async fn writes_are_limited_to_the_entry(app: &axum::Router, staff: &str, patient: &str) {
    let write = |method: &'static str, path: String, owner: &str| {
        let body = serde_json::json!({
            "resourceType": "Task", "status": "accepted", "intent": "order",
            "code": { "coding": [{ "system": "http://hl7.org/fhir/CodeSystem/task-code", "code": "fulfill" }] },
            "for": { "reference": format!("Patient/{patient}") },
            "focus": { "reference": format!("ServiceRequest/{REFERRED}") },
            "owner": { "reference": owner },
        });
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json");
        send(
            app,
            request.body(Body::from(body.to_string())).expect("request"),
        )
    };
    let entry = "Practitioner/9a0e0000-0000-4000-8000-0000000000d6";
    let (status, _, body) = write("PUT", format!("/Task/{OTHER}"), entry).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, _, body) = write("POST", "/Task".to_owned(), entry).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let given = format!("Patient/{patient}");
    let (status, _, body) = write("PUT", format!("/Task/{OWN}"), &given).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(
        body["validationErrors"]["owner"],
        "Task.owner can't change: this client is limited to its own tasks"
    );
    let (status, _, body) = write("PUT", format!("/Task/{OWN}"), entry).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "accepted");
}

/// `AP6.139`–`AP6.142`: a referral saved by the standard API gives its
/// recipient a task, moves it with the referral, and tells them.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_saved_referral_makes_its_recipients_task() {
    // Two recipients, one with an email address; the referrer has an NPI.
    const PEOPLE: &str = "
UPDATE users SET npi = '9999999950', uuid = coalesce(uuid, gen_random_uuid()) WHERE id = 9450;
INSERT INTO users (id, username, password, fname, lname, npi, abook_type, email, active) VALUES
  (9487, '', '', 'Synthetic', 'First', '9999999987', 'spe', 'first@recipient.example', 1),
  (9488, '', '', 'Synthetic', 'Second', '9999999988', 'spe', '', 1);";
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
        ("fhir_referral_tasks", "1"),
        ("fhir_referral_notify_recipient", "1"),
        ("patient_reminder_sender_email", "practice@emr.example"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [
        PROBLEMS_GONE,
        VISITS_GONE,
        VISITS,
        PROBLEMS,
        PEOPLE,
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)",
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let (_, staff) = api_token(&live, "openid%20api%3Aoemr%20user%2Ftransaction.crus").await;
    let save = |method: &'static str, path: String, to: &str| {
        let body = serde_json::json!({
            "type": "LBTref", "groupname": "Default", "referralDate": "2026-01-02",
            "body": "Synthetic reason", "referByNpi": "9999999950", "referToNpi": to,
        });
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/api{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json");
        send(
            &app,
            request.body(Body::from(body.to_string())).expect("request"),
        )
    };
    // Each task's owner, status, reason and version, oldest first.
    let tasks = || async {
        sqlx::query_as::<_, (i64, String, Option<String>, i32)>(
            "SELECT u.id::bigint, k.status, k.status_reason, k.version FROM task k \
               JOIN users u ON u.uuid = k.owner_uuid WHERE k.patient_id = 9470 ORDER BY k.id",
        )
        .fetch_all(&pool)
        .await
        .expect("tasks")
    };
    let requested = |owner: i64| (owner, "requested".to_owned(), None, 1);
    let moved = |owner: i64| {
        let why = "The referral was sent to another recipient.".to_owned();
        (owner, "cancelled".to_owned(), Some(why), 2)
    };

    let (status, _, body) = save("POST", "/patient/9470/transaction".into(), "9999999987").await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["data"][0]["id"].as_i64().expect("id");
    assert_eq!(tasks().await, [requested(9487)]);
    // Saved again, it keeps the task it has.
    let path = format!("/transaction/{id}");
    let (status, _, body) = save("PUT", path.clone(), "9999999987").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(tasks().await, [requested(9487)]);
    save("PUT", path.clone(), "9999999988").await;
    assert_eq!(tasks().await, [moved(9487), requested(9488)]);
    let told: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT outcome, address FROM referral_notice WHERE transaction_id = $1 ORDER BY id",
    )
    .bind(id)
    .fetch_all(&pool)
    .await
    .expect("notices");
    let first = "first@recipient.example".to_owned();
    assert_eq!(
        told,
        [
            ("email_queued".to_owned(), Some(first.clone())),
            ("no_address".to_owned(), None)
        ]
    );
    let queued: Vec<String> =
        sqlx::query_scalar("DELETE FROM email_queue WHERE recipient = $1 RETURNING body")
            .bind(&first)
            .fetch_all(&pool)
            .await
            .expect("queue");
    assert_eq!(queued.len(), 1, "{queued:?}");

    // Off, a save makes none, and still cancels one sent elsewhere.
    sqlx::raw_sql("UPDATE globals SET gl_value = '0' WHERE gl_name = 'fhir_referral_tasks'")
        .execute(&pool)
        .await
        .expect("off");
    save("PUT", path, "9999999987").await;
    assert_eq!(tasks().await, [moved(9487), moved(9488)]);
    save("POST", "/patient/9470/transaction".into(), "9999999987").await;
    assert_eq!(tasks().await.len(), 2);
}

/// `FH7.347`: a token bound to one patient changes no other's device, even
/// in the bound patient's name.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_bound_token_leaves_anothers_device() {
    const DEVICES: &str = "
INSERT INTO lists (id, uuid, pid, type, title, activity) VALUES
  (9476, '9a0e0000-0000-4000-8000-0000000000e6', 9470, 'medical_device', 'Synthetic own', 1),
  (9477, '9a0e0000-0000-4000-8000-0000000000e7', 9471, 'medical_device', 'Synthetic other', 1);";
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
        DEVICES,
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)",
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let (id, staff) = api_token(&live, "openid%20launch%2Fpatient%20user%2FDevice.crus").await;
    let vera = "9a0e0000-0000-4000-8000-0000000000ba";
    sqlx::query("UPDATE api_token SET context = $1 WHERE client_id = $2")
        .bind(serde_json::json!({ "patient": vera }).to_string())
        .bind(&id)
        .execute(&pool)
        .await
        .expect("bound");
    let body = serde_json::json!({
        "resourceType": "Device", "type": { "text": "Changed" },
        "patient": { "reference": format!("Patient/{vera}") },
    });
    for (device, wanted) in [("e6", StatusCode::OK), ("e7", StatusCode::NOT_FOUND)] {
        let request = Request::put(format!(
            "/apis/default/fhir/Device/9a0e0000-0000-4000-8000-0000000000{device}"
        ))
        .header("authorization", format!("Bearer {staff}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("request");
        let (status, _, answer) = send(&app, request).await;
        assert_eq!(status, wanted, "{device}: {answer}");
    }
    let titles: Vec<String> =
        sqlx::query_scalar("SELECT title FROM lists WHERE id IN (9476, 9477) ORDER BY id")
            .fetch_all(&pool)
            .await
            .expect("titles");
    assert_eq!(titles, ["Changed", "Synthetic other"]);
}

/// `FH7.347`: a token bound to one patient writes for no other.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_token_bound_to_a_patient_writes_for_no_other() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const WALT: &str = "9a0e0000-0000-4000-8000-0000000000bb";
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
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)",
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let bind = async |id: &str| {
        sqlx::query("UPDATE api_token SET context = $1 WHERE client_id = $2")
            .bind(serde_json::json!({ "patient": VERA }).to_string())
            .bind(id)
            .execute(&pool)
            .await
            .expect("bound");
    };
    let write = |token: &str, member: &str, patient: &str| {
        let mut body = serde_json::json!({
            "resourceType": "Task", "status": "requested", "intent": "order",
            "code": { "coding": [{ "system": "http://hl7.org/fhir/CodeSystem/task-code", "code": "fulfill" }] },
        });
        body[member] = serde_json::json!({ "reference": format!("Patient/{patient}") });
        let request = Request::post("/apis/default/fhir/Task")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json");
        send(
            &app,
            request.body(Body::from(body.to_string())).expect("request"),
        )
    };
    let text = |body: &serde_json::Value| {
        let text = body["issue"][0]["details"]["text"].as_str();
        text.map_or_default(str::to_owned)
    };

    let (id, staff) = api_token(&live, "openid%20launch%2Fpatient%20user%2FTask.crus").await;
    // Not bound yet: the user's own rights decide.
    let (status, _, body) = write(&staff, "for", WALT).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    bind(&id).await;
    let (status, _, body) = write(&staff, "for", WALT).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(
        text(&body),
        "Patient reference in request body does not match the token-bound patient"
    );
    let (status, _, body) = write(&staff, "description", VERA).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(
        text(&body),
        "Request body must name the token-bound patient for this resource"
    );
    let (status, _, body) = write(&staff, "for", VERA).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // FH7.351: a patient who is gone leaves the token no other.
    sqlx::query("UPDATE api_token SET context = $1 WHERE client_id = $2")
        .bind(r#"{"patient":"9a0e0000-0000-4000-8000-00000000dead"}"#)
        .bind(&id)
        .execute(&pool)
        .await
        .expect("bound to no one");
    let (status, _, body) = write(&staff, "for", WALT).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(text(&body), "The token's patient can't be reached");

    let made: i64 =
        sqlx::query_scalar("SELECT count(*) FROM task WHERE patient_id IN (9470, 9471)")
            .fetch_one(&pool)
            .await
            .expect("tasks");
    assert_eq!(made, 2);
}

/// `FH7.347`: a body names the bound patient where the resource's own patient
/// is read, and hides no other: a care team is not another patient's.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_bound_token_leaves_anothers_care_team() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const WALT: &str = "9a0e0000-0000-4000-8000-0000000000bb";
    const TEAM: &str = "9a0e0000-0000-4000-8000-0000000007c1";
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
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9450)",
        "INSERT INTO care_teams (uuid, pid, team_name, status) VALUES \
           ('9a0e0000-0000-4000-8000-0000000007c1', 9471, 'Zz theirs', 'active')",
    ] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let me: String = sqlx::query_scalar(
        "UPDATE users SET uuid = coalesce(uuid, gen_random_uuid()) WHERE id = 9450 \
         RETURNING uuid::text",
    )
    .fetch_one(&pool)
    .await
    .expect("own uuid");
    let (id, staff) = api_token(&live, "openid%20launch%2Fpatient%20user%2FCareTeam.crus").await;
    sqlx::query("UPDATE api_token SET context = $1 WHERE client_id = $2")
        .bind(serde_json::json!({ "patient": VERA }).to_string())
        .bind(&id)
        .execute(&pool)
        .await
        .expect("bound");
    let write = |method: &'static str, path: String, subject: Option<String>| {
        let mut body = serde_json::json!({
            "resourceType": "CareTeam", "name": "Zz taken",
            "participant": [{
                "member": { "reference": format!("Practitioner/{me}") },
                "actor": { "reference": format!("Patient/{VERA}") },
            }],
        });
        if let Some(subject) = subject {
            body["subject"] = serde_json::json!({ "reference": subject });
        }
        let request = Request::builder()
            .method(method)
            .uri(format!("/apis/default/fhir{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        send(&app, request)
    };
    let mut answers = Vec::new();
    for (method, path, subject) in [
        ("PUT", format!("/CareTeam/{TEAM}"), None),
        (
            "PUT",
            format!("/CareTeam/{TEAM}"),
            Some(format!("Patient/{WALT}#x")),
        ),
        (
            "POST",
            "/CareTeam".to_owned(),
            Some(format!("Patient/{WALT}#x")),
        ),
        (
            "POST",
            "/CareTeam".to_owned(),
            Some(format!("Patient/{WALT}?x")),
        ),
        // Another server's address names no patient here.
        (
            "PUT",
            format!("/CareTeam/{TEAM}"),
            Some(format!("https://elsewhere.example/fhir/Patient/{VERA}")),
        ),
    ] {
        let (status, _, _) = write(method, path, subject).await;
        answers.push(status);
    }
    let theirs: Vec<String> =
        sqlx::query_scalar("SELECT team_name FROM care_teams WHERE pid = 9471 ORDER BY id")
            .fetch_all(&pool)
            .await
            .expect("teams");
    assert_eq!(
        (answers, theirs),
        (vec![StatusCode::FORBIDDEN; 5], vec!["Zz theirs".to_owned()])
    );
    let own = Some(format!("Patient/{VERA}"));
    let (status, _, body) = write("POST", "/CareTeam".to_owned(), own).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

/// Oli may write what is medical, and no more: not see who the patients are.
const MEDICAL_ONLY: &str = "
DELETE FROM gacl_groups_aro_map WHERE aro_id = 9450;
INSERT INTO gacl_acl (id, section_value, allow, enabled, return_value) VALUES (9450, 'user', 1, 1, 'write');
INSERT INTO gacl_aco_map (acl_id, section_value, value) VALUES (9450, 'patients', 'med');
INSERT INTO gacl_aro_map (acl_id, section_value, value) VALUES (9450, 'users', 'ac4_oli');";

const MEDICAL_ONLY_GONE: &str = "
DELETE FROM gacl_aro_map WHERE acl_id = 9450;
DELETE FROM gacl_aco_map WHERE acl_id = 9450;
DELETE FROM gacl_acl WHERE id = 9450;";

/// `FH7.351`: a user who may no longer see patients keeps the limit of a
/// token launched for one: it is not lifted with the right.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_bound_token_stays_bound_when_its_user_loses_patients() {
    const VERA: &str = "9a0e0000-0000-4000-8000-0000000000ba";
    const WALT: &str = "9a0e0000-0000-4000-8000-0000000000bb";
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (pool, app) = (live.pool.clone(), live.app.clone());
    login_fixture(&pool).await;
    for sql in [VISITS_GONE, VISITS, MEDICAL_ONLY_GONE] {
        sqlx::raw_sql(sql).execute(&pool).await.expect("fixture");
    }
    let (id, staff) = api_token(&live, "openid%20launch%2Fpatient%20user%2FTask.crus").await;
    let write = |patient: &str| {
        let body = serde_json::json!({
            "resourceType": "Task", "status": "requested", "intent": "order",
            "code": { "coding": [{ "system": "http://hl7.org/fhir/CodeSystem/task-code", "code": "fulfill" }] },
            "for": { "reference": format!("Patient/{patient}") },
        });
        let request = Request::post("/apis/default/fhir/Task")
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json");
        send(
            &app,
            request.body(Body::from(body.to_string())).expect("request"),
        )
    };
    sqlx::raw_sql(MEDICAL_ONLY)
        .execute(&pool)
        .await
        .expect("rights");
    // The right to write is enough for a token bound to no one.
    let (unbound, _, first) = write(WALT).await;
    sqlx::query("UPDATE api_token SET context = $1 WHERE client_id = $2")
        .bind(serde_json::json!({ "patient": VERA }).to_string())
        .bind(&id)
        .execute(&pool)
        .await
        .expect("bound");
    let (other, _, body) = write(WALT).await;
    let (own, _, _) = write(VERA).await;
    sqlx::raw_sql(MEDICAL_ONLY_GONE)
        .execute(&pool)
        .await
        .expect("rights gone");
    assert_eq!(unbound, StatusCode::CREATED, "{first}");
    assert_eq!(
        (other, own),
        (StatusCode::FORBIDDEN, StatusCode::FORBIDDEN),
        "{body}"
    );
    assert_eq!(
        body["issue"][0]["details"]["text"],
        "The token's patient can't be reached"
    );
}

/// `AP6.143`, `AC4.193`: a NUL, which the database cannot hold, is the
/// request's fault and not the server's, wherever it is sent; nothing is kept.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_nul_is_refused_and_not_a_failure() {
    const JSON: &str = "application/json";
    const FORM: &str = "application/x-www-form-urlencoded";
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("rest_api", "1"),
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
    let scope = "openid%20api:oemr%20api:fhir%20user%2Fpatient.crus%20user%2FPatient.crus";
    let (_, staff) = api_token(&live, scope).await;
    let patient = serde_json::json!({
        "resourceType": "Patient", "gender": "female", "birthDate": "1980-01-01",
        "name": [{ "use": "official", "family": "Zznul", "given": ["A\0"] }],
    });
    let person = serde_json::json!({
        "fname": "A\0", "lname": "Zznul", "sex": "Female", "DOB": "1980-01-01",
    });
    let client = serde_json::json!({
        "client_name": "A\0", "redirect_uris": ["https://app.example/cb"],
        "application_type": "private", "scope": "openid",
    });
    for (method, path, kind, body) in [
        (
            "POST",
            "/apis/default/fhir/Patient",
            JSON,
            patient.to_string(),
        ),
        (
            "GET",
            "/apis/default/fhir/Patient?name=a%00b",
            JSON,
            String::new(),
        ),
        (
            "POST",
            "/apis/default/api/patient",
            JSON,
            person.to_string(),
        ),
        (
            "GET",
            "/apis/default/api/patient?fname=%00",
            JSON,
            String::new(),
        ),
        (
            "POST",
            "/oauth2/default/registration",
            JSON,
            client.to_string(),
        ),
        (
            "GET",
            "/oauth2/default/authorize?client_id=%00&response_type=code",
            FORM,
            String::new(),
        ),
        (
            "POST",
            "/oauth2/default/token",
            FORM,
            "grant_type=password&client_id=%00".to_owned(),
        ),
    ] {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", kind)
            .body(Body::from(body))
            .expect("request");
        let (status, _, answer) = send(&app, request).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{method} {path}: {answer}");
    }
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM patient_data WHERE lname = 'Zznul'")
        .fetch_one(&pool)
        .await
        .expect("count");
    assert_eq!(kept, 0);
}

/// `AP6.144`: a number or date the database does not take is `422`, and
/// nothing is written.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_number_or_date_the_database_does_not_take_is_refused() {
    let live = Live::begin(&[
        ("rest_api", "1"),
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
    let scope = "openid%20api:oemr%20user%2Fpatient.crus%20user%2Ffacility.crus\
                 %20user%2Finsurance_company.crus";
    let (_, staff) = api_token(&live, scope).await;
    let person = |field: &str, value: &str| {
        let mut body = serde_json::json!({
            "fname": "Ada", "lname": "Zzunread", "sex": "Female", "DOB": "1980-01-01",
        });
        body[field] = value.into();
        body
    };
    let big = "99999999999999999999";
    for (path, body) in [
        // PostgreSQL reads these words as numbers no integer holds.
        ("patient", person("pharmacy_id", "NaN")),
        ("patient", person("pharmacy_id", "-Infinity")),
        ("patient", person("deceased_date", "not a date")),
        ("patient", person("pharmacy_id", "none")),
        (
            "facility",
            serde_json::json!({
                "name": "Zzunread", "facility_npi": "1234567893",
                "billing_location": big,
            }),
        ),
        (
            "insurance_company",
            serde_json::json!({ "name": "Zzunread", "cqm_sop": big }),
        ),
    ] {
        let request = Request::builder()
            .method("POST")
            .uri(format!("/apis/default/api/{path}"))
            .header("authorization", format!("Bearer {staff}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        let (status, _, answer) = send(&app, request).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {answer}");
    }
    for table in [
        "patient_data WHERE lname",
        "facility WHERE name",
        "insurance_companies WHERE name",
    ] {
        let sql = format!("SELECT count(*) FROM {table} = 'Zzunread'");
        let kept: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .fetch_one(&pool)
            .await
            .expect("count");
        assert_eq!(kept, 0, "{table}");
    }
}
