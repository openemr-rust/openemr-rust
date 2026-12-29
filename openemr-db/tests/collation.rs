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

/// SC2.23, AP6.44, AP6.87, AP6.99, AP6.102. Synthetic data only.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn names_and_codes_ignore_accents_but_identifiers_are_exact() {
    use openemr_db::employers::{self, Search as Employer};
    use openemr_db::insurance_companies::{self, Search as Company};
    use openemr_db::insurance_policies::{self, Search as Policy};
    use openemr_db::patients::{self, Match, Search};

    let pool = pool().await;
    let mut tx = pool.begin().await.expect("begin");
    sqlx::raw_sql(
        "INSERT INTO patient_data (id, pid, uuid, lname, email)
           VALUES (99120, 99120, '00000000-0000-4000-8000-000000099120',
                   'Synthétic99120', 'Test99120@example.invalid');
         INSERT INTO employer_data (id, pid, name, occupation, industry)
           VALUES (99120, 99120, 'Synthétic99120', 'Tést', 'Café');
         INSERT INTO insurance_companies (id, name, cms_id, alt_cms_id)
           VALUES (99120, 'Synthétic99120', 'Ab', 'Cd');
         INSERT INTO insurance_data
           (id, pid, type, policy_type, plan_name, policy_number, group_number)
           VALUES (99120, 99120, 'primary', 'Tést', 'Synthétic99120', 'Ab', 'Cd')",
    )
    .execute(&mut *tx)
    .await
    .expect("synthetic fixture");
    let patient = uuid::uuid!("00000000-0000-4000-8000-000000099120");
    let name = "THETIC99120".to_owned();
    let mut query = Search {
        conditions: vec![("lname", Match::Contains, name.clone())],
        ..Search::default()
    };
    assert_eq!(patients::count(&mut tx, &query).await.unwrap(), 1);
    query.conditions.push((
        "email",
        Match::Exact,
        "test99120@example.invalid".to_owned(),
    ));
    assert_eq!(patients::count(&mut tx, &query).await.unwrap(), 0);

    let employer = [
        Employer::Name(vec![name.clone()]),
        Employer::Code("occupation", vec!["test".to_owned()]),
        Employer::Code("industry", vec!["cafe".to_owned()]),
    ];
    assert_eq!(
        employers::search(&mut tx, patient, &employer)
            .await
            .unwrap()
            .len(),
        1
    );

    let company = Company::Name(vec![name.clone()]);
    assert_eq!(
        insurance_companies::search(&mut tx, std::slice::from_ref(&company))
            .await
            .unwrap()
            .len(),
        1
    );
    for (column, value) in [("cms_id", "ab"), ("alt_cms_id", "cd")] {
        let filters = [
            company.clone(),
            Company::Exact(column, vec![value.to_owned()]),
        ];
        assert_eq!(
            insurance_companies::search(&mut tx, &filters)
                .await
                .unwrap()
                .len(),
            0,
            "{column}"
        );
    }
    let mut policy = vec![
        Policy::PlanName(vec![name]),
        Policy::Code("type", vec!["PRIMARY".to_owned()]),
        Policy::Code("policy_type", vec!["test".to_owned()]),
    ];
    assert_eq!(
        insurance_policies::search(&mut tx, patient, &policy)
            .await
            .unwrap()
            .len(),
        1
    );
    for (column, value) in [("policy_number", "ab"), ("group_number", "cd")] {
        policy.push(Policy::Exact(column, vec![value.to_owned()]));
        assert_eq!(
            insurance_policies::search(&mut tx, patient, &policy)
                .await
                .unwrap()
                .len(),
            0,
            "{column}"
        );
        policy.pop();
    }
    tx.rollback().await.expect("rollback");
}

/// The directory joins use the MySQL collation, even when an explicit
/// search value on the same user must match exactly (`AP6.34`, `AP6.36`).
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn directory_joins_ignore_case_and_accents_but_filters_are_exact() {
    use openemr_db::records::{Filter, practitioners, users};

    let pool = pool().await;
    let mut tx = pool.begin().await.expect("begin");
    sqlx::raw_sql(
        "INSERT INTO users (id, username, fname, npi, abook_type, physician_type) VALUES
           (99121, '', 'Synthétic99121', '99121', 'SPÉ', 'SYN99121'),
           (99122, 'syn99122', 'Synthétic99122', '99122', 'SYN99122', '');
         INSERT INTO list_options (list_id, option_id, title) VALUES
           ('physician_type', 'sýn99121', 'Synthetic physician'),
           ('ÁBOOK_TYPE', 'sýn99122', 'Synthetic book'),
           ('different_list', 'SYN99122', 'Wrong book')",
    )
    .execute(&mut *tx)
    .await
    .expect("synthetic directory");
    let named = |name: &str| Filter {
        equal: vec![("fname", name.to_owned())],
        uuid: None,
    };
    let found = practitioners(&mut tx, &named("Synthétic99121"))
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["abook_title"], "Specialist");
    assert_eq!(found[0]["physician_title"], "Synthetic physician");
    assert_eq!(
        practitioners(&mut tx, &named("Synthetic99121"))
            .await
            .unwrap()
            .len(),
        0
    );
    let found = users(&mut tx, &named("Synthétic99122")).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["abook_title"], "Synthetic book");
    assert_eq!(
        users(&mut tx, &named("SYNTHÉTIC99122"))
            .await
            .unwrap()
            .len(),
        0
    );
    tx.rollback().await.expect("rollback");
}
