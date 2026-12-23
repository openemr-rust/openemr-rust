//! The scope grammar against OpenEMR's own classes: `fixtures/scope_parity.json`
//! holds what PHP 8.5 made of each scope with OpenEMR 8.6.0's
//! `ScopeEntity`, `ScopePermissionObject` and `ResourceScopeEntityList`
//! (league's traits stubbed), and which groups grant which scopes.

use openemr_core::scope::{ConstraintValue, Groups, Scope};
use serde_json::{Value, json};

const FIXTURE: &str = include_str!("fixtures/scope_parity.json");

/// The constraints are PHP's, by name and value; a nested one is only
/// known to be nested (`AC4.153`).
fn same_constraints(scope: &str, php: &Value, parsed: &Scope) {
    let php = php.as_object().expect("constraints");
    assert_eq!(
        php.keys().collect::<Vec<_>>(),
        parsed.constraints().keys().collect::<Vec<_>>(),
        "{scope} constraints"
    );
    for (name, value) in parsed.constraints() {
        match value {
            ConstraintValue::One(one) => assert_eq!(php[name], *one, "{scope} {name}"),
            ConstraintValue::List(list) => assert_eq!(php[name], json!(list), "{scope} {name}"),
            ConstraintValue::Other => assert!(php[name].is_object(), "{scope} {name}"),
        }
    }
}

#[test]
fn every_scope_parses_as_in_openemr() {
    let fixture: Value = serde_json::from_str(FIXTURE).expect("json");
    for (scope, php) in fixture["parsed"].as_object().expect("parsed") {
        match Scope::parse(scope) {
            Err(error) => {
                assert_eq!(php["ok"], false, "{scope}: refused here, not in OpenEMR");
                assert_eq!(php["error"], error.to_string(), "{scope}");
            }
            Ok(parsed) => {
                assert_eq!(php["ok"], true, "{scope}: parsed here, refused in OpenEMR");
                assert_eq!(php["context"], parsed.context(), "{scope} context");
                assert_eq!(
                    php["resource"].as_str(),
                    parsed.resource(),
                    "{scope} resource"
                );
                assert_eq!(
                    php["operation"].as_str(),
                    parsed.operation(),
                    "{scope} operation"
                );
                assert_eq!(php["key"], parsed.lookup_key(), "{scope} key");
                assert_eq!(php["rps"], parsed.is_resource_permission(), "{scope} rps");
                let p = parsed.permissions();
                let perm = &php["perm"];
                for (name, mine) in [
                    ("create", p.create),
                    ("read", p.read),
                    ("update", p.update),
                    ("delete", p.delete),
                    ("search", p.search),
                    ("v1Read", p.v1_read),
                    ("v1Write", p.v1_write),
                ] {
                    assert_eq!(perm[name], mine, "{scope} {name}");
                }
                same_constraints(scope, &php["constraints"], &parsed);
            }
        }
    }
}

/// Which group grants a scope when it is asked for (`AC4.156`), and which
/// contains it when a request is made (`AC4.155`).
#[test]
fn every_group_grants_and_contains_as_in_openemr() {
    let fixture: Value = serde_json::from_str(FIXTURE).expect("json");
    let groups: Vec<Groups> = fixture["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .map(|set| {
            Groups::new(
                set.as_array()
                    .expect("set")
                    .iter()
                    .map(|s| s.as_str().expect("scope")),
            )
        })
        .collect();
    for what in ["grants", "contains"] {
        for row in fixture[what].as_array().expect(what) {
            let index = usize::try_from(row[0].as_u64().expect("index")).expect("index");
            let scope = row[1].as_str().expect("scope");
            let parsed = Scope::parse(scope).expect(scope);
            let mine = if what == "grants" {
                groups[index].grants(&parsed)
            } else {
                groups[index].contains(&parsed)
            };
            assert_eq!(
                row[2], mine,
                "group {} {what} {scope}",
                fixture["groups"][index]
            );
        }
    }
}
