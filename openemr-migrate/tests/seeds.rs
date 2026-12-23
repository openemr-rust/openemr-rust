//! `MG3.1`: what the importer takes for a newly migrated target is what the
//! migrations make.

use std::fmt::Write as _;

use openemr_migrate::seeds;

mod fresh_target;
use fresh_target::fresh_target;

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn the_seeded_rows_are_the_migrations() {
    let pg_url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let (mut admin, target, _, mut pg) = fresh_target(&pg_url).await;

    let mut found = Vec::new();
    for table in openemr_schema::parse_tables(openemr_schema::DATABASE_SQL).expect("tables") {
        let digest = seeds::digest(&mut pg, &table).await.expect("digest");
        if digest.rows > 0 {
            found.push((table.name.to_ascii_lowercase(), digest.rows, digest.hex()));
        }
    }
    found.sort();

    drop(pg);
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE {target} WITH (FORCE)"
    )))
    .execute(&mut admin)
    .await
    .expect("drop database");

    let listed: Vec<_> = seeds::SEEDED
        .iter()
        .map(|&(name, rows, hex)| (name.to_owned(), rows, hex.to_owned()))
        .collect();
    let correct = found.iter().fold(String::new(), |mut text, entry| {
        let _ = writeln!(text, "    {entry:?},");
        text
    });
    assert!(listed == found, "seeds::SEEDED should be:\n{correct}");
}
