//! `openemr_ci` (`SC2.23`): text compared without regard to case or
//! accents, as OpenEMR's MySQL default `utf8mb4_general_ci` mostly does,
//! and where it differs.

async fn pool() -> sqlx::PgPool {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    pool
}

async fn ask(pool: &sqlx::PgPool, sql: &'static str, a: &str, b: &str) -> bool {
    sqlx::query_scalar::<_, bool>(sql)
        .bind(a)
        .bind(b)
        .fetch_one(pool)
        .await
        .expect("query")
}

async fn same(pool: &sqlx::PgPool, a: &str, b: &str) -> bool {
    ask(pool, "SELECT $1::text = $2::text COLLATE openemr_ci", a, b).await
}

async fn like(pool: &sqlx::PgPool, a: &str, pattern: &str) -> bool {
    ask(
        pool,
        "SELECT $1::text LIKE $2::text COLLATE openemr_ci",
        a,
        pattern,
    )
    .await
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn openemr_ci_ignores_case_and_accents() {
    let pool = pool().await;
    // As utf8mb4_general_ci: case and accents do not count, in equality
    // and in LIKE.
    assert!(same(&pool, "JOSÉ", "jose").await);
    assert!(same(&pool, "Müller", "MULLER").await);
    assert!(like(&pool, "Müller", "mul%").await);
    assert!(like(&pool, "Ångström", "%angstrom").await);
    assert!(!same(&pool, "Smith", "Smyth").await);
    assert!(!like(&pool, "Ann", "Anne%").await);
    // The default collation still compares as written.
    assert!(!ask(&pool, "SELECT $1::text = $2::text", "JOSÉ", "jose").await);
    // Where it differs from utf8mb4_general_ci (SC2.23): trailing spaces
    // count, and ICU expands ß and œ where MySQL compares letter by letter.
    assert!(!same(&pool, "a ", "a").await);
    assert!(same(&pool, "straße", "strasse").await);
    assert!(same(&pool, "œuvre", "oeuvre").await);
    // Ordering ignores case and accents too.
    let order: String = sqlx::query_scalar(
        "SELECT string_agg(x, ',' ORDER BY x COLLATE openemr_ci, x COLLATE \"C\") FROM unnest(ARRAY['b', 'Éa', 'a', 'C', 'eb']) x",
    )
    .fetch_one(&pool)
    .await
    .expect("order");
    assert_eq!(order, "a,b,C,Éa,eb");
}
