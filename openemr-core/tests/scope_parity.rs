//! The scope grammar against OpenEMR's own classes: `fixtures/scope_parity.json`
//! holds what PHP 8.6 made of each scope with OpenEMR 8.6.0's
//! `ScopeEntity`, `ScopePermissionObject` and `ResourceScopeEntityList`
//! (league's traits stubbed), and which groups grant which scopes.

use openemr_core::scope::{Groups, Scope};
use serde_json::Value;

const FIXTURE: &str = include_str!("fixtures/scope_parity.json");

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
                assert_eq!(
                    php["hasConstraints"],
                    !parsed.constraints().is_empty(),
                    "{scope} constraints"
                );
            }
        }
    }
}

#[test]
fn every_group_grants_as_in_openemr() {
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
    for row in fixture["grants"].as_array().expect("grants") {
        let index = usize::try_from(row[0].as_u64().expect("index")).expect("index");
        let scope = row[1].as_str().expect("scope");
        let parsed = Scope::parse(scope).expect(scope);
        assert_eq!(
            row[2],
            groups[index].grants(&parsed),
            "group {} and {scope}",
            fixture["groups"][index]
        );
    }
}
