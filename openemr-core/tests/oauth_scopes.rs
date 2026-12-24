//! The server's scope list (`AC4.157`) against OpenEMR 8.6.0's
//! `ServerScopeListEntity.php` (`openemr-schema/upstream`).

use openemr_core::oauth;

const PHP: &str = include_str!("../../openemr-schema/upstream/ServerScopeListEntity.php");

/// The text from `start` (searched after `after`) to the next `end`.
fn block<'a>(after: &str, start: &str, end: &str) -> &'a str {
    let from = PHP.find(after).unwrap_or_else(|| panic!("{after}"));
    let rest = &PHP[from..];
    let open = rest.find(start).unwrap_or_else(|| panic!("{start}")) + start.len();
    let body = &rest[open..];
    &body[..body.find(end).unwrap_or_else(|| panic!("{end}"))]
}

/// Every quoted literal, single or double, in order, outside comment
/// lines.
fn literals(text: &str) -> Vec<String> {
    let code: String = text
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            !(line.starts_with("//") || line.starts_with('*') || line.starts_with("/*"))
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut out = Vec::new();
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        if c == '\'' || c == '"' {
            out.push(chars.by_ref().take_while(|&d| d != c).collect());
        }
    }
    out
}

fn same(rust: &[&str], php: &[String], what: &str) {
    let rust: Vec<String> = rust.iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(rust, php, "{what}");
}

#[test]
fn the_fixed_lists_match_openemr() {
    same(
        &oauth::OPENID_CONNECT,
        &literals(block("getOpenIDConnectScopes", "return [", "];")),
        "OpenID Connect",
    );
    same(
        &oauth::REQUIRED_SMART,
        &literals(block(
            "requiredSmartOnFhirScopes",
            "$requiredSmart = [",
            "];",
        )),
        "required SMART",
    );
    let system: Vec<String> = literals(block(
        "requiredSmartOnFhirScopes",
        "systemScopesEnabled) {",
        "}",
    ))
    .into_iter()
    .collect();
    same(
        &oauth::REQUIRED_SMART_SYSTEM,
        &system,
        "required SMART system",
    );
    same(
        &oauth::FHIR_V1_READ,
        &literals(block(
            "fhirResourceScopesV1",
            "$fhirReadResources = [",
            "];",
        )),
        "FHIR v1 read",
    );
    same(
        &oauth::FHIR_V1_WRITE,
        &literals(block(
            "fhirResourceScopesV1",
            "$fhirWriteResources = [",
            "];",
        )),
        "FHIR v1 write",
    );
    same(
        &oauth::FHIR_V2_READ,
        &literals(block("fhirResourceScopesV2", "$resources = [", "];")),
        "FHIR v2 read",
    );
    same(
        &oauth::FHIR_V2_WRITE,
        &literals(block("fhirResourceScopesV2", "$writeResources = [", "];")),
        "FHIR v2 write",
    );
    same(
        &oauth::API_V1,
        &literals(block("function apiScopes", "$this->v1ApiScopes = [", "];")),
        "API v1",
    );
}

#[test]
fn the_category_constraints_match_openemr() {
    let php = literals(block(
        "fhirResourceScopesV2",
        "$restrictedScopes = [",
        "            ];",
    ));
    let rust: Vec<String> = oauth::FHIR_V2_CATEGORIES
        .iter()
        .flat_map(|(resource, list)| {
            std::iter::once((*resource).to_owned()).chain(list.iter().map(|s| (*s).to_owned()))
        })
        .collect();
    assert_eq!(rust, php);
}

/// `'name' => ['c','r']` pairs, the letters joined.
fn resources(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut lines = text.lines().filter(|l| l.contains("=>"));
    for line in lines.by_ref() {
        let parts = literals(line);
        let (name, letters) = parts.split_first().expect("a resource");
        out.push((name.clone(), letters.concat()));
    }
    assert!(!out.is_empty(), "no resources found");
    out
}

#[test]
fn the_api_v2_resources_and_operations_match_openemr() {
    let user = resources(block("getV2ApiScopes", "$userResources = [", "];"));
    let rust: Vec<(String, String)> = oauth::API_V2_USER
        .iter()
        .map(|(r, l)| ((*r).to_owned(), (*l).to_owned()))
        .collect();
    assert_eq!(rust, user, "user resources");
    let patient = resources(block("getV2ApiScopes", "$patientResources = [", "];"));
    let rust: Vec<(String, String)> = oauth::API_V2_PATIENT
        .iter()
        .map(|(r, l)| ((*r).to_owned(), (*l).to_owned()))
        .collect();
    assert_eq!(rust, patient, "patient resources");
    let operations: Vec<String> =
        block("getV2ApiScopes", "$userResources = [", "$patientResources")
            .lines()
            .filter(|l| l.contains("$scopes[] = '"))
            .flat_map(literals)
            .collect();
    same(&oauth::API_V2_OPERATIONS, &operations, "operations");
}

/// Each SMART scope is described in OpenEMR's words (`AC4.161`), and each
/// known scope that makes no card is described, but for the one OpenEMR has
/// no words for.
#[test]
fn scopes_are_described_as_in_openemr() {
    use openemr_core::{consent, scope::Scope};
    let words = literals(block(
        "function lookupDescriptionForFullScopeString",
        "$requiredSmart = [",
        "];",
    ));
    let (pairs, rest) = words.as_chunks::<2>();
    assert_eq!(rest, [""; 0]);
    assert_eq!(pairs.len(), oauth::REQUIRED_SMART.len());
    for [scope, text] in pairs {
        assert_eq!(
            consent::scope_description(scope),
            Some(text.as_str()),
            "{scope}"
        );
    }
    let silent: Vec<String> = oauth::server_scopes(true)
        .into_iter()
        .filter(|s| !oauth::OPENID_CONNECT.contains(&s.as_str()))
        .filter(|s| !Scope::parse(s).expect("known").is_resource_permission())
        .filter(|s| consent::scope_description(s).is_none())
        .collect();
    assert_eq!(silent, ["user/insurance.$reopen-charges"]);
}

#[test]
fn the_merge_order_matches_openemr() {
    let order = block("getAllSupportedScopesList", "array_merge(", ");");
    assert_eq!(
        order,
        "$oidcScopes, $requiredSmartScopes, $resourceV1Scopes, $resourceV2Scopes, $standardApiScopes, $standardApiScopesV2"
    );
}

/// Every resource of the SMART 1 FHIR lists and the SMART 2 API lists is
/// among the known scopes, and `system/` ones only when asked for
/// (`AC4.157`).
#[test]
fn each_listed_resource_is_a_known_scope() {
    let (without, with) = (oauth::server_scopes(false), oauth::server_scopes(true));
    let knows = |list: &[String], scope: &str| list.iter().any(|s| s == scope);
    for resource in oauth::FHIR_V1_READ {
        for context in ["patient", "user"] {
            let scope = format!("{context}/{resource}.read");
            assert!(knows(&without, &scope) && knows(&with, &scope), "{scope}");
        }
        let scope = format!("system/{resource}.read");
        assert!(!knows(&without, &scope) && knows(&with, &scope), "{scope}");
    }
    for resource in oauth::FHIR_V1_WRITE {
        assert!(knows(&without, &format!("user/{resource}.write")));
        assert!(!knows(&without, &format!("system/{resource}.write")));
        assert!(knows(&with, &format!("system/{resource}.write")));
    }
    for (resource, letters) in oauth::API_V2_USER {
        assert!(knows(&without, &format!("user/{resource}.{letters}")));
    }
    for (resource, letters) in oauth::API_V2_PATIENT {
        assert!(knows(&without, &format!("patient/{resource}.{letters}")));
    }
    for operation in oauth::API_V2_OPERATIONS {
        assert!(knows(&without, operation), "{operation}");
    }
}
