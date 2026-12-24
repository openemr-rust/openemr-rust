//! The reader against a live MySQL or MariaDB (`MG3.2`, `MG3.3`,
//! `MG3.7`–`MG3.12`): tables in a database of its own. And an account's
//! first sign-in to MySQL 8 (`MG3.17`).

use openemr_migrate::convert::{Counted, Date, Refused, Source, Target, Time, convert};
use openemr_migrate::{connection, mysql, schema, version};

mod own_source;
use own_source::OwnSource;

const TABLES: &str = "
CREATE TABLE mg3_values (
  id int NOT NULL AUTO_INCREMENT,
  big bigint unsigned DEFAULT NULL,
  name varchar(5) DEFAULT NULL,
  kind enum('a','b') DEFAULT NULL,
  born date DEFAULT NULL,
  seen datetime DEFAULT NULL,
  stamped timestamp NULL DEFAULT NULL,
  `uuid` binary(16) DEFAULT NULL,
  price decimal(6,2) DEFAULT NULL,
  ratio double DEFAULT NULL,
  at_time time DEFAULT NULL,
  PRIMARY KEY (id)
) ENGINE=InnoDB;
";

/// The test's tables and rows, on a connection of its own.
async fn make_tables(url: &str) -> sqlx::mysql::MySqlConnection {
    let mut setup = mysql::connect(url).await.expect("connect");
    sqlx::raw_sql(
        "SET SESSION sql_mode = '';
         SET time_zone = '+02:00';
         CREATE TABLE version (v_major int, v_database int, v_acl int);
         INSERT INTO version VALUES (8, 589, 15);
         CREATE TABLE mg3_latin (s varchar(5)) DEFAULT CHARSET=latin1;",
    )
    .execute(&mut setup)
    .await
    .expect("version");
    sqlx::raw_sql(TABLES)
        .execute(&mut setup)
        .await
        .expect("tables");
    // Inserted at +02:00: 12:00 there is 10:00 UTC.
    sqlx::raw_sql(
        "INSERT INTO mg3_values (big, name, kind, born, seen, stamped, `uuid`, price, ratio, at_time) VALUES
           (18446744073709551615, 'çaöüé', 'b', '2024-02-29', '2026-12-06 12:00:00', '2026-12-06 12:00:00', UNHEX('0102030405060708090A0B0C0D0E0F10'), 12.5, 0.1, '23:59:59'),
           (1, NULL, 'x', '0000-00-00', '2020-00-15 00:00:00', NULL, UNHEX('00000000000000000000000000000000'), NULL, NULL, '838:59:59');",
    )
    .execute(&mut setup)
    .await
    .expect("rows");
    setup
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_MYSQL_URL"]
async fn rows_are_read_as_stored_and_judged_by_the_rules() {
    let own = OwnSource::make().await;
    let url = own.url.clone();
    let setup = make_tables(&url).await;

    let mut conn = mysql::connect(&url).await.expect("connect");
    mysql::snapshot(&mut conn).await.expect("snapshot");
    let (db, acl) = mysql::version(&mut conn).await.expect("version");
    assert_eq!(version::check(db, acl), Ok(()));

    let parsed = openemr_schema::parse_tables(TABLES).expect("parse");
    let table = &parsed[0];
    let columns = schema::columns(table).expect("columns");
    let kinds: Vec<_> = columns.iter().map(|c| c.kind.clone()).collect();
    mysql::check_charsets(&mut conn, &parsed)
        .await
        .expect("utf8mb4 only");
    let rows = mysql::rows(&mut conn, table, &kinds).await.expect("rows");
    assert_eq!(rows.len(), 2);

    let first: Vec<_> = rows[0]
        .iter()
        .cloned()
        .zip(&columns)
        .map(|(v, c)| convert(c, v))
        .collect();
    assert_eq!(
        first[1],
        Err(Refused::TooLarge(18_446_744_073_709_551_615)),
        "MG3.7"
    );
    assert_eq!(
        first[2],
        Ok((Target::Text("çaöüé".into()), None)),
        "five characters, ten bytes"
    );
    assert_eq!(first[3], Ok((Target::Text("b".into()), None)));
    let noon = |hour| Time {
        hour,
        minute: 0,
        second: 0,
        micro: 0,
    };
    let day = Date {
        year: 2026,
        month: 12,
        day: 6,
    };
    assert_eq!(
        first[5],
        Ok((Target::Timestamp(day, noon(12)), None)),
        "a datetime keeps its clock"
    );
    assert_eq!(
        first[6],
        Ok((Target::TimestampUtc(day, noon(10)), None)),
        "a timestamp is read in UTC"
    );
    assert!(matches!(first[7], Ok((Target::Uuid(u), None)) if u[0] == 1 && u[15] == 16));
    assert_eq!(first[8], Ok((Target::Numeric("12.50".into()), None)));
    assert_eq!(first[9], Ok((Target::Float("0.1".into()), None)));

    let second: Vec<_> = rows[1]
        .iter()
        .cloned()
        .zip(&columns)
        .map(|(v, c)| convert(c, v))
        .collect();
    assert_eq!(
        rows[1][3],
        Source::Bytes(Vec::new()),
        "MySQL stores a bad enum value as ''"
    );
    assert_eq!(second[3], Err(Refused::NotInEnum(String::new())), "MG3.9");
    assert_eq!(
        second[4],
        Ok((Target::Null, Some(Counted::ZeroDate))),
        "MG3.10"
    );
    assert_eq!(
        second[5],
        Ok((Target::Null, Some(Counted::ZeroDate))),
        "part-zero"
    );
    assert_eq!(
        second[7],
        Ok((Target::Null, Some(Counted::ZeroUuid))),
        "MG3.12"
    );
    assert_eq!(second[10], Err(Refused::TimeOutOfRange("838:59:59".into())));

    // A latin1 table is refused before any row is read (MG3.8).
    let latin =
        openemr_schema::parse_tables("CREATE TABLE mg3_latin (s varchar(5));").expect("parse");
    let refused = mysql::check_charsets(&mut conn, &latin)
        .await
        .expect_err("latin1");
    assert!(
        refused
            .to_string()
            .contains("mg3_latin.s is in character set latin1"),
        "{refused}"
    );

    // End the snapshot first: its transaction holds the tables' metadata
    // locks, and the drop would wait on them.
    drop(conn);
    drop(setup);
    own.gone().await;
}

/// MySQL 8 asks for the whole password the first time an account signs in,
/// and later compares a digest it has kept, so only a new account shows that
/// the importer can sign in at all. The importer must be built alone here
/// (`cargo test -p openemr-migrate`): with the server beside it, Axa brings
/// the TLS that the importer has to have of its own (audit W-19).
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_MYSQL_URL"]
async fn a_new_account_signs_in_over_tls_only() {
    let own = OwnSource::make().await;
    let mut admin = mysql::connect(&own.url).await.expect("connect");
    let server: String = sqlx::query_scalar("SELECT VERSION()")
        .fetch_one(&mut admin)
        .await
        .expect("version");
    // MariaDB's accounts sign in without sending the password.
    if !server.contains("MariaDB") {
        let user = format!("mg3_new_{}", std::process::id());
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "CREATE USER {user}@'%' IDENTIFIED WITH caching_sha2_password BY 'first-pass';
             GRANT SELECT ON {}.* TO {user}@'%'",
            own.name
        )))
        .execute(&mut admin)
        .await
        .expect("an account that may create a user");
        let (_, place) = own.url.rsplit_once('@').expect("account in url");
        let (place, _) = place.split_once('?').unwrap_or((place, ""));
        let url = |mode: &str| format!("mysql://{user}:first-pass@{place}{mode}");

        let plain = connection::source(&url("?ssl-mode=DISABLED")).expect("this machine");
        let refused = connection::open_source(&plain.options).await.err();
        let first = connection::source(&url("")).expect("this machine");
        let signed_in = connection::open_source(&first.options).await.err();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("DROP USER {user}@'%'")))
            .execute(&mut admin)
            .await
            .expect("drop user");

        let refused = refused.expect("no TLS").to_string();
        assert!(refused.contains("only over TLS"), "{refused}");
        assert!(signed_in.is_none(), "{signed_in:?}");
    }
    drop(admin);
    own.gone().await;
}
