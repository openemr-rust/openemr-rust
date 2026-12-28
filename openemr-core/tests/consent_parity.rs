//! The consent choices against OpenEMR's own classes:
//! `fixtures/consent_parity.json` holds what PHP 8.5 made of each case with
//! OpenEMR 8.6.0's `ScopeConsentResolver` and `ScopePermissionParser`.

use std::collections::BTreeMap;

use openemr_core::consent::{
    Answer, Card, action_label, cards, category_constraint, filter_to_registration,
    has_supported_constraint, resolve,
};
use openemr_core::scope::{ConstraintValue, Groups, parse_str};
use serde_json::{Map, Value, json};

const FIXTURE: &str = include_str!("fixtures/consent_parity.json");

/// AC4.153, AC4.163. PHP's `urldecode` and `parse_str` require two hex digits.
#[test]
fn scope_and_consent_decode_the_same_category() {
    for (encoded, expected) in [
        ("%+1", "% 1"),
        ("%2b+%2B", "+ +"),
        ("%%%41", "%%A"),
        ("%F", "%F"),
        ("%0g%", "%0g%"),
        ("caf%C3%A9", "café"),
    ] {
        let query = format!("cat%65gory={encoded}");
        assert_eq!(category_constraint(&query).as_deref(), Some(expected));
        assert_eq!(
            parse_str(&query).get("category"),
            Some(&ConstraintValue::One(expected.to_owned()))
        );
    }
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().map_or_default(|a| {
        a.iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    })
}

/// A card as PHP's array encodes it.
fn as_php(card: &Card) -> Value {
    let actions: Map<String, Value> = card
        .actions
        .iter()
        .map(|(a, on)| (a.to_string(), json!({ "enabled": on })))
        .collect();
    let restrictions: Map<String, Value> = card
        .restrictions
        .iter()
        .map(|r| {
            (
                r.value.clone(),
                json!({
                    "label": r.label,
                    "value": r.value,
                    "selected": r.selected,
                    "actions": r.actions.iter().map(char::to_string).collect::<Vec<_>>(),
                }),
            )
        })
        .collect();
    json!({
        "name": card.name,
        "description": card.description,
        "context": card.context,
        "version": card.version,
        "actions": actions,
        "restrictions": if restrictions.is_empty() { json!([]) } else { Value::Object(restrictions) },
        "hasRestrictions": card.has_restrictions,
        "isUnrestricted": card.is_unrestricted,
        "requestedRestrictions": card.requested_restrictions,
    })
}

/// `ScopePermissionParser::ACTION_LABELS`.
#[test]
fn each_action_has_openemrs_label() {
    assert_eq!(
        ['c', 'r', 'u', 'd', 's', 'x'].map(action_label),
        [
            "Create",
            "Read/View",
            "Update/Modify",
            "Delete",
            "Search",
            ""
        ]
    );
}

#[test]
fn consent_follows_openemr() {
    let fixture: Value = serde_json::from_str(FIXTURE).expect("json");
    for (i, php) in fixture.as_array().expect("cases").iter().enumerate() {
        let case = &php["case"];
        let requested = strings(&case["requested"]);
        let registered = strings(&case["registered"]);
        let groups = Groups::new(registered.iter().map(String::as_str));
        let filtered = filter_to_registration(&requested, &groups);
        assert_eq!(filtered, strings(&php["filtered"]), "case {i}: filtered");
        let supported: Vec<bool> = requested
            .iter()
            .map(|s| has_supported_constraint(s))
            .collect();
        let want: Vec<bool> = php["supported"]
            .as_array()
            .expect("supported")
            .iter()
            .map(|v| v.as_bool().expect("bool"))
            .collect();
        assert_eq!(supported, want, "case {i}: supported");
        let mine = cards(&filtered);
        let mine_json: Map<String, Value> =
            mine.iter().map(|(k, c)| (k.clone(), as_php(c))).collect();
        let theirs = php["cards"].as_object().expect("cards");
        assert_eq!(
            mine_json.keys().collect::<Vec<_>>(),
            theirs.keys().collect::<Vec<_>>(),
            "case {i}: card keys and order"
        );
        for (key, card) in &mine_json {
            assert_eq!(card, &theirs[key], "case {i}: card {key}");
        }
        let answers: BTreeMap<String, Answer> = case["grants"].as_object().map_or_default(|g| {
            g.iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        Answer {
                            actions: strings(&v["actions"]),
                            categories: strings(&v["categories"]),
                        },
                    )
                })
                .collect()
        });
        let granted = resolve(&filtered, &mine, &strings(&case["plain"]), &answers);
        assert_eq!(granted, strings(&php["granted"]), "case {i}: granted");
    }
}
