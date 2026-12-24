//! The procedure routes' handlers against PostgreSQL (`AP6.85`,
//! `AP6.86`), with synthetic rows in a transaction that is rolled back.
//! An order with a report is checked here because OpenEMR fails to read
//! one, so no recorded answer can.

use axum::response::Response;
use openemr_server::api_procedures::{list, one};
use serde_json::{Value, json};
use sqlx::Connection as _;

async fn read(response: Response) -> (u16, Value) {
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("body");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_order_with_reports_is_listed_and_read() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = sqlx::PgConnection::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&mut conn).await.expect("migrate");
    let mut tx = conn.begin().await.expect("begin");
    sqlx::raw_sql(
        "INSERT INTO procedure_order (procedure_order_id, patient_id, order_diagnosis) \
         VALUES (9961, 9961, 'ICD10:I10'); \
         INSERT INTO procedure_order_code \
           (procedure_order_id, procedure_order_seq, procedure_name, diagnoses) \
         VALUES (9961, 1, 'Synthetic panel', 'ICD10:E11.9'); \
         INSERT INTO procedure_report \
           (procedure_report_id, procedure_order_id, procedure_order_seq, date_report) \
         VALUES (9961, 9961, 1, NULL), (9962, 9961, 1, '2025-06-10 15:00:00'); \
         INSERT INTO procedure_result \
           (procedure_result_id, procedure_report_id, result_code, result) \
         VALUES (9961, 9962, 'SYN', '180');",
    )
    .execute(&mut *tx)
    .await
    .expect("rows");

    // AP6.85: missing uuids are filled; undated reports come last.
    let links = (
        "https://emr.example/apis/default/api/procedure",
        "default",
        None,
    );
    let (status, body) = read(list(&mut tx, "", links).await.expect("list")).await;
    assert_eq!(status, 200);
    let order = body["data"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["procedure_order_id"] == "9961"))
        .expect("the order, its numbers as text");
    assert_eq!(order["reports"][0]["procedure_report_id"], 9962);
    assert_eq!(order["reports"][0].get("uuid"), None);
    assert_eq!(order["order_codes"][0]["diagnoses"], "ICD10:E11.9");
    assert_eq!(order["diagnoses"], json!([["ICD10", "E11.9"]]));
    assert_eq!(order["result"], "180");

    // AP6.86: every column, with each uuid as text.
    let uuid = order["uuid"].as_str().expect("filled");
    let (status, body) = read(one(&mut tx, "", uuid).await.expect("one")).await;
    assert_eq!(status, 200, "{body}");
    let data = &body["data"];
    assert_eq!(data["procedure_order_id"], 9961);
    assert_eq!(data["order_diagnosis"], json!([["ICD10", "I10"]]));
    let report = &data["reports"][0];
    assert!(report["uuid"].is_string());
    assert_eq!(report["uuid"], report["report_uuid"]);
    assert_eq!(report["review_status"], "received");
    let result = &report["results"][0];
    assert_eq!(result["uuid"], result["result_uuid"]);
    assert_eq!(data["result_uuid"], result["uuid"]);
    assert_eq!(data["result_code"], "SYN");
    assert_eq!(data.get("result"), None);
    assert_eq!(data["reports"][1]["results"], json!([]));
    tx.rollback().await.expect("rollback");
}
