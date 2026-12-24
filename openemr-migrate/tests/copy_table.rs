//! One table copied end to end (`MG3.3`–`MG3.12`): read from a live
//! MySQL or MariaDB, converted, and written into the PostgreSQL table the
//! schema generator makes for it, in a transaction rolled back at the end.

use openemr_migrate::convert::{Counted, Target, convert};
use openemr_migrate::{mysql, postgres, schema};
use sqlx::Connection as _;

mod own_source;
use own_source::OwnSource;

const DDL: &str = "
CREATE TABLE mg3_copy (
  id bigint(20) NOT NULL auto_increment,
  name varchar(5) DEFAULT NULL,
  data longblob,
  `uuid` binary(16) DEFAULT NULL,
  born date DEFAULT NULL,
  stamped timestamp NULL DEFAULT NULL,
  price decimal(6,2) DEFAULT NULL,
  ratio double DEFAULT NULL,
  at_time time DEFAULT NULL,
  PRIMARY KEY (id)
) ENGINE=InnoDB;
";

/// One row read back: id, then each column as text (`ratio` as a number).
type Copied = (
    i64,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<f64>,
    Option<String>,
);

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_MYSQL_URL and OPENEMR_TEST_DATABASE_URL"]
async fn a_table_is_copied_value_for_value() {
    let own = OwnSource::make().await;
    let my_url = own.url.clone();
    let pg_url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut setup = mysql::connect(&my_url).await.expect("mysql");
    sqlx::raw_sql("SET SESSION sql_mode = ''; SET time_zone = '+02:00';")
        .execute(&mut setup)
        .await
        .expect("session");
    sqlx::raw_sql(DDL).execute(&mut setup).await.expect("table");
    sqlx::raw_sql(
        "INSERT INTO mg3_copy (id, name, data, `uuid`, born, stamped, price, ratio, at_time) VALUES
           (5, 'çaö', UNHEX('00FF10'), UNHEX('0102030405060708090A0B0C0D0E0F10'), '2024-02-29', '2026-12-06 12:00:00', 12.5, 0.1, '23:59:59'),
           (9, NULL, NULL, UNHEX('00000000000000000000000000000000'), '0000-00-00', NULL, NULL, NULL, NULL);",
    )
    .execute(&mut setup)
    .await
    .expect("rows");

    let table = &openemr_schema::parse_tables(DDL).expect("parse")[0];
    let columns = schema::columns(table).expect("columns");
    let kinds: Vec<_> = columns.iter().map(|c| c.kind.clone()).collect();
    let mut source = mysql::connect(&my_url).await.expect("mysql");
    mysql::snapshot(&mut source).await.expect("snapshot");
    let read = mysql::rows(&mut source, table, &kinds).await.expect("rows");
    drop(source);
    let mut counted = Vec::new();
    let rows: Vec<Vec<Target>> = read
        .into_iter()
        .map(|row| {
            row.into_iter()
                .zip(&columns)
                .map(|(v, c)| {
                    let (t, n) = convert(c, v).expect("converts");
                    counted.extend(n);
                    t
                })
                .collect()
        })
        .collect();
    assert_eq!(counted, vec![Counted::ZeroUuid, Counted::ZeroDate]);

    let mut pg = sqlx::PgConnection::connect(&pg_url)
        .await
        .expect("postgres");
    let mut tx = pg.begin().await.expect("begin");
    // Not UTC, so a timestamp written without its zone would shift.
    sqlx::raw_sql("SET LOCAL TimeZone = 'America/New_York'")
        .execute(&mut *tx)
        .await
        .expect("zone");
    let ddl = openemr_schema::to_postgresql(std::slice::from_ref(table)).expect("ddl");
    sqlx::raw_sql(sqlx::AssertSqlSafe(ddl))
        .execute(&mut *tx)
        .await
        .expect("create");
    assert_eq!(
        postgres::insert(&mut tx, table, &rows)
            .await
            .expect("insert"),
        2
    );
    postgres::move_identities(&mut tx, table)
        .await
        .expect("identities");

    let got: Vec<Copied> = sqlx::query_as(
        "SELECT id, name, encode(data, 'hex'), \"uuid\"::text, born::text,
                to_char(stamped AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS'), price::text, ratio, at_time::text
           FROM mg3_copy ORDER BY id",
    )
    .fetch_all(&mut *tx)
    .await
    .expect("read back");
    assert_eq!(
        got[0],
        (
            5,
            Some("çaö".into()),
            Some("00ff10".into()),
            Some("01020304-0506-0708-090a-0b0c0d0e0f10".into()),
            Some("2024-02-29".into()),
            Some("2026-12-06 10:00:00".into()),
            Some("12.50".into()),
            Some(0.1),
            Some("23:59:59".into())
        )
    );
    assert_eq!(got[1], (9, None, None, None, None, None, None, None, None));
    // MG3.6: the next row gets an id past the copied ones.
    let next: i64 = sqlx::query_scalar("INSERT INTO mg3_copy (name) VALUES ('new') RETURNING id")
        .fetch_one(&mut *tx)
        .await
        .expect("next");
    assert_eq!(next, 10);
    tx.rollback().await.expect("rollback");
    drop(setup);
    own.gone().await;
}

/// MG3.6: the next id is one the column's type holds. OpenEMR's tables have
/// rows with id 0, and a full column is full after the import too.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_identity_stays_within_its_type() {
    let pg_url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let ddl = "CREATE TABLE mg3_ids (id int NOT NULL auto_increment, PRIMARY KEY (id));";
    let table = &openemr_schema::parse_tables(ddl).expect("parse")[0];
    let mut pg = sqlx::PgConnection::connect(&pg_url)
        .await
        .expect("postgres");
    for (highest, next) in [
        (None, 1),
        (Some(0), 1),
        (Some(41), 42),
        (Some(i32::MAX), i32::MAX),
    ] {
        let mut tx = pg.begin().await.expect("begin");
        let ddl = openemr_schema::to_postgresql(std::slice::from_ref(table)).expect("ddl");
        sqlx::raw_sql(sqlx::AssertSqlSafe(ddl))
            .execute(&mut *tx)
            .await
            .expect("create");
        sqlx::query("INSERT INTO mg3_ids SELECT $1::int4 WHERE $1 IS NOT NULL")
            .bind(highest)
            .execute(&mut *tx)
            .await
            .expect("row");
        postgres::move_identities(&mut tx, table)
            .await
            .expect("identities");
        let given: i64 =
            sqlx::query_scalar("SELECT nextval(pg_get_serial_sequence('mg3_ids', 'id'))")
                .fetch_one(&mut *tx)
                .await
                .expect("next");
        assert_eq!(given, i64::from(next), "after {highest:?}");
        tx.rollback().await.expect("rollback");
    }
}

/// MG3.6: a log id the audit evidence still names is not given again, in
/// whatever order the three tables are copied.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_deleted_log_id_is_not_given_again() {
    let pg_url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let tables =
        openemr_schema::parse_tables(include_str!("../../openemr-schema/upstream/database.sql"))
            .expect("tables");
    let table = |name: &str| {
        tables
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
            .expect("table")
    };
    let mut pg = sqlx::PgConnection::connect(&pg_url)
        .await
        .expect("postgres");
    openemr_db::MIGRATOR.run(&mut pg).await.expect("migrate");
    let log = "INSERT INTO log (id, date) VALUES (2000000000, '2098-01-01')";
    let checksum = "INSERT INTO log_comment_encrypt (log_id) VALUES (2000000005)";
    let api = "INSERT INTO api_log (log_id, user_id, patient_id, ip_address, method, request) \
               VALUES (2000000007, 0, 0, '', '', '')";
    for (order, next) in [
        (vec![("log", log)], 2_000_000_001),
        (
            vec![("log", log), ("log_comment_encrypt", checksum)],
            2_000_000_006,
        ),
        (
            vec![
                ("api_log", api),
                ("log", log),
                ("log_comment_encrypt", checksum),
            ],
            2_000_000_008,
        ),
        (
            vec![("log_comment_encrypt", checksum), ("log", log)],
            2_000_000_006,
        ),
    ] {
        let mut tx = pg.begin().await.expect("begin");
        for (name, row) in &order {
            sqlx::raw_sql(*row).execute(&mut *tx).await.expect("row");
            postgres::move_identities(&mut tx, table(name))
                .await
                .expect("identities");
        }
        let given: i64 =
            sqlx::query_scalar("INSERT INTO log (date) VALUES ('2098-01-01') RETURNING id")
                .fetch_one(&mut *tx)
                .await
                .expect("next");
        assert_eq!(given, next, "{order:?}");
        tx.rollback().await.expect("rollback");
    }
}

/// MG3.13: what PHP or `CryptoGen` made is copied as stored, not parsed,
/// tidied, decrypted or hashed again. All made up.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_MYSQL_URL and OPENEMR_TEST_DATABASE_URL"]
async fn serialized_and_encrypted_values_are_copied_as_stored() {
    const TEXTS: [&str; 8] = [
        r#"a:2:{s:4:"name";s:4:"Zoë";i:0;b:1;}"#,
        r#"a:1:{s:3:"cut"#,
        r#"{ "b" : 1.50,   "a": "\u00e9", "a": null }"#,
        "006bm90IGEga2V5LCBub3IgYSBzZWNyZXQ=",
        "$2y$12$abcdefghijklmnopqrstuuJ0Q8Zc3Yv1mN5tR7wXkLdPqS9eBfGhK",
        " spaces kept \r\n\t\n",
        r#"back\slash 'quote' "double" %_"#,
        "",
    ];
    const DDL: &str = "CREATE TABLE mg3_kept (id int NOT NULL, note longtext, data longblob, \
                       PRIMARY KEY (id));";
    let own = OwnSource::make().await;
    let mut my = mysql::connect(&own.url).await.expect("mysql");
    sqlx::raw_sql(DDL).execute(&mut my).await.expect("table");
    for (id, text) in (0i32..).zip(TEXTS) {
        sqlx::query("INSERT INTO mg3_kept VALUES (?, ?, ?)")
            .bind(id)
            .bind(text)
            .bind(text.as_bytes())
            .execute(&mut my)
            .await
            .expect("row");
    }
    let table = &openemr_schema::parse_tables(DDL).expect("parse")[0];
    let columns = schema::columns(table).expect("columns");
    let kinds: Vec<_> = columns.iter().map(|c| c.kind.clone()).collect();
    let rows: Vec<Vec<Target>> = mysql::rows(&mut my, table, &kinds)
        .await
        .expect("rows")
        .into_iter()
        .map(|row| {
            row.into_iter()
                .zip(&columns)
                .map(|(value, column)| convert(column, value).expect("converts").0)
                .collect()
        })
        .collect();
    drop(my);
    own.gone().await;

    let pg_url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let mut pg = sqlx::PgConnection::connect(&pg_url)
        .await
        .expect("postgres");
    let mut tx = pg.begin().await.expect("begin");
    let ddl = openemr_schema::to_postgresql(std::slice::from_ref(table)).expect("ddl");
    sqlx::raw_sql(sqlx::AssertSqlSafe(ddl))
        .execute(&mut *tx)
        .await
        .expect("create");
    postgres::insert(&mut tx, table, &rows)
        .await
        .expect("insert");
    let got: Vec<(String, Vec<u8>)> = sqlx::query_as("SELECT note, data FROM mg3_kept ORDER BY id")
        .fetch_all(&mut *tx)
        .await
        .expect("read back");
    let expected = TEXTS.map(|t| (t.to_owned(), t.as_bytes().to_vec()));
    assert_eq!(got, expected);
    tx.rollback().await.expect("rollback");
}
