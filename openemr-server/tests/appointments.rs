//! The appointment routes' handlers against PostgreSQL (`AP6.73`–
//! `AP6.76`), with synthetic rows in a transaction that is rolled back.

use axum::response::Response;
use openemr_server::api_appointments::{create, delete, list, one, patient_one, visit_categories};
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

/// `AP6.130`: one day, with or without a patient; a date that is not a
/// day is refused.
async fn days(tx: &mut sqlx::PgConnection, all: Option<usize>) {
    let (status, day) = read(
        list(&mut *tx, None, Some("date=2025-03-11"))
            .await
            .expect("day"),
    )
    .await;
    assert_eq!(status, 200);
    let eids: Vec<&Value> = day
        .as_array()
        .expect("rows")
        .iter()
        .map(|r| &r["pc_eid"])
        .collect();
    assert_eq!(eids, [&json!("9952")]);
    let (_, day) = read(
        list(&mut *tx, Some("9951"), Some("date=2025-03-10"))
            .await
            .expect("day"),
    )
    .await;
    assert_eq!(day, json!([]), "the padded pc_pid is not the patient's");
    let (_, all_days) = read(list(&mut *tx, None, Some("date=")).await.expect("empty")).await;
    assert_eq!(all_days.as_array().map(Vec::len), all);
    for bad in ["2025-02-29", "2025-3-11", "11/03/2025", "2025-13-01", "x"] {
        let (status, body) = read(
            list(&mut *tx, None, Some(&format!("date={bad}")))
                .await
                .expect("bad"),
        )
        .await;
        assert_eq!(
            (status, body),
            (
                400,
                json!({"message": "date must be a day, written YYYY-MM-DD"})
            ),
            "{bad}"
        );
    }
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
    let (status, mine) = read(list(&mut tx, Some("009951"), None).await.expect("list")).await;
    assert_eq!((status, mine.as_array().map(Vec::len)), (200, Some(1)));
    assert_eq!(mine[0]["pc_eid"], 9952);
    assert_eq!(mine[0]["pid"], 9951);
    assert!(mine[0]["pc_uuid"].is_string());
    let (_, all) = read(list(&mut tx, None, None).await.expect("all")).await;
    let padded = all
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["pc_eid"] == "9951"))
        .expect("every value as text");
    assert_eq!(padded["pid"], "9951", "the join compares numbers");
    for none in ["00", "abc", "9959"] {
        let (status, body) = read(list(&mut tx, Some(none), None).await.expect("none")).await;
        assert_eq!((status, body), (200, json!([])), "{none}");
    }

    days(&mut tx, all.as_array().map(Vec::len)).await;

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

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn visit_categories_are_those_the_user_may_write() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = sqlx::PgConnection::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&mut conn).await.expect("migrate");
    let mut tx = conn.begin().await.expect("begin");
    sqlx::raw_sql(
        "DELETE FROM globals WHERE gl_name = 'enable_group_therapy'; \
         INSERT INTO openemr_postcalendar_categories \
           (pc_catid, pc_constant_id, pc_catname, pc_cattype, pc_active, pc_seq, aco_spec) \
         VALUES (9951, 'synthetic_open', 'Synthetic Open', 0, 1, 9951, ''), \
                (9952, 'synthetic_group', 'Synthetic Group', 3, 1, 9952, ''), \
                (9953, 'synthetic_off', 'Synthetic Off', 0, 0, 9953, ''), \
                (9954, 'synthetic_kept', 'Synthetic Kept', 0, 1, 9954, 'encounters|notes');",
    )
    .execute(&mut *tx)
    .await
    .expect("rows");

    // AP6.131: a user with no permissions sees only the categories without a spec.
    let (status, body) = read(
        visit_categories(&mut tx, "synth_nobody")
            .await
            .expect("list"),
    )
    .await;
    assert_eq!(status, 200);
    let mine: Vec<&Value> = body
        .as_array()
        .expect("rows")
        .iter()
        .filter(|row| row["pc_catid"].as_i64().is_some_and(|id| id > 9950))
        .collect();
    assert_eq!(
        mine,
        [&json!({"pc_catid": 9951, "pc_catname": "Synthetic Open", "pc_cattype": 0})]
    );
    sqlx::raw_sql(
        "INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ('enable_group_therapy', 0, '1')",
    )
    .execute(&mut *tx)
    .await
    .expect("groups on");
    let (_, body) = read(
        visit_categories(&mut tx, "synth_nobody")
            .await
            .expect("list"),
    )
    .await;
    let ids: Vec<i64> = body
        .as_array()
        .expect("rows")
        .iter()
        .filter_map(|row| row["pc_catid"].as_i64())
        .filter(|id| *id > 9950)
        .collect();
    assert_eq!(
        ids,
        [9951, 9952],
        "group categories once group therapy is on"
    );
    tx.rollback().await.expect("rollback");
}
