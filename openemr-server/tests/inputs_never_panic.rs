//! The parsers of outside input (the `tasks.md` "Fuzzing" item, `W0.30`):
//! a request body, a path, or a field's text from anyone MUST NOT panic
//! the server, and what a parser accepts keeps its stated shape. Random
//! inputs, shrunk to the smallest failing one when a property fails.

use openemr_server::api::resolve;
use openemr_server::api_validate::{
    Chain, Rule, body_fields, is_email, is_email_unicode, is_numeric, is_url, is_ymd, is_ymd_his,
    mysql_number, php_string, validate,
};
use proptest::prelude::*;
use serde_json::{Map, Value};

/// Any JSON value, a few levels deep.
fn json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        any::<f64>().prop_map(Value::from),
        ".*".prop_map(Value::String),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            prop::collection::btree_map("[a-z_]{1,8}", inner, 0..4)
                .prop_map(|m| Value::Object(m.into_iter().collect())),
        ]
    })
}

/// Every rule, with the lengths a chain might ask for.
fn chains() -> Vec<Chain> {
    let rules = || {
        vec![
            Rule::LengthBetween(2, 20),
            Rule::Length(5),
            Rule::Numeric,
            Rule::Email,
            Rule::Url,
            Rule::Uuid,
            Rule::IsString,
            Rule::Date,
            Rule::DateTime,
        ]
    };
    vec![
        Chain::required("a", rules()),
        Chain::optional("b", rules()),
        Chain::required("c", vec![Rule::Date]).named("The date"),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn any_body_is_read_or_gives_no_fields(body in prop::collection::vec(any::<u8>(), 0..256)) {
        let fields = body_fields(&body);
        if !matches!(serde_json::from_slice::<Value>(&body), Ok(Value::Object(_))) {
            prop_assert!(fields.is_empty());
        }
    }

    #[test]
    fn a_json_object_body_is_its_fields(value in json()) {
        let body = serde_json::to_vec(&value).unwrap();
        let fields = body_fields(&body);
        match value {
            Value::Object(map) => prop_assert_eq!(fields, map),
            _ => prop_assert!(fields.is_empty()),
        }
    }

    #[test]
    fn php_reads_any_value_as_text_or_not_at_all(value in json()) {
        let text = php_string(&value);
        prop_assert_eq!(text.is_none(), matches!(value, Value::Null | Value::Array(_) | Value::Object(_)));
    }

    #[test]
    fn the_text_tests_take_any_text(text in ".*") {
        let _ = (is_numeric(&text), is_email(&text), is_email_unicode(&text), is_url(&text));
        let _ = mysql_number(&text);
        if is_ymd(&text) {
            prop_assert_eq!(text.len(), 10);
        }
        if is_ymd_his(&text) {
            prop_assert_eq!(text.len(), 19);
            prop_assert!(is_ymd(&text[..10]));
        }
    }

    #[test]
    fn a_real_date_is_a_date(y in 1u32..=9999, m in 1u32..=12, d in 1u32..=28) {
        let text = format!("{y:04}-{m:02}-{d:02}");
        prop_assert!(is_ymd(&text));
        let later = format!("{text} 23:59:59");
        prop_assert!(is_ymd_his(&later));
    }

    #[test]
    fn the_validator_takes_any_fields(fields in prop::collection::btree_map("[abc]", json(), 0..4)) {
        let fields: Map<String, Value> = fields.into_iter().collect();
        // Messages, or Unreadable for an array or object a rule reads: never a panic.
        let _ = validate(&chains(), &fields);
    }

    #[test]
    fn any_path_is_routed_or_not(method in "(GET|POST|PUT|DELETE|PATCH|[A-Z]{0,7})", path in "/?[ -~]{0,80}") {
        if let Some((_, params)) = resolve(&method, &path) {
            for param in params {
                prop_assert!(path.contains(param));
            }
        }
    }

    #[test]
    fn any_api_path_shape_is_routed_or_not(segments in prop::collection::vec("[A-Za-z0-9_$:%.-]{0,12}", 0..7)) {
        let path = format!("/api/{}", segments.join("/"));
        for method in ["GET", "POST", "PUT", "DELETE"] {
            let _ = resolve(method, &path);
        }
    }
}
