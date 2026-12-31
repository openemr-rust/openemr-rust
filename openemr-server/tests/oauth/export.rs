//! Bulk data export, by a backend service (`FH7.332`–`FH7.341`).
use super::*;
use axum::http::HeaderMap;
use openemr_auth::oauth_keys::{Signer, Verifier, new_key_pair};
use serde_json::{Value, json};

const ADA: &str = "9a0e0000-0000-4000-8000-0000000000e1";
const BEN: &str = "9a0e0000-0000-4000-8000-0000000000e2";

/// Two synthetic patients, one of the first user's; a problem and an allergy
/// of each.
const RECORDS: &str = "
UPDATE users SET npi = '9999999999' WHERE username = 'admin';
UPDATE facility SET primary_business_entity = 0;
INSERT INTO facility (id, name, primary_business_entity) VALUES (9480, 'Synthetic Clinic', 1);
INSERT INTO patient_data (id, pid, uuid, fname, lname, providerid, street, last_updated, date) VALUES
  (9481, 9481, '9a0e0000-0000-4000-8000-0000000000e1', 'Synthetic', 'Ada', 1, '1 Test Way', '2026-01-01 00:00:00', '2026-01-01 00:00:00'),
  (9482, 9482, '9a0e0000-0000-4000-8000-0000000000e2', 'Synthetic', 'Ben', 0, '2 Test Way', '2026-03-01 00:00:00', '2026-03-01 00:00:00');
INSERT INTO lists (pid, type, title, activity, date, modifydate, begdate) VALUES
  (9481, 'medical_problem', 'Synthetic problem A', 1, '2026-01-01', '2026-01-01', '2026-01-01'),
  (9482, 'medical_problem', 'Synthetic problem B', 1, '2026-03-01', '2026-03-01', '2026-03-01'),
  (9482, 'allergy', 'Synthetic allergy B', 1, '2026-03-01', '2026-03-01', '2026-03-01');
";

/// A backend service, and what makes its tokens.
struct Service {
    id: String,
    signer: Signer,
}

impl Service {
    async fn register(live: &Live, scope: &str) -> Self {
        let (private, public) = new_key_pair("client pass").expect("key");
        let signer = Signer::from_encrypted_pem(&private, "client pass").expect("signer");
        let mut jwk = Verifier::from_pem(&public).expect("verifier").jwk();
        jwk["kid"] = "k1".into();
        let asked = json!({
            "client_name": "FH7 export", "redirect_uris": ["https://app.example/cb"],
            "application_type": "private", "token_endpoint_auth_method": "private_key_jwt",
            "jwks": {"keys": [jwk]}, "scope": scope, "grant_types": ["client_credentials"],
        });
        let (status, _, body) = post_json(&live.app, "/oauth2/default/registration", &asked).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let id = body["client_id"].as_str().expect("id").to_owned();
        let enable = "UPDATE oauth_clients SET is_enabled = 1 WHERE client_id = $1";
        exec(&live.pool, enable, &id).await;
        Self { id, signer }
    }

    async fn token(&self, live: &Live, jti: &str, scope: &str) -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("now")
            .as_secs();
        let claims = json!({
            "iss": self.id, "sub": self.id, "jti": jti, "iat": now, "exp": now + 300,
            "aud": "https://emr.example/oauth2/default/token",
        });
        let assertion = assertion_for(&self.signer, "k1", &claims);
        let form = format!(
            "grant_type=client_credentials&scope={}\
             &client_assertion_type=urn%3Aietf%3Aparams%3Aoauth%3Aclient-assertion-type%3Ajwt-bearer\
             &client_assertion={assertion}",
            form_encode_test(scope)
        );
        let (status, body) = token_answer(&live.app, &form).await;
        assert_eq!(status, StatusCode::OK, "AC4.192: {body}");
        body["access_token"].as_str().expect("token").to_owned()
    }
}

/// The answer to `method` `path`, with an export's headers.
async fn ask(
    app: &axum::Router,
    (method, path, token): (&str, &str, &str),
) -> (StatusCode, HeaderMap, String) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {token}"))
        .header("accept", "application/fhir+json")
        .header("prefer", "respond-async")
        .body(Body::empty())
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let (status, headers) = (response.status(), response.headers().clone());
    let body = axum::body::to_bytes(response.into_body(), 1 << 22)
        .await
        .expect("body");
    let body = String::from_utf8(body.to_vec()).expect("text");
    (status, headers, body)
}

/// The path of an address of this server.
fn local(url: &str) -> &str {
    url.strip_prefix("https://emr.example")
        .expect("this server's")
}

/// Export `path`: where its status is, and the status.
async fn exported(app: &axum::Router, token: &str, path: &str) -> (String, Value) {
    let (status, headers, body) = ask(app, ("GET", path, token)).await;
    assert_eq!(
        (status, body.as_str()),
        (StatusCode::ACCEPTED, ""),
        "{path}"
    );
    let at = headers["content-location"].to_str().expect("text");
    let at = local(at).to_owned();
    let (status, _, body) = ask(app, ("GET", &at, token)).await;
    assert_eq!(status, StatusCode::OK, "FH7.339: {body}");
    (at, serde_json::from_str(&body).expect("json"))
}

/// The resources of `kind` an export gave.
async fn file(app: &axum::Router, token: &str, job: &Value, kind: &str) -> Vec<Value> {
    let output = job["output"].as_array().expect("output");
    let Some(named) = output.iter().find(|o| o["type"] == kind) else {
        return Vec::new();
    };
    let path = local(named["url"].as_str().expect("url"));
    let (status, headers, body) = ask(app, ("GET", path, token)).await;
    assert_eq!(status, StatusCode::OK, "FH7.341: {kind}");
    assert_eq!(headers["content-type"], "application/fhir+ndjson");
    body.lines()
        .map(|line| serde_json::from_str(line).expect("a resource a line"))
        .collect()
}

fn ids(resources: &[Value]) -> Vec<&str> {
    resources.iter().filter_map(|r| r["id"].as_str()).collect()
}

async fn begin() -> Live {
    let live = Live::begin(&[
        ("rest_fhir_api", "1"),
        ("rest_system_scopes_api", "1"),
        ("site_addr_oath", "https://emr.example"),
    ])
    .await;
    let mut conn = live.pool.acquire().await.expect("connection");
    let first = openemr_db::first_user::FirstUser {
        username: "admin",
        password: "synthetic pass",
        first_name: "Synthetic",
        last_name: "Administrator",
        group: "Default",
        totp_secret: None,
    };
    openemr_db::first_user::create(&mut conn, &first)
        .await
        .expect("first user");
    sqlx::raw_sql(RECORDS)
        .execute(&live.pool)
        .await
        .expect("records");
    live
}

const SCOPES: &str = "system/*.$export system/Patient.$export system/Group.$export \
    system/*.$bulkdata-status system/Patient.read system/Condition.read \
    system/AllergyIntolerance.read system/Group.read system/Location.read \
    system/Provenance.read system/Binary.read";

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_backend_service_exports_every_patient() {
    let live = begin().await;
    let app = &live.app;
    let service = Service::register(&live, SCOPES).await;
    let token = service.token(&live, "x1", SCOPES).await;

    let (at, job) = exported(app, &token, "/apis/default/fhir/$export").await;
    assert_eq!(job["error"], json!([]), "{job}");
    assert_eq!(job["requiresAccessToken"], true);
    assert_eq!(
        job["request"],
        "https://emr.example/apis/default/fhir/$export"
    );
    let begun = job["transactionTime"].as_str().expect("instant");
    assert_eq!(begun.len(), "2026-01-01T00:00:00+00:00".len(), "{begun}");
    assert_eq!(ids(&file(app, &token, &job, "Patient").await), [ADA, BEN]);
    assert_eq!(file(app, &token, &job, "Condition").await.len(), 2);
    assert_eq!(file(app, &token, &job, "AllergyIntolerance").await.len(), 1);

    // Only what was asked for, and only what changed since (FH7.334).
    let since = "/apis/default/fhir/Patient/$export?_type=Patient,AllergyIntolerance\
                 &_since=2026-02-01T00:00:00Z";
    let (_, changed) = exported(app, &token, since).await;
    assert_eq!(ids(&file(app, &token, &changed, "Patient").await), [BEN]);
    assert_eq!(
        changed["output"].as_array().map(Vec::len),
        Some(2),
        "{changed}"
    );

    // Another client learns nothing of the job (FH7.339).
    let other = Service::register(&live, SCOPES).await;
    let others = other.token(&live, "x2", SCOPES).await;
    let (status, _, _) = ask(app, ("GET", &at, &others)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = ask(app, ("DELETE", &at, &others)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Deleting it takes its files off the disk (FH7.340).
    let folder = live.site.path().join("documents/system-fhir-export");
    let jobs = || std::fs::read_dir(&folder).expect("exports").count();
    let before = jobs();
    let (status, _, _) = ask(app, ("DELETE", &at, &token)).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(jobs(), before - 1);
    let (status, _, _) = ask(app, ("GET", &at, &token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let gone = local(job["output"][0]["url"].as_str().expect("url")).to_owned();
    let (status, _, _) = ask(app, ("GET", &gone, &token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // An expired file is not answered, and the next export removes it
    // (FH7.338).
    let left = local(changed["output"][0]["url"].as_str().expect("url")).to_owned();
    sqlx::query("UPDATE documents SET date_expires = LOCALTIMESTAMP - interval '1 minute' WHERE foreign_reference_table = 'ExportJob'")
        .execute(&live.pool)
        .await
        .expect("expire");
    let (status, _, _) = ask(app, ("GET", &left, &token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    exported(app, &token, "/apis/default/fhir/$export?_type=Patient").await;
    assert_eq!(jobs(), 1, "only the last export's");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_group_exports_only_its_patients() {
    let live = begin().await;
    let app = &live.app;
    let service = Service::register(&live, SCOPES).await;
    let token = service.token(&live, "g1", SCOPES).await;
    let (status, groups) = fhir_get(app, &token, "/Group").await;
    assert_eq!(status, StatusCode::OK, "{groups}");
    let group = groups["entry"][0]["resource"]["id"]
        .as_str()
        .expect("group");

    let path = format!("/apis/default/fhir/Group/{group}/$export");
    let (_, job) = exported(app, &token, &path).await;
    assert_eq!(job["error"], json!([]), "{job}");
    assert_eq!(
        ids(&file(app, &token, &job, "Patient").await),
        [ADA],
        "FH7.336"
    );
    assert_eq!(file(app, &token, &job, "Condition").await.len(), 1);
    let homes = file(app, &token, &job, "Location").await;
    let text = Value::Array(homes).to_string();
    assert!(
        text.contains("1 Test Way") && !text.contains("2 Test Way"),
        "{text}"
    );
    // The provenance of what was exported (FH7.337).
    let provenance = file(app, &token, &job, "Provenance").await;
    let text = Value::Array(provenance).to_string();
    assert!(text.contains(ADA) && !text.contains(BEN), "{text}");

    // An unknown group has no patients.
    let path = "/apis/default/fhir/Group/9a0e0000-0000-4000-8000-0000000000ff/$export";
    let (_, job) = exported(app, &token, path).await;
    for kind in ["Patient", "Condition", "AllergyIntolerance", "Group"] {
        assert!(file(app, &token, &job, kind).await.is_empty(), "{kind}");
    }
    let homes = file(app, &token, &job, "Location").await;
    assert!(!Value::Array(homes).to_string().contains("Test Way"));
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_export_is_refused_without_its_scopes_and_headers() {
    let live = begin().await;
    let app = &live.app;
    let service = Service::register(&live, SCOPES).await;
    let all = "/apis/default/fhir/$export";
    let token = service.token(&live, "r1", SCOPES).await;
    for (query, wanted) in [
        ("?_type=Patient,Goal", StatusCode::UNAUTHORIZED),
        ("?_since=yesterday", StatusCode::BAD_REQUEST),
        ("?_outputFormat=csv", StatusCode::BAD_REQUEST),
    ] {
        let (status, _, body) = ask(app, ("GET", &format!("{all}{query}"), &token)).await;
        assert_eq!(status, wanted, "{query}");
        let body: Value = serde_json::from_str(&body).expect("json");
        assert_eq!(body["resourceType"], "OperationOutcome", "{query}");
    }
    let (status, body) = fhir_get(app, &token, "/$export").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "FH7.333");
    assert_eq!(
        body["issue"][0]["details"]["text"],
        "'Accept' header invalid"
    );
    let status_at = "/apis/default/fhir/$bulkdata-status";
    let (status, _, _) = ask(app, ("GET", status_at, &token)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _, _) = ask(app, ("GET", &format!("{status_at}?job=1"), &token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Without the operation's own scope, or with it and no resource's.
    let reads = service.token(&live, "r2", "system/Patient.read").await;
    let (status, _, _) = ask(app, ("GET", all, &reads)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let bare = service.token(&live, "r3", "system/*.$export").await;
    let (status, _, _) = ask(app, ("GET", all, &bare)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "FH7.335");
    let jobs: i64 = sqlx::query_scalar("SELECT count(*) FROM export_job")
        .fetch_one(&live.pool)
        .await
        .expect("jobs");
    assert_eq!(jobs, 0, "a refusal leaves no job");

    // What the server says of itself follows the setting (FH7.332).
    let (_, statement) = fhir_get(app, &token, "/metadata").await;
    assert_eq!(statement["rest"][0]["operation"][0]["name"], "export");
    let defined = "/OperationDefinition/$bulkdata-status";
    assert_eq!(fhir_get(app, &token, defined).await.0, StatusCode::OK);
    sqlx::query("UPDATE globals SET gl_value = '0' WHERE gl_name = 'rest_system_scopes_api'")
        .execute(&live.pool)
        .await
        .expect("off");
    let (status, _, _) = ask(app, ("GET", all, &token)).await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(
        fhir_get(app, &token, defined).await.0,
        StatusCode::NOT_FOUND
    );
}

/// Every resource exported is searched as an export searches it: whole, by
/// change and by the group's patients (`FH7.335`, `FH7.336`).
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn every_resource_is_exported_without_an_error() {
    let live = begin().await;
    let app = &live.app;
    let kinds = [
        "AllergyIntolerance",
        "Appointment",
        "CarePlan",
        "CareTeam",
        "Condition",
        "Coverage",
        "Device",
        "DiagnosticReport",
        "DocumentReference",
        "Encounter",
        "Goal",
        "Group",
        "Immunization",
        "Location",
        "Media",
        "MedicationDispense",
        "MedicationRequest",
        "Observation",
        "Organization",
        "Patient",
        "Person",
        "Practitioner",
        "Procedure",
        "Provenance",
        "RelatedPerson",
        "ServiceRequest",
        "Specimen",
        "ValueSet",
    ];
    let mut scope = "system/*.$export system/Patient.$export system/Group.$export \
                     system/*.$bulkdata-status system/Binary.read"
        .to_owned();
    for kind in kinds {
        scope.push_str(" system/");
        scope.push_str(kind);
        scope.push_str(".read");
    }
    let service = Service::register(&live, &scope).await;
    let token = service.token(&live, "e1", &scope).await;
    let (_, groups) = fhir_get(app, &token, "/Group").await;
    let group = groups["entry"][0]["resource"]["id"]
        .as_str()
        .expect("group");
    for path in [
        "$export".to_owned(),
        "Patient/$export?_since=2020-01-01".to_owned(),
        format!("Group/{group}/$export?_since=2020-01-01T00:00:00Z"),
    ] {
        let path = format!("/apis/default/fhir/{path}");
        let (_, job) = exported(app, &token, &path).await;
        assert_eq!(job["error"], json!([]), "{path}");
        let output = job["output"].as_array().expect("output");
        let given: Vec<&str> = output.iter().filter_map(|o| o["type"].as_str()).collect();
        for kind in [
            "Condition",
            "Location",
            "Organization",
            "Patient",
            "Provenance",
        ] {
            assert!(given.contains(&kind), "{path}: {given:?}");
        }
    }
    let asked: String = sqlx::query_scalar("SELECT resources FROM export_job ORDER BY id LIMIT 1")
        .fetch_one(&live.pool)
        .await
        .expect("job");
    assert_eq!(asked, kinds.join(","), "all the token may read");
}
