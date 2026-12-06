//! `xl()` and its helpers (`TR13`): `xlCleanup` against PHP's
//! `preg_replace`, and the lookup live in a rolled-back transaction.

use openemr_db::translation::{Kind, cleanup, language_dir, login_languages, xl, xl_kind};

/// Input, then PHP's output with safe apostrophes, then without
/// (`fixtures/xl-cleanup-golden.php`).
const GOLDEN: &[(&str, &str, &str)] = &[
    ("Don't \"say\"", "Don`t `say`", "Don't \"say\""),
    ("a\r\nb", "a b", "a b"),
    ("Open{{verb}} it {{x}}!", "Open!", "Open!"),
    ("x }} y {{", "x }} y {{", "x }} y {{"),
    ("{{}}", "", ""),
    ("{{a\nb}}c", "c", "c"),
    ("{{{x}}}", "", ""),
    ("a{{b}}}c", "ac", "ac"),
    ("é{{ü}}ß'", "éß`", "éß'"),
    ("{{}", "{{}", "{{}"),
    ("}}{{", "}}{{", "}}{{"),
    ("a{}}{{", "a{}}{{", "a{}}{{"),
    ("\"{{'}}\"", "``", "\"\""),
    ("plain", "plain", "plain"),
];

#[test]
fn cleanup_matches_php() {
    for (input, safe, unsafe_) in GOLDEN {
        assert_eq!(cleanup(input, false), *safe, "{input:?}");
        assert_eq!(cleanup(input, true), *unsafe_, "{input:?}");
    }
}

async fn pool() -> sqlx::PgPool {
    let url = std::env::var("OPENEMR_TEST_DATABASE_URL").expect("OPENEMR_TEST_DATABASE_URL");
    let pool = sqlx::PgPool::connect(&url).await.expect("connect");
    openemr_db::MIGRATOR.run(&pool).await.expect("migrate");
    pool
}

async fn set(tx: &mut sqlx::PgConnection, name: &str, value: &str) {
    sqlx::query("DELETE FROM globals WHERE gl_name = $1")
        .bind(name)
        .execute(&mut *tx)
        .await
        .expect("clear");
    sqlx::query("INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ($1, 0, $2)")
        .bind(name)
        .bind(value)
        .execute(&mut *tx)
        .await
        .expect("set");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn constants_are_translated_as_openemr_translates_them() {
    let pool = pool().await;
    let mut tx = pool.begin().await.expect("begin");
    sqlx::raw_sql(
        "DELETE FROM globals WHERE gl_name IN ('disable_translation', 'translate_no_safe_apostrophe', 'translate_lists');
         INSERT INTO lang_languages (lang_id, lang_code, lang_description, lang_is_rtl) VALUES (9131, 'xx', 'Test', 0), (9132, 'xr', 'Test RTL', 1);
         INSERT INTO lang_constants (cons_id, constant_name) VALUES (9131, 'Save'), (9132, 'Blank'), (9133, 'Two words'), (9134, 'Quote');
         INSERT INTO lang_definitions (def_id, cons_id, lang_id, definition) VALUES
           (9132, 9131, 9131, 'Speichern'), (9131, 9131, 9131, 'Sichern'),
           (9133, 9132, 9131, ''), (9134, 9133, 9131, 'Zwei Wörter'),
           (9135, 9134, 9131, 'Sag \"ja\" {{verb}}');",
    )
    .execute(&mut *tx)
    .await
    .expect("fixture");

    // The lowest def_id wins; the constant is matched exactly.
    assert_eq!(xl(&mut tx, 9131, "Save").await.expect("xl"), "Sichern");
    assert_eq!(xl(&mut tx, 9131, "save").await.expect("xl"), "save");
    // An empty definition, another language, or no constant: the constant.
    assert_eq!(xl(&mut tx, 9131, "Blank").await.expect("xl"), "Blank");
    assert_eq!(xl(&mut tx, 1, "Save").await.expect("xl"), "Save");
    assert_eq!(
        xl(&mut tx, 9131, "Nothing's here").await.expect("xl"),
        "Nothing`s here"
    );
    // Newlines in the constant are spaces before the lookup.
    assert_eq!(
        xl(&mut tx, 9131, "Two\r\nwords").await.expect("xl"),
        "Zwei Wörter"
    );
    // The definition is cleaned up.
    assert_eq!(xl(&mut tx, 9131, "Quote").await.expect("xl"), "Sag `ja` ");
    set(&mut tx, "translate_no_safe_apostrophe", "1").await;
    assert_eq!(xl(&mut tx, 9131, "Quote").await.expect("xl"), "Sag \"ja\" ");
    // Disabled: only cleaned up.
    set(&mut tx, "disable_translation", "on").await;
    assert_eq!(xl(&mut tx, 9131, "Save{{x}}").await.expect("xl"), "Save");
    set(&mut tx, "disable_translation", "0").await;

    // Wrappers translate only when their global is true; the default is.
    assert_eq!(
        xl_kind(&mut tx, Kind::ListLabel, 9131, "Save")
            .await
            .expect("kind"),
        "Sichern"
    );
    set(&mut tx, "translate_lists", "0").await;
    assert_eq!(
        xl_kind(&mut tx, Kind::ListLabel, 9131, "Save{{x}}")
            .await
            .expect("kind"),
        "Save{{x}}"
    );
    assert_eq!(
        xl_kind(&mut tx, Kind::LayoutLabel, 9131, "Save")
            .await
            .expect("kind"),
        "Sichern"
    );

    // Direction: right to left only when marked; unknown is left to right.
    assert_eq!(language_dir(&mut tx, 9132).await.expect("dir"), "rtl");
    assert_eq!(language_dir(&mut tx, 9131).await.expect("dir"), "ltr");
    assert_eq!(language_dir(&mut tx, 0).await.expect("dir"), "ltr");
    assert_eq!(language_dir(&mut tx, 999_999).await.expect("dir"), "ltr");
    tx.rollback().await.expect("rollback");
}

#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn the_sign_in_menu_is_offered_as_openemr_offers_it() {
    let pool = pool().await;
    let mut tx = pool.begin().await.expect("begin");
    sqlx::raw_sql(
        "DELETE FROM globals WHERE gl_name IN ('language_default', 'language_menu_showall', 'language_menu_other', 'allow_debug_language');
         DELETE FROM lang_definitions; DELETE FROM lang_constants; DELETE FROM lang_languages WHERE lang_id <> 1;
         INSERT INTO lang_languages (lang_id, lang_code, lang_description, lang_is_rtl) VALUES
           (9181, 'sv', 'Swedish', 0), (9182, 'de', 'German', 0), (9183, 'du', 'dummy', 0), (9184, 'ar', 'Arabic', 1);
         INSERT INTO lang_constants (cons_id, constant_name) VALUES (9181, 'Swedish'), (9182, 'German');
         INSERT INTO lang_definitions (def_id, cons_id, lang_id, definition) VALUES
           (9181, 9181, 9182, 'Schwedisch'), (9182, 9182, 9182, 'Deutsch'), (9183, 9181, 9181, '');",
    )
    .execute(&mut *tx)
    .await
    .expect("fixture");
    let ids = |l: &openemr_db::translation::LoginLanguages| -> Vec<i32> {
        l.languages.iter().map(|o| o.lang_id).collect()
    };

    // Defaults: every language, the dummy one too, by label; English as the
    // default, since no row is 'English (Standard)'.
    let all = login_languages(&mut tx, 1).await.expect("languages");
    assert_eq!((all.default_id, all.default_name.as_str()), (1, "English"));
    assert!(all.show_menu);
    assert_eq!(ids(&all), vec![9184, 9183, 1, 9182, 9181]);
    // Labelled in German: translated descriptions, ordered by them.
    let de = login_languages(&mut tx, 9182).await.expect("languages");
    let labels: Vec<&str> = de.languages.iter().map(|o| o.label.as_str()).collect();
    assert_eq!(
        labels,
        vec!["Arabic", "Deutsch", "dummy", "English", "Schwedisch"]
    );

    // A default naming one row; no dummy; only the allowed languages.
    set(&mut tx, "language_default", "Swedish").await;
    set(&mut tx, "allow_debug_language", "0").await;
    set(&mut tx, "language_menu_showall", "0").await;
    sqlx::query("INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ('language_menu_other', 0, 'German'), ('language_menu_other', 1, 'Arabic'), ('language_menu_other', 2, 'dummy')")
        .execute(&mut *tx)
        .await
        .expect("allowed");
    let some = login_languages(&mut tx, 1).await.expect("languages");
    assert_eq!(
        (some.default_id, some.default_name.as_str()),
        (9181, "Swedish")
    );
    assert!(some.show_menu);
    assert_eq!(ids(&some), vec![9184, 9182]);

    // One allowed language: no menu.
    sqlx::query("DELETE FROM globals WHERE gl_name = 'language_menu_other' AND gl_index > 0")
        .execute(&mut *tx)
        .await
        .expect("one");
    let one = login_languages(&mut tx, 1).await.expect("languages");
    assert!(!one.show_menu);
    assert_eq!(ids(&one), vec![9182]);
    tx.rollback().await.expect("rollback");
}
