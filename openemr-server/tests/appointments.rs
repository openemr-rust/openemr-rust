//! The appointment routes' handlers against PostgreSQL (`AP6.73`–
//! `AP6.76`), with synthetic rows in a transaction that is rolled back.

use axum::response::Response;
use openemr_server::api_appointments::{create, delete, list, one, patient_one};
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
async fn appointments_are_listed_made_and_deleted() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = sqlx::PgConnection::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&mut conn).await.expect("migrate");
    let mut tx = conn.begin().await.expect("begin");
    sqlx::raw_sql(
        "INSERT INTO patient_data (pid, fname, lname) VALUES (9951, 'Synthetic', 'Patient'); \
         INSERT INTO users (id, username, lname) VALUES (9951, 'synth_appt', 'Synthetic'); \
         INSERT INTO openemr_postcalendar_events \
           (pc_eid, pc_multiple, pc_pid, pc_title, pc_eventdate, pc_starttime) \
         VALUES (9951, 0, '09951', 'Padded', '2025-03-10', '09:00'), \
                (9952, 0, '9951', 'Plain', '2025-03-11', '10:00'), \
                (9953, 0, '9959', 'Nobody', '2025-03-12', '11:00');",
    )
    .execute(&mut *tx)
    .await
    .expect("rows");

    // AP6.73: the patient's list matches pc_pid as text; all are text.
    let (status, mine) = read(list(&mut tx, Some("009951")).await.expect("list")).await;
    assert_eq!((status, mine.as_array().map(Vec::len)), (200, Some(1)));
    assert_eq!(mine[0]["pc_eid"], 9952);
    assert_eq!(mine[0]["pid"], 9951);
    assert!(mine[0]["pc_uuid"].is_string());
    let (_, all) = read(list(&mut tx, None).await.expect("all")).await;
    let padded = all
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["pc_eid"] == "9951"))
        .expect("every value as text");
    assert_eq!(padded["pid"], "9951", "the join compares numbers");
    for none in ["00", "abc", "9959"] {
        let (status, body) = read(list(&mut tx, Some(none)).await.expect("none")).await;
        assert_eq!((status, body), (200, json!([])), "{none}");
    }

    // AP6.74.
    let (status, body) = read(one(&mut tx, "9951x").await.expect("one")).await;
    assert_eq!((status, &body[0]["pc_title"]), (200, &json!("Padded")));
    assert_eq!(body[0]["pc_room"], "");
    let (status, _) = read(one(&mut tx, "9999").await.expect("missing")).await;
    assert_eq!(status, 404);
    let (status, body) = read(patient_one(&mut tx, "9959", "9953").await.expect("one")).await;
    assert_eq!(
        (status, body),
        (404, json!({"message": "record not found"}))
    );

    // AP6.75.
    let body = json!({
        "pc_catid": "5", "pc_title": "New Visit", "pc_duration": "900",
        "pc_hometext": "Hello", "pc_apptstatus": "-", "pc_eventDate": "2025-04-01",
        "pc_startTime": "09:30", "pc_facility": "3", "pc_billing_location": "3"
    })
    .to_string();
    let (status, made) = read(
        create(&mut tx, "synth_appt", "009951", body.as_bytes())
            .await
            .expect("create"),
    )
    .await;
    assert_eq!(status, 200, "{made}");
    let eid = made["id"].as_i64().expect("id").to_string();
    let (_, row) = read(patient_one(&mut tx, "9951", &eid).await.expect("made")).await;
    assert_eq!(row[0]["pc_pid"], "9951");
    assert_eq!(row[0]["pc_endTime"], "09:45:00");
    assert_eq!(row[0]["pc_informant"], "9951", "the token user's id");
    assert_eq!(row[0]["pc_aid"], Value::Null);
    let (status, refused) = read(
        create(&mut tx, "nobody", "9959", body.as_bytes())
            .await
            .expect("refused"),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(refused["pid"]["pid"], "pid must be for a valid patient");

    // AP6.76: a padded pc_pid is the patient's to delete.
    let (status, body) = read(delete(&mut tx, "9951", "9951").await.expect("delete")).await;
    assert_eq!((status, body), (200, json!({"message": "record deleted"})));
    let (status, _) = read(delete(&mut tx, "9951", "9951").await.expect("again")).await;
    assert_eq!(status, 404);
    tx.rollback().await.expect("rollback");
}
