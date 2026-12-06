//! OpenEMR's `xl()` translation lookup (`TR13`), as
//! `library/translation.inc.php` does it.

use sqlx::PgConnection;

use crate::Error;
use crate::access::global_is_true;
use crate::login::global;

/// `xlLanguageId` (`TR13.1`): the session's language choice when it is a
/// positive number, else 1 (English).
#[must_use]
pub fn language_id(choice: Option<i64>) -> i32 {
    choice
        .filter(|&id| id > 0)
        .and_then(|id| i32::try_from(id).ok())
        .unwrap_or(1)
}

/// `xlCleanup` (`TR13.3`), its patterns in order: newlines to spaces,
/// carriage returns removed, then (unless `no_safe_apostrophe`) both quote
/// marks to a backtick, then everything from the first `{{` to the last
/// `}}` removed.
#[must_use]
pub fn cleanup(text: &str, no_safe_apostrophe: bool) -> String {
    let mut out = text.replace('\n', " ").replace('\r', "");
    if !no_safe_apostrophe {
        out = out.replace(['"', '\''], "`");
    }
    if let Some(start) = out.find("{{")
        && let Some(end) = out.rfind("}}")
        && end >= start + 2
    {
        out.replace_range(start..end + 2, "");
    }
    out
}

/// `xl` (`TR13.2`): the definition of `constant`, with newlines made
/// spaces and carriage returns dropped, in language `lang_id`; the constant
/// itself when there is none or it is empty; cleaned up either way. With the
/// `disable_translation` global true, the constant is only cleaned up.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn xl(conn: &mut PgConnection, lang_id: i32, constant: &str) -> Result<String, Error> {
    let no_safe = global_is_true(&global(conn, "translate_no_safe_apostrophe", "0").await?);
    if global_is_true(&global(conn, "disable_translation", "0").await?) {
        return Ok(cleanup(constant, no_safe));
    }
    let constant = constant.replace('\n', " ").replace('\r', "");
    let definition = sqlx::query_scalar!(
        "SELECT d.definition FROM lang_definitions d JOIN lang_constants c USING (cons_id)
         WHERE d.lang_id = $1 AND c.constant_name = $2
         ORDER BY d.def_id LIMIT 1",
        lang_id,
        constant
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten()
    .unwrap_or_default();
    let chosen = if definition.is_empty() {
        constant
    } else {
        definition
    };
    Ok(cleanup(&chosen, no_safe))
}

/// The `xl_*` wrappers (`TR13.4`): each translates only when its global
/// (default true) is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `xl_list_label`, `translate_lists`.
    ListLabel,
    /// `xl_layout_label`, `translate_layout`.
    LayoutLabel,
    /// `xl_gacl_group`, `translate_gacl_groups`.
    GaclGroup,
    /// `xl_form_title`, `translate_form_titles`.
    FormTitle,
    /// `xl_document_category`, `translate_document_categories`.
    DocumentCategory,
    /// `xl_appt_category`, `translate_appt_categories`.
    ApptCategory,
}

impl Kind {
    /// The global that turns this kind's translation on.
    #[must_use]
    pub fn global(self) -> &'static str {
        match self {
            Self::ListLabel => "translate_lists",
            Self::LayoutLabel => "translate_layout",
            Self::GaclGroup => "translate_gacl_groups",
            Self::FormTitle => "translate_form_titles",
            Self::DocumentCategory => "translate_document_categories",
            Self::ApptCategory => "translate_appt_categories",
        }
    }
}

/// An `xl_*` wrapper (`TR13.4`): `xl` when the kind's global is true,
/// else the constant unchanged (not even cleaned up).
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn xl_kind(
    conn: &mut PgConnection,
    kind: Kind,
    lang_id: i32,
    constant: &str,
) -> Result<String, Error> {
    if global_is_true(&global(conn, kind.global(), "1").await?) {
        xl(conn, lang_id, constant).await
    } else {
        Ok(constant.to_owned())
    }
}

/// `getLanguageDir` (`TR13.5`): `rtl` when the language (0 read as 1) is
/// marked right to left, else `ltr`, also for an unknown language.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn language_dir(conn: &mut PgConnection, lang_id: i32) -> Result<&'static str, Error> {
    let lang_id = if lang_id == 0 { 1 } else { lang_id };
    let rtl = sqlx::query_scalar!(
        "SELECT lang_is_rtl FROM lang_languages WHERE lang_id = $1 LIMIT 1",
        lang_id
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten();
    Ok(if rtl.is_some_and(|flag| flag != 0) {
        "rtl"
    } else {
        "ltr"
    })
}

/// A language's translations for a client (`TR13.6`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Dictionary {
    /// The language (`TR13.1`).
    pub lang_id: i32,
    /// `ltr` or `rtl` (`TR13.5`).
    pub direction: String,
    /// The global `disable_translation`: no definitions are given.
    pub disabled: bool,
    /// Quote marks become backticks in cleaning up (`TR13.3`).
    pub safe_apostrophe: bool,
    /// Each constant with a non-empty definition, mapped to its definition
    /// already cleaned up: what `xl` answers for it.
    pub definitions: std::collections::BTreeMap<String, String>,
}

/// The language's [`Dictionary`] (`TR13.6`): for every constant with a
/// non-empty definition, the result `xl` gives (`TR13.2`), the lowest
/// `def_id` winning as there. A client answers any other constant with
/// the constant cleaned up.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn dictionary(conn: &mut PgConnection, lang_id: i32) -> Result<Dictionary, Error> {
    let no_safe = global_is_true(&global(conn, "translate_no_safe_apostrophe", "0").await?);
    let disabled = global_is_true(&global(conn, "disable_translation", "0").await?);
    let direction = language_dir(conn, lang_id).await?.to_owned();
    let mut definitions = std::collections::BTreeMap::new();
    if !disabled {
        let rows = sqlx::query!(
            r#"SELECT DISTINCT ON (c.constant_name) c.constant_name AS "name!", d.definition AS "definition!"
               FROM lang_definitions d JOIN lang_constants c USING (cons_id)
               WHERE d.lang_id = $1 AND c.constant_name IS NOT NULL AND d.definition IS NOT NULL
               ORDER BY c.constant_name, d.def_id"#,
            lang_id
        )
        .fetch_all(&mut *conn)
        .await?;
        for row in rows {
            if !row.definition.is_empty() {
                definitions.insert(row.name, cleanup(&row.definition, no_safe));
            }
        }
    }
    Ok(Dictionary {
        lang_id,
        direction,
        disabled,
        safe_apostrophe: !no_safe,
        definitions,
    })
}

/// A language offered at sign-in (`TR13.8`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Offered {
    /// `lang_languages.lang_id`.
    pub lang_id: i32,
    /// The description translated into the language being shown, else the
    /// description.
    pub label: String,
    /// `lang_languages.lang_description`.
    pub description: String,
}

/// The sign-in page's language choice (`TR13.8`, `TR13.9`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LoginLanguages {
    /// The default language's id (`getDefaultLanguage`).
    pub default_id: i32,
    /// Its description, `English` when the default matches no one row.
    pub default_name: String,
    /// Whether the page shows a menu (`displayLanguage`).
    pub show_menu: bool,
    /// The menu's languages, in order.
    pub languages: Vec<Offered>,
}

/// The values of every `globals` row of `name`, by `gl_index`.
async fn global_list(conn: &mut PgConnection, name: &str) -> Result<Vec<String>, Error> {
    Ok(sqlx::query_scalar!(
        "SELECT gl_value FROM globals WHERE gl_name = $1 ORDER BY gl_index",
        name
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The sign-in page's languages (`TR13.8`, `TR13.9`), labelled in
/// language `shown_in`.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn login_languages(
    conn: &mut PgConnection,
    shown_in: i32,
) -> Result<LoginLanguages, Error> {
    let default = global(conn, "language_default", "English (Standard)").await?;
    let matches = sqlx::query!(
        r#"SELECT lang_id, lang_description AS "description!" FROM lang_languages
           WHERE lang_description = $1 ORDER BY lang_id LIMIT 2"#,
        default
    )
    .fetch_all(&mut *conn)
    .await?;
    let (default_id, default_name) = match matches.as_slice() {
        [only] => (only.lang_id, only.description.clone()),
        _ => (1, "English".to_owned()),
    };
    let show_all = global_is_true(&global(conn, "language_menu_showall", "1").await?);
    let allowed = global_list(conn, "language_menu_other").await?;
    let debug = global_is_true(&global(conn, "allow_debug_language", "1").await?);
    let rows = sqlx::query!(
        r#"SELECT ll.lang_id,
                  CASE WHEN length(ld.definition) > 0 THEN ld.definition
                       ELSE ll.lang_description END AS label,
                  ll.lang_description AS description
           FROM lang_languages ll
           LEFT JOIN lang_constants lc ON lc.constant_name = ll.lang_description
           LEFT JOIN lang_definitions ld ON ld.cons_id = lc.cons_id AND ld.lang_id = $1
           ORDER BY (CASE WHEN length(ld.definition) > 0 THEN ld.definition
                          ELSE ll.lang_description END) COLLATE openemr_ci, ll.lang_id"#,
        shown_in
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut languages = Vec::new();
    for row in rows {
        let description = row.description.unwrap_or_default();
        if !debug && description == "dummy" {
            continue;
        }
        if show_all || allowed.contains(&description) {
            languages.push(Offered {
                lang_id: row.lang_id,
                label: row.label.unwrap_or_default(),
                description,
            });
        }
    }
    let menu_allowed = allowed.len() > 1 || show_all;
    Ok(LoginLanguages {
        default_id,
        default_name,
        show_menu: menu_allowed && languages.len() != 1,
        languages,
    })
}

/// The language a sign-in names (`TR13.10`): OpenEMR's
/// `!empty($_POST['languageChoice']) ? … : 1`, then read as `TR13.1` reads
/// the session's choice. It is not checked against the menu, as in OpenEMR.
#[must_use]
pub fn chosen_at_sign_in(choice: Option<&str>) -> i32 {
    let choice = choice.unwrap_or_default();
    if choice.is_empty() || choice == "0" || !choice.bytes().all(|b| b.is_ascii_digit()) {
        return 1;
    }
    choice.parse::<i64>().map_or(1, |id| language_id(Some(id)))
}

#[cfg(test)]
mod tests {
    use super::{cleanup, language_id};

    #[test]
    fn a_sign_in_names_its_language_as_openemr_reads_it() {
        use super::chosen_at_sign_in;
        assert_eq!(chosen_at_sign_in(None), 1);
        for one in ["", "0", "de", "-3", " 4", "4.0", "99999999999"] {
            assert_eq!(chosen_at_sign_in(Some(one)), 1, "{one:?}");
        }
        assert_eq!(chosen_at_sign_in(Some("4")), 4);
        assert_eq!(chosen_at_sign_in(Some("007")), 7);
    }

    #[test]
    fn the_language_choice_falls_back_to_english() {
        assert_eq!(language_id(None), 1);
        assert_eq!(language_id(Some(0)), 1);
        assert_eq!(language_id(Some(-3)), 1);
        assert_eq!(language_id(Some(4)), 4);
    }

    #[test]
    fn cleanup_runs_openemrs_patterns_in_order() {
        assert_eq!(cleanup("Don't \"say\"", false), "Don`t `say`");
        assert_eq!(cleanup("Don't \"say\"", true), "Don't \"say\"");
        assert_eq!(cleanup("a\r\nb", false), "a b");
        assert_eq!(cleanup("Open{{verb}} it {{x}}!", false), "Open!");
        assert_eq!(cleanup("x }} y {{", false), "x }} y {{");
        assert_eq!(cleanup("{{}}", false), "");
        assert_eq!(cleanup("{{a\nb}}c", false), "c");
    }
}
