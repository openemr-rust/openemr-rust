//! Lists (`list_options`) as the standard API reads them (`spec/api`,
//! `AP6.28`).

use serde::{Serialize, Serializer};
use sqlx::PgConnection;

use crate::Error;

/// One `list_options` row, its members in table order (`AP6.28`).
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct ListOption {
    /// The list.
    pub list_id: String,
    /// The option within it.
    pub option_id: String,
    /// What the option shows.
    pub title: String,
    /// Its place in the list.
    pub seq: i32,
    /// `1` when it is the default.
    pub is_default: i16,
    /// A number some lists use.
    #[serde(serialize_with = "whole_as_integer")]
    pub option_value: f32,
    /// A mapping code.
    pub mapping: String,
    /// Notes; null when none.
    pub notes: Option<String>,
    /// Codes.
    pub codes: String,
    /// A setting some lists use.
    pub toggle_setting_1: i16,
    /// A setting some lists use.
    pub toggle_setting_2: i16,
    /// `1` when active.
    pub activity: i16,
    /// A subtype.
    pub subtype: String,
    /// `1` when editable.
    pub edit_options: i16,
    /// When made, `YYYY-MM-DD HH:MM:SS` in the session's zone.
    pub timestamp: String,
    /// When last changed, `YYYY-MM-DD HH:MM:SS`.
    pub last_updated: String,
}

/// A whole number as an integer, as OpenEMR's answers show it; else the
/// shortest decimal that reads back as the same `f32`.
#[allow(clippy::trivially_copy_pass_by_ref, reason = "serde's signature")]
fn whole_as_integer<S: Serializer>(value: &f32, serializer: S) -> Result<S::Ok, S::Error> {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "whole and below 1e15, so exact"
    )]
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 1e15 {
        serializer.serialize_i64(*value as i64)
    } else {
        // f32's Display is its shortest round-trip form ("0.1", not 0.100000001).
        serializer.serialize_f64(value.to_string().parse::<f64>().unwrap_or_default())
    }
}

/// The options of `list`, compared without regard to case or accents, in
/// `seq` order (`ListService::getOptionsByListName`, `AP6.28`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn options(conn: &mut PgConnection, list: &str) -> Result<Vec<ListOption>, Error> {
    Ok(sqlx::query_as::<_, ListOption>(
        "SELECT list_id, option_id, title, seq, is_default, option_value, mapping, notes, codes, \
                toggle_setting_1, toggle_setting_2, activity, subtype, edit_options, \
                to_char(\"timestamp\", 'YYYY-MM-DD HH24:MI:SS') AS \"timestamp\", \
                to_char(last_updated, 'YYYY-MM-DD HH24:MI:SS') AS last_updated \
           FROM list_options WHERE list_id = $1 COLLATE openemr_ci \
          ORDER BY seq, list_id COLLATE openemr_ci, option_id COLLATE openemr_ci",
    )
    .bind(list)
    .fetch_all(&mut *conn)
    .await?)
}

/// Properties of `option_value` as written to JSON: as OpenEMR shows it,
/// and read back as the same `f32`.
#[cfg(test)]
mod properties {
    use proptest::prelude::*;
    use serde::Serialize;

    #[derive(Serialize)]
    struct Number(#[serde(serialize_with = "super::whole_as_integer")] f32);

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1024))]

        #[test]
        fn a_finite_value_reads_back_as_itself(value in any::<f32>().prop_filter("finite", |v| v.is_finite())) {
            let json = serde_json::to_string(&Number(value)).expect("serializes");
            #[allow(clippy::cast_possible_truncation, reason = "back to the f32 written")]
            let read = json.parse::<f64>().expect("a JSON number") as f32;
            #[allow(clippy::float_cmp, reason = "the very same f32 is the property")]
            let same = read == value;
            prop_assert!(same, "{json} read as {read}, not {value}");
            if value.fract() == 0.0 && value.abs() < 1e15 {
                prop_assert!(!json.contains(['.', 'e', 'E']), "{json}");
            }
        }

        #[test]
        fn a_whole_number_is_an_integer(n in -1_000_000i32..1_000_000) {
            #[allow(clippy::cast_precision_loss, reason = "exact below 2^24")]
            let json = serde_json::to_string(&Number(n as f32)).expect("serializes");
            prop_assert_eq!(json, n.to_string());
        }
    }
}
