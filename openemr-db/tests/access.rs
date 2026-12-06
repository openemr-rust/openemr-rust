//! The access check against OpenEMR's default ACLs in PostgreSQL 19
//! (`AC4`). Ignored by default; needs `OPENEMR_TEST_DATABASE_URL`. Every
//! test works in a transaction it rolls back.

use openemr_core::access::Wanted;
use openemr_db::access::check;
use sqlx::{PgConnection, PgPool};

/// Users in the default groups (`20261205000500_default_acl.sql`: admin 11,
/// clin 12, doc 13, front 14, breakglass 16), carol in none, and three extra
/// ACLs: a deny for alice alone, a disabled allow, and an allow with an AXO.
const FIXTURE: &str = "
INSERT INTO gacl_aro (id, section_value, value, name) VALUES
  (9101, 'users', 'alice', 'Alice'), (9102, 'users', 'bob', 'Bob'), (9103, 'users', 'carol', 'Carol'),
  (9104, 'users', 'dave', 'Dave'), (9105, 'users', 'frank', 'Frank'), (9106, 'users', 'eve', 'Eve');
INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES
  (12, 9101), (11, 9102), (13, 9104), (14, 9105), (16, 9106);
INSERT INTO gacl_acl (id, allow, enabled, return_value) VALUES
  (9205, 0, 1, 'write'), (9206, 1, 0, 'write'), (9207, 1, 1, 'write');
INSERT INTO gacl_aco_map (acl_id, section_value, value) VALUES
  (9205, 'patients', 'med'), (9206, 'patients', 'ac4_disabled'), (9207, 'patients', 'ac4_axo');
INSERT INTO gacl_aro_map (acl_id, section_value, value) VALUES (9205, 'users', 'alice');
INSERT INTO gacl_aro_groups_map (acl_id, group_id) VALUES (9206, 12), (9207, 12);
INSERT INTO gacl_axo_map (acl_id, section_value, value) VALUES (9207, 'patients', 'p1');
";

async fn allowed(conn: &mut PgConnection, user: &str, value: &str, wanted: &[&str]) -> bool {
    let wanted = if wanted.is_empty() {
        Wanted::Any
    } else {
        Wanted::OneOf(wanted)
    };
    check(conn, user, "patients", value, wanted)
        .await
        .expect("check")
}

#[tokio::test]
#[ignore = "needs a PostgreSQL 19 server"]
async fn the_default_acls_decide_as_in_openemr() {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL")
        .expect("OPENEMR_TEST_DATABASE_URL names a disposable PostgreSQL 19 database");
    let pool = PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    let mut tx = pool.begin().await.expect("begin");
    sqlx::raw_sql(FIXTURE)
        .execute(&mut *tx)
        .await
        .expect("fixture");
    let c = &mut *tx;

    // Physicians: demographics write, the patient report view only.
    assert!(allowed(c, "dave", "demo", &["write"]).await);
    assert!(allowed(c, "dave", "pat_rep", &["view"]).await);
    assert!(
        !allowed(c, "dave", "pat_rep", &["write"]).await,
        "AC4.5: no hierarchy"
    );

    // Clinicians: demographics add-only, not write.
    assert!(allowed(c, "alice", "demo", &["addonly"]).await);
    assert!(!allowed(c, "alice", "demo", &["write"]).await);

    // Front office: demographics write, no medical record.
    assert!(allowed(c, "frank", "demo", &["write"]).await);
    assert!(!allowed(c, "frank", "med", &[]).await);

    // A deny given to alice beats clinicians' write on med (AC4.3).
    assert!(!allowed(c, "alice", "med", &["write"]).await);

    // A disabled ACL, and an ACL that names an AXO, do not apply (AC4.2).
    assert!(!allowed(c, "alice", "ac4_disabled", &[]).await);
    assert!(!allowed(c, "alice", "ac4_axo", &[]).await);

    // Administrators and emergency login are superusers (AC4.4).
    for user in ["bob", "eve"] {
        assert!(allowed(c, user, "anything", &["view"]).await, "{user}");
        assert!(
            check(c, user, "admin", "super", Wanted::Any)
                .await
                .expect("check"),
            "{user}"
        );
    }
    assert!(
        !check(c, "dave", "admin", "super", Wanted::Any)
            .await
            .expect("check")
    );

    // A user in no group, and an unknown user, have nothing.
    assert!(!allowed(c, "carol", "demo", &[]).await);
    assert!(!allowed(c, "mallory", "demo", &[]).await);
    tx.rollback().await.expect("rollback");
}
