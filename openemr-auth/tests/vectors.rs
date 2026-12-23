//! openemr-auth against vectors made by PHP from OpenEMR's `AuthHash`
//! (`tests/vectors.php`, `tests/authhash.php`).

use std::collections::HashMap;
use std::io::Write as _;
use std::process::{Command, Stdio};

use openemr_auth::{Policy, hash, needs_rehash, verify};
use serde_json::Value;

fn vectors() -> Value {
    serde_json::from_str(include_str!("vectors.json")).expect("vectors.json")
}

fn policy(globals: &Value) -> Policy {
    let globals: HashMap<String, String> = globals
        .as_object()
        .expect("globals")
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().expect("string").to_owned()))
        .collect();
    Policy::from_globals(|name| globals.get(name).map(String::as_str))
}

#[test]
fn every_verify_vector_matches_php() {
    let vectors = vectors();
    let cases = vectors["verify"].as_array().expect("verify");
    assert!(cases.len() > 100);
    for case in cases {
        let password = case["password"].as_str().expect("password");
        let stored = case["hash"].as_str().expect("hash");
        let expected = case["valid"].as_bool().expect("valid");
        assert_eq!(
            verify(password, stored),
            expected,
            "AC4.20/AC4.21: {password:?} against {stored}"
        );
    }
}

#[test]
fn every_rehash_vector_matches_php() {
    let vectors = vectors();
    for setting in vectors["rehash"].as_array().expect("rehash") {
        let policy = policy(&setting["globals"]);
        for case in setting["cases"].as_array().expect("cases") {
            let stored = case["hash"].as_str().expect("hash");
            let expected = case["needs_rehash"].as_bool().expect("needs_rehash");
            assert_eq!(
                needs_rehash(&policy, stored),
                expected,
                "AC4.23: {stored} under {:?}",
                setting["globals"]
            );
        }
    }
}

/// Small costs so the test runs quickly; the default policy is covered by
/// the PHP check below.
fn quick_policies() -> Vec<Value> {
    let base = serde_json::json!({
        "gbl_auth_hash_algo": "DEFAULT",
        "gbl_auth_bcrypt_hash_cost": "DEFAULT",
        "gbl_auth_argon_hash_memory_cost": "DEFAULT",
        "gbl_auth_argon_hash_time_cost": "DEFAULT",
        "gbl_auth_argon_hash_thread_cost": "DEFAULT",
        "gbl_auth_sha512_rounds": "100000",
    });
    let with = |pairs: &[(&str, &str)]| {
        let mut g = base.clone();
        for (k, v) in pairs {
            g[*k] = Value::String((*v).to_owned());
        }
        g
    };
    vec![
        with(&[
            ("gbl_auth_hash_algo", "BCRYPT"),
            ("gbl_auth_bcrypt_hash_cost", "5"),
        ]),
        with(&[
            ("gbl_auth_hash_algo", "ARGON2I"),
            ("gbl_auth_argon_hash_memory_cost", "1024"),
            ("gbl_auth_argon_hash_time_cost", "1"),
            ("gbl_auth_argon_hash_thread_cost", "1"),
        ]),
        with(&[
            ("gbl_auth_hash_algo", "ARGON2ID"),
            ("gbl_auth_argon_hash_memory_cost", "1024"),
            ("gbl_auth_argon_hash_time_cost", "2"),
            ("gbl_auth_argon_hash_thread_cost", "2"),
        ]),
        with(&[
            ("gbl_auth_hash_algo", "SHA512HASH"),
            ("gbl_auth_sha512_rounds", "1000"),
        ]),
        base,
    ]
}

const PASSWORDS: [&str; 2] = [
    "correct horse battery staple",
    "p\u{e4}ssw\u{f6}rd \u{2713}",
];

#[test]
fn new_hashes_verify_and_need_no_rehash() {
    for globals in quick_policies().iter().take(4) {
        let policy = policy(globals);
        for password in PASSWORDS {
            let made = hash(&policy, password).expect("hash");
            assert!(verify(password, &made), "AC4.24: {made}");
            assert!(!verify(&format!("{password}x"), &made));
            assert!(
                !needs_rehash(&policy, &made),
                "AC4.24: {made} under {policy:?}"
            );
        }
    }
}

/// AC4.24: a hash made here verifies in PHP OpenEMR, which would keep it.
/// Needs `php` 8.4 or later on the PATH.
#[test]
#[ignore = "needs php"]
fn new_hashes_verify_in_php_openemr() {
    let mut cases = Vec::new();
    for globals in quick_policies() {
        let policy = policy(&globals);
        for password in PASSWORDS {
            let made = hash(&policy, password).expect("hash");
            cases.push(serde_json::json!({"password": password, "hash": made, "globals": globals}));
        }
    }
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/check.php");
    let mut php = Command::new("php")
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("run php");
    php.stdin
        .take()
        .expect("stdin")
        .write_all(Value::Array(cases.clone()).to_string().as_bytes())
        .expect("write");
    let output = php.wait_with_output().expect("php");
    assert!(output.status.success(), "php failed");
    let results: Vec<Value> = serde_json::from_slice(&output.stdout).expect("json");
    assert_eq!(results.len(), cases.len());
    for (case, result) in cases.iter().zip(results) {
        assert_eq!(
            result["valid"],
            Value::Bool(true),
            "PHP verifies {}",
            case["hash"]
        );
        assert_eq!(
            result["needs_rehash"],
            Value::Bool(false),
            "PHP keeps {}",
            case["hash"]
        );
    }
}

/// 5000 rounds are crypt's own default, which a library may leave unsaid;
/// OpenEMR always writes them, and reads them back (`AC4.23`, `AC4.24`).
#[test]
fn a_sha512_hash_names_its_rounds_even_when_they_are_the_default() {
    let policy = openemr_auth::Policy::from_globals(|name| match name {
        "gbl_auth_hash_algo" => Some("SHA512HASH"),
        "gbl_auth_sha512_rounds" => Some("5000"),
        _ => None,
    });
    let made = openemr_auth::hash(&policy, "correct horse").expect("hash");
    assert!(made.starts_with("$6$rounds=5000$"), "{made}");
    assert_eq!(made.split('$').count(), 5, "{made}");
    assert!(openemr_auth::verify("correct horse", &made));
    assert!(!openemr_auth::verify("wrong horse", &made));
    assert!(!openemr_auth::needs_rehash(&policy, &made));
}
