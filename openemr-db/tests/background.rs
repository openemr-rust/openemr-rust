//! What a run leaves on a service's row (`AP6.121`). The row is synthetic
//! and the transaction is rolled back.

use openemr_db::background::{Refused, acquire, release, services};
use sqlx::Connection as _;

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_run_leases_the_service_and_moves_its_next_run() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut conn = sqlx::PgConnection::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&mut conn).await.expect("migrate");
    let mut tx = conn.begin().await.expect("begin");
    sqlx::query(
        "INSERT INTO background_services (name, title, active, execute_interval, function, next_run)
         VALUES ('synthetic_lease', 'Synthetic', 1, 240, 'synthetic', '2001-01-01 00:00:00')",
    )
    .execute(&mut *tx)
    .await
    .expect("insert");
    let mut found = services(&mut tx, Some("SYNTHETIC_LEASE"))
        .await
        .expect("find");
    let service = found.pop().expect("one");
    assert!(!service.running);
    assert_eq!(
        acquire(&mut tx, &service, false).await.expect("take"),
        Ok(())
    );
    // Held: neither a plain nor a forced run takes it again.
    for force in [false, true] {
        assert_eq!(
            acquire(&mut tx, &service, force).await.expect("held"),
            Err(Refused::AlreadyRunning)
        );
    }
    let (lease, next): (f64, f64) = sqlx::query_as(
        "SELECT EXTRACT(EPOCH FROM lock_expires_at - LOCALTIMESTAMP)::float8,
                EXTRACT(EPOCH FROM next_run - CURRENT_TIMESTAMP)::float8
         FROM background_services WHERE name = 'synthetic_lease'",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("read");
    assert!((lease - 480.0 * 60.0).abs() < 5.0, "{lease}");
    assert!((next - 240.0 * 60.0).abs() < 5.0, "{next}");
    release(&mut tx, &service.name).await.expect("release");
    assert_eq!(
        acquire(&mut tx, &service, false).await.expect("early"),
        Err(Refused::NotDue)
    );
    assert_eq!(
        acquire(&mut tx, &service, true).await.expect("forced"),
        Ok(())
    );
    tx.rollback().await.expect("rollback");
}
