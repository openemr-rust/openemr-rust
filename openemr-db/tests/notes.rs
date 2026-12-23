//! What a message write stores (`AP6.114`). The rows are synthetic and the
//! transaction is rolled back.

use openemr_db::notes::{Message, add, append, delete};
use sqlx::Connection as _;

type Row = (String, String, String, String, i16, i16, i16);

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_message_gains_a_line_with_each_write() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = sqlx::PgConnection::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&mut conn).await.expect("migrate");
    let mut tx = conn.begin().await.expect("begin");
    let mut message = Message {
        text: "first".to_owned(),
        from: "synthetic-a".to_owned(),
        to: "synthetic-b".to_owned(),
        group: "Default".to_owned(),
        title: "Note".to_owned(),
        status: "New".to_owned(),
    };
    let id = add(&mut tx, 99002, &message).await.expect("add");
    message.text = "second".to_owned();
    message.status = "Done".to_owned();
    append(&mut tx, 99002, id, &message).await.expect("append");
    // Another patient's message is left alone.
    append(&mut tx, 99003, id, &message).await.expect("other");
    delete(&mut tx, 99003, id).await.expect("other");
    let read = "SELECT body, \"user\", assigned_to, message_status, activity, authorized, deleted \
                FROM pnotes WHERE id = $1";
    let row: Row = sqlx::query_as(read)
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .expect("read");
    let lines: Vec<&str> = row.0.split('\n').collect();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(lines[0], "");
    // `YYYY-MM-DD HH:MM`, then who and what.
    assert_eq!(&lines[1][16..], " (synthetic-a to synthetic-b) first");
    assert_eq!(&lines[2][16..], " (synthetic-a to synthetic-b) second");
    assert_eq!(
        (row.1.as_str(), row.2.as_str(), row.3.as_str()),
        ("synthetic-a", "synthetic-b", "Done")
    );
    assert_eq!((row.4, row.5, row.6), (1, 1, 0));
    delete(&mut tx, 99002, id).await.expect("delete");
    let row: Row = sqlx::query_as(read)
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .expect("read");
    assert_eq!(row.6, 1);
    tx.rollback().await.expect("rollback");
}
