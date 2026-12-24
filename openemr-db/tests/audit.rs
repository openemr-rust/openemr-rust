//! The API audit row (`AU5.6`, `AU5.7`) and the tamper report (`AU5.8`,
//! `AU5.9`), live. Each test runs in a transaction it rolls back.

use openemr_db::audit::{
    Api, Entry, Filters, REPORT_ROWS, SortBy, Tampered, record, record_api, tamper_report,
    tamper_report_filtered,
};

async fn pool() -> sqlx::PgPool {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    pool
}

async fn ours_in(tx: &mut sqlx::PgConnection, from: &str, to: &str, ours: &[i64]) -> Vec<Tampered> {
    tamper_report(tx, from, to)
        .await
        .expect("report")
        .lines
        .into_iter()
        .filter(|t| match t {
            Tampered::Deleted { log_id } => ours.contains(&i64::from(*log_id)),
            Tampered::Changed { id, .. } => ours.contains(id),
        })
        .collect()
}

fn api() -> Api {
    Api {
        user_id: 9401,
        client_id: "au5-client".to_owned(),
        patient_id: 42,
        ip_address: "198.51.100.7".to_owned(),
        method: "GET".to_owned(),
        request: "/fhir/Patient".to_owned(),
        request_url: Some("https://example.test/apis/default/fhir/Patient".to_owned()),
        request_body: None,
        response: Some(r#"{"resourceType":"Bundle"}"#.to_owned()),
    }
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn the_tamper_report_finds_edits_and_deletions() {
    let pool = pool().await;
    let mut tx = pool.begin().await.expect("begin");
    // Far in the future, so no other row is in range.
    let at = "2099-01-02 03:04:05";
    let window = ("2099-01-01 00:00:00", "2099-01-03 00:00:00");
    let plain = record(
        &mut tx,
        &Entry::new_event(
            at,
            "login",
            "au5_lena",
            "Default",
            true,
            "success: 198.51.100.7",
        ),
    )
    .await
    .expect("record");
    let mut entry = Entry::new_event(at, "api", "au5_lena", "Default", true, "GET /fhir/Patient");
    entry.patient_id = Some(42);
    let with_api = record_api(&mut tx, &entry, &api())
        .await
        .expect("record_api");

    // As written, the two rows and the API row check out, as stored.
    let stored: (String, String, String, String) = sqlx::query_as(
        "SELECT el.checksum, el.checksum_api, al.client_id, to_char(al.created_time, 'YYYY-MM-DD HH24:MI:SS')
           FROM log_comment_encrypt el JOIN api_log al ON al.log_id = el.log_id WHERE el.log_id = $1",
    )
    .bind(i32::try_from(with_api).expect("id"))
    .fetch_one(&mut *tx)
    .await
    .expect("stored");
    assert_eq!(stored.0, entry.checksum());
    assert_eq!(stored.1, api().checksum(with_api, at));
    assert_eq!((stored.2.as_str(), stored.3.as_str()), ("au5-client", at));
    let (from, to) = window;
    let ours = [plain, with_api];
    assert_eq!(ours_in(&mut tx, from, to, &ours).await, Vec::new());

    // An edited log row fails "Main"; an edited api_log row fails "API".
    sqlx::query("UPDATE log SET \"user\" = 'au5_eve' WHERE id = $1")
        .bind(plain)
        .execute(&mut *tx)
        .await
        .expect("edit");
    sqlx::query("UPDATE api_log SET response = '{}' WHERE log_id = $1")
        .bind(i32::try_from(with_api).expect("id"))
        .execute(&mut *tx)
        .await
        .expect("edit api");
    let found = ours_in(&mut tx, from, to, &ours).await;
    assert_eq!(found.len(), 2, "{found:?}");
    for t in &found {
        let Tampered::Changed {
            id,
            user,
            main,
            api,
            ..
        } = t
        else {
            panic!("{t:?}")
        };
        if *id == plain {
            assert_eq!(user, "au5_eve");
            assert!(main.is_some() && api.is_none(), "{t:?}");
        } else {
            assert!(
                main.is_none() && api.as_ref().is_some_and(|m| m.old == stored.1),
                "{t:?}"
            );
        }
    }

    // A deleted log row is reported by its log_comment_encrypt row.
    sqlx::query("DELETE FROM log WHERE id = $1")
        .bind(plain)
        .execute(&mut *tx)
        .await
        .expect("delete");
    let found = ours_in(&mut tx, from, to, &ours).await;
    assert!(
        found.contains(&Tampered::Deleted {
            log_id: i32::try_from(plain).expect("id")
        }),
        "{found:?}"
    );
    tx.rollback().await.expect("rollback");
}

/// The ids of our tampered rows the filtered report gives, in its order.
async fn filtered(tx: &mut sqlx::PgConnection, filters: &Filters, ours: &[i64]) -> Vec<i64> {
    tamper_report_filtered(tx, "2098-01-01 00:00:00", "2098-01-03 00:00:00", filters)
        .await
        .expect("report")
        .lines
        .into_iter()
        .map(|t| match t {
            Tampered::Deleted { log_id } => i64::from(log_id),
            Tampered::Changed { id, .. } => id,
        })
        .filter(|id| ours.contains(id))
        .collect()
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn the_tamper_report_filters_and_sorts_as_get_events_does() {
    let pool = pool().await;
    let mut tx = pool.begin().await.expect("begin");
    let mut ids = Vec::new();
    for (at, event, user, patient) in [
        ("2098-01-02 01:00:00", "login", "au59_Zoe", Some(7)),
        (
            "2098-01-02 02:00:00",
            "patient-record-update",
            "au59_amy",
            Some(77),
        ),
        (
            "2098-01-02 03:00:00",
            "patient-record-select",
            "AU59_Ámy",
            None,
        ),
    ] {
        let mut entry = Entry::new_event(at, event, user, "Default", true, "x");
        entry.patient_id = patient;
        ids.push(record(&mut tx, &entry).await.expect("record"));
    }
    // Every row edited, so every row is reported.
    sqlx::query("UPDATE log SET user_notes = 'edited' WHERE id = ANY($1)")
        .bind(&ids)
        .execute(&mut *tx)
        .await
        .expect("edit");
    let [zoe, amy, amy2] = [ids[0], ids[1], ids[2]];
    let all = Filters::default();
    assert_eq!(filtered(&mut tx, &all, &ids).await, vec![amy2, amy, zoe]);

    // User and patient are LIKE patterns, case and accents ignored as in
    // MySQL; the event is a prefix.
    let by = |user: Option<&str>, patient: Option<&str>, event: Option<&str>| Filters {
        user: user.map(str::to_owned),
        patient: patient.map(str::to_owned),
        event: event.map(str::to_owned),
        sort_by: None,
    };
    assert_eq!(
        filtered(&mut tx, &by(Some("au59_amy"), None, None), &ids).await,
        vec![amy2, amy]
    );
    assert_eq!(
        filtered(&mut tx, &by(Some("au59_%"), None, None), &ids).await,
        vec![amy2, amy, zoe]
    );
    assert_eq!(
        filtered(&mut tx, &by(None, Some("7"), None), &ids).await,
        vec![zoe]
    );
    assert_eq!(
        filtered(&mut tx, &by(None, Some("7%"), None), &ids).await,
        vec![amy, zoe]
    );
    assert_eq!(
        filtered(&mut tx, &by(None, None, Some("patient-record")), &ids).await,
        vec![amy2, amy]
    );
    assert_eq!(
        filtered(&mut tx, &by(None, None, Some("record")), &ids).await,
        Vec::<i64>::new()
    );
    // Empty filters are off.
    assert_eq!(
        filtered(&mut tx, &by(Some(""), Some(""), Some("")), &ids).await,
        vec![amy2, amy, zoe]
    );

    // Sorted ascending by a column, case and accents ignored.
    let sorted = |sort: &str| Filters {
        sort_by: SortBy::parse(sort),
        ..Filters::default()
    };
    assert_eq!(
        filtered(&mut tx, &sorted("date"), &ids).await,
        vec![zoe, amy, amy2]
    );
    assert_eq!(
        filtered(&mut tx, &sorted("user"), &ids).await,
        vec![amy2, amy, zoe]
    );
    assert_eq!(
        filtered(&mut tx, &sorted("event"), &ids).await,
        vec![zoe, amy2, amy]
    );
    // A row without a patient sorts first, as MySQL puts NULL first.
    assert_eq!(
        filtered(&mut tx, &sorted("patient_id"), &ids).await,
        vec![amy2, zoe, amy]
    );
    assert_eq!(SortBy::parse("password"), None);

    // A deleted row has no user, so a user filter leaves it out.
    sqlx::query("DELETE FROM log WHERE id = $1")
        .bind(zoe)
        .execute(&mut *tx)
        .await
        .expect("delete");
    assert!(filtered(&mut tx, &all, &ids).await.contains(&zoe));
    assert!(
        !filtered(&mut tx, &by(Some("%"), None, None), &ids)
            .await
            .contains(&zoe)
    );
    tx.rollback().await.expect("rollback");
}

/// `AU5.8`: a report that could not check every entry says so. The oldest of
/// one entry too many was edited: the report does not find it, and is not
/// complete.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_report_says_when_it_did_not_check_everything() {
    let pool = pool().await;
    let mut tx = pool.begin().await.expect("begin");
    sqlx::query(
        "WITH l AS (INSERT INTO log (date, event, \"user\", comments)
                    SELECT '2098-06-01 00:00:00', 'view', 'au5_many', '' FROM generate_series(1, $1)
                    RETURNING id)
         INSERT INTO log_comment_encrypt (log_id, checksum)
         SELECT id, CASE WHEN id = (SELECT min(id) FROM l) THEN repeat('a', 128) END FROM l",
    )
    .bind(REPORT_ROWS + 1)
    .execute(&mut *tx)
    .await
    .expect("rows");
    let many = Filters {
        user: Some("au5_many".to_owned()),
        ..Filters::default()
    };
    let (from, to) = ("2098-06-01 00:00:00", "2098-06-01 00:00:00");
    let report = tamper_report_filtered(&mut tx, from, to, &many)
        .await
        .expect("report");
    assert!(report.lines.is_empty() && !report.complete);

    // One fewer, and it is found.
    sqlx::query("DELETE FROM log_comment_encrypt WHERE log_id = (SELECT max(id) FROM log WHERE \"user\" = 'au5_many')")
        .execute(&mut *tx)
        .await
        .expect("delete");
    let report = tamper_report_filtered(&mut tx, from, to, &many)
        .await
        .expect("report");
    assert!(report.lines.len() == 1 && report.complete);
    tx.rollback().await.expect("rollback");
}
