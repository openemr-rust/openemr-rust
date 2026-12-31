//! The first user (`AC4.12`) and `aclCheckAcoSpec` (`AC4.11`). Each live
//! test runs in a transaction it rolls back, so the database is left as it
//! was; this file is its own test binary, so no other test's users are seen.

use openemr_core::access::Wanted;
use openemr_db::access::{check, check_aco_spec};
use openemr_db::first_user::{FirstUser, FirstUserError, create, validate};

/// `id, username, password, authorized, lname, facility_id, calendar`.
type UsersRow = (
    i64,
    String,
    String,
    Option<i16>,
    Option<String>,
    Option<i32>,
    Option<i16>,
);

const ADMIN: FirstUser<'static> = FirstUser {
    username: "admin",
    password: "pass-Word-1",
    first_name: "",
    last_name: "Administrator",
    group: "Default",
    totp_secret: None,
};

#[test]
fn the_installers_checks_and_messages() {
    assert!(validate(&ADMIN).is_ok());
    let message = |user: FirstUser<'_>| validate(&user).expect_err("invalid").to_string();
    assert_eq!(
        message(FirstUser {
            username: "ad min",
            ..ADMIN
        }),
        "Initial user is invalid: 'ad min'"
    );
    // As in OpenEMR, a leading space is not caught: strpos answers 0.
    assert!(
        validate(&FirstUser {
            username: " admin",
            ..ADMIN
        })
        .is_ok()
    );
    assert_eq!(
        message(FirstUser {
            last_name: "",
            ..ADMIN
        }),
        "Initial user last name is invalid: ''"
    );
    assert_eq!(
        message(FirstUser { group: "", ..ADMIN }),
        "Initial group is invalid: ''"
    );
    assert_eq!(
        message(FirstUser {
            password: "",
            ..ADMIN
        }),
        "The password for the user is invalid: ''"
    );
    assert!(!format!("{ADMIN:?}").contains("pass-Word-1"));
}

async fn pool() -> sqlx::PgPool {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    pool
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn the_first_user_is_made_as_the_installer_makes_it() {
    let pool = pool().await;
    let mut tx = pool.begin().await.expect("begin");
    let users: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&mut *tx)
        .await
        .expect("users");
    assert_eq!(users, 0, "the test database must have no users");
    let seq: i32 = sqlx::query_scalar("SELECT id FROM gacl_aro_seq")
        .fetch_one(&mut *tx)
        .await
        .expect("seq");

    let aro = create(&mut tx, &ADMIN).await.expect("created");
    assert_eq!(aro, seq + 1);
    let row: UsersRow = sqlx::query_as(
        "SELECT id, username, password, authorized, lname, facility_id, calendar FROM users \
         WHERE id = 1",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("users row");
    assert_eq!(row.0, 1);
    assert_eq!((row.1.as_str(), row.2.as_str()), ("admin", "NoLongerUsed"));
    assert_eq!(
        (row.3, row.4.as_deref(), row.5),
        (Some(1), Some("Administrator"), Some(3))
    );
    let group: (i64, String, String) = sqlx::query_as(r#"SELECT id, name, "user" FROM groups"#)
        .fetch_one(&mut *tx)
        .await
        .expect("group");
    assert_eq!(group, (1, "Default".to_owned(), "admin".to_owned()));
    let stored: String = sqlx::query_scalar("SELECT password FROM users_secure WHERE id = 1")
        .fetch_one(&mut *tx)
        .await
        .expect("hash");
    assert!(stored.starts_with("$2y$12$"), "{stored}");
    assert!(openemr_auth::verify("pass-Word-1", &stored));
    let aro_row: (String, String, i32, String) = sqlx::query_as(
        "SELECT section_value, value, order_value, name FROM gacl_aro WHERE id = $1",
    )
    .bind(aro)
    .fetch_one(&mut *tx)
    .await
    .expect("aro");
    assert_eq!(
        aro_row,
        (
            "users".to_owned(),
            "admin".to_owned(),
            10,
            "Administrator".to_owned()
        )
    );
    // A member of admin: a superuser.
    assert!(
        check(&mut tx, "admin", "admin", "super", Wanted::Any)
            .await
            .expect("check")
    );
    assert!(
        check_aco_spec(&mut tx, "admin", "patients|demo", &["write"])
            .await
            .expect("spec")
    );

    // The service users, none of whom can sign in; the system user, whom a
    // backend service's token acts as, is a superuser (AC4.192).
    let service: Vec<(String, String, Option<i16>, Option<i16>)> = sqlx::query_as(
        "SELECT username, password, authorized, active FROM users WHERE id <> 1 ORDER BY id",
    )
    .fetch_all(&mut *tx)
    .await
    .expect("service users");
    let locked = |name: &str| (name.to_owned(), "NoLogin".to_owned(), Some(0), Some(0));
    assert_eq!(
        service,
        ["phimail-service", "portal-user", "oe-system"].map(locked)
    );
    for (name, superuser) in [("oe-system", true), ("portal-user", false)] {
        let holds = check(&mut tx, name, "admin", "super", Wanted::Any).await;
        assert_eq!(holds.expect("check"), superuser, "{name}");
    }

    let registrations: i64 =
        sqlx::query_scalar("SELECT count(*) FROM login_mfa_registrations WHERE user_id = 1")
            .fetch_one(&mut *tx)
            .await
            .expect("registrations");
    assert_eq!(registrations, 0, "no TOTP unless asked");

    assert!(matches!(
        create(&mut tx, &ADMIN).await,
        Err(FirstUserError::AlreadyInstalled)
    ));
    tx.rollback().await.expect("rollback");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn the_installers_totp_secret_is_encrypted_under_the_password_hash() {
    let pool = pool().await;
    let mut tx = pool.begin().await.expect("begin");
    let with_totp = FirstUser {
        totp_secret: Some("JBSWY3DPEHPK3PXP"),
        ..ADMIN
    };
    assert!(!format!("{with_totp:?}").contains("JBSWY3DPEHPK3PXP"));
    create(&mut tx, &with_totp).await.expect("created");
    let (name, method, var1, var2): (String, String, String, String) = sqlx::query_as(
        "SELECT name, method, var1, var2 FROM login_mfa_registrations WHERE user_id = 1",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("registration");
    assert_eq!(
        (name.as_str(), method.as_str(), var2.as_str()),
        ("App Based 2FA", "TOTP", "")
    );
    assert!(var1.starts_with("007") && !var1.contains("JBSWY3DPEHPK3PXP"));
    let stored: String = sqlx::query_scalar("SELECT password FROM users_secure WHERE id = 1")
        .fetch_one(&mut *tx)
        .await
        .expect("hash");
    assert_eq!(
        openemr_auth::password_crypto::decrypt(&var1, &stored).expect("the hash reads it"),
        b"JBSWY3DPEHPK3PXP"
    );
    tx.rollback().await.expect("rollback");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn each_return_value_of_an_aco_spec_is_checked_on_its_own() {
    let pool = pool().await;
    let mut tx = pool.begin().await.expect("begin");
    sqlx::raw_sql(
        "INSERT INTO gacl_aro (id, section_value, value, order_value, name, hidden) VALUES (9411, 'users', 'ac411_fay', 10, 'Fay', 0);
         INSERT INTO gacl_groups_aro_map (group_id, aro_id) SELECT id, 9411 FROM gacl_aro_groups WHERE value = 'front';
         -- Front office may write demographics; deny it viewing them.
         INSERT INTO gacl_acl (id, section_value, allow, enabled, return_value, note, updated_date) VALUES (9411, 'system', 0, 1, 'view', 'AC4.11 test', 0);
         INSERT INTO gacl_aco_map (acl_id, section_value, value) VALUES (9411, 'patients', 'demo');
         INSERT INTO gacl_aro_groups_map (acl_id, group_id) SELECT 9411, id FROM gacl_aro_groups WHERE value = 'front';",
    )
    .execute(&mut *tx)
    .await
    .expect("fixture");
    assert!(
        check_aco_spec(&mut tx, "ac411_fay", "", &["view"])
            .await
            .expect("empty")
    );
    assert!(
        check_aco_spec(&mut tx, "ac411_fay", "patients|demo", &["view", "write"])
            .await
            .expect("either")
    );
    assert!(
        !check_aco_spec(&mut tx, "ac411_fay", "patients|demo", &["view"])
            .await
            .expect("view")
    );
    // aclCheckCore given both at once decides over both: the denial wins.
    assert!(
        !check(
            &mut tx,
            "ac411_fay",
            "patients",
            "demo",
            Wanted::OneOf(&["view", "write"])
        )
        .await
        .expect("core")
    );
    // No return value asks for any access: allowed and denied, so denied.
    assert!(
        !check_aco_spec(&mut tx, "ac411_fay", "patients|demo", &[])
            .await
            .expect("any")
    );
    assert!(
        check_aco_spec(&mut tx, "ac411_fay", "patients|appt", &[])
            .await
            .expect("appt")
    );
    // No value part: only a superuser passes.
    assert!(
        !check_aco_spec(&mut tx, "ac411_fay", "patients", &[])
            .await
            .expect("no value")
    );
    tx.rollback().await.expect("rollback");
}

/// Every service user, whether each is a superuser, and the last ARO id.
async fn service_users(conn: &mut sqlx::PgConnection) -> (Vec<String>, bool, i32) {
    let names = sqlx::query_scalar(
        "SELECT username FROM users WHERE password = 'NoLogin' AND active = 0 ORDER BY id",
    )
    .fetch_all(&mut *conn)
    .await
    .expect("users");
    let system = check(&mut *conn, "oe-system", "admin", "super", Wanted::Any)
        .await
        .expect("check");
    let seq = sqlx::query_scalar("SELECT id FROM gacl_aro_seq")
        .fetch_one(&mut *conn)
        .await
        .expect("seq");
    (names, system, seq)
}

/// `SC2.25`: an installation made before `AC4.192` gains the service users,
/// once; one with no user yet is left as it was, for the first user or an
/// import.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_older_installation_gains_the_service_users() {
    const MIGRATION: &str = include_str!("../migrations/20261231000100_service_users.sql");
    let pool = pool().await;
    let mut tx = pool.begin().await.expect("begin");
    let empty = service_users(&mut tx).await;
    assert_eq!((empty.0.len(), empty.1), (0, false));
    sqlx::raw_sql(MIGRATION)
        .execute(&mut *tx)
        .await
        .expect("run");
    assert_eq!(service_users(&mut tx).await, empty, "no user yet");

    create(&mut tx, &ADMIN).await.expect("created");
    let made = service_users(&mut tx).await;
    assert_eq!((made.0.len(), made.1), (3, true));
    sqlx::raw_sql(MIGRATION)
        .execute(&mut *tx)
        .await
        .expect("run");
    assert_eq!(service_users(&mut tx).await, made, "they are there already");

    // As before AC4.192.
    sqlx::raw_sql(
        "DELETE FROM gacl_groups_aro_map WHERE aro_id IN (SELECT id FROM gacl_aro WHERE value = 'oe-system');
         DELETE FROM gacl_aro WHERE value = 'oe-system';
         DELETE FROM users WHERE password = 'NoLogin';",
    )
    .execute(&mut *tx)
    .await
    .expect("older");
    sqlx::raw_sql(MIGRATION)
        .execute(&mut *tx)
        .await
        .expect("run");
    let upgraded = service_users(&mut tx).await;
    assert_eq!(upgraded, (made.0, true, made.2 + 1));
    tx.rollback().await.expect("rollback");
}
