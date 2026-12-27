//! The OAuth 2 keys against keys OpenEMR made (`AC4.146`, `AC4.149`):
//! synthetic fixtures from PHP's OpenSSL, in `tests/fixtures/oauth`.

use std::collections::HashSet;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use openemr_auth::oauth_keys::{Signer, Verifier, new_key_pair, new_passphrase, random_token};

const PRIVATE: &str = include_str!("fixtures/oauth/oaprivate.key");
const PUBLIC: &str = include_str!("fixtures/oauth/oapublic.key");
const PASSPHRASE: &str = include_str!("fixtures/oauth/passphrase.txt");
const JWK: &str = include_str!("fixtures/oauth/jwk.json");
const SIGNATURE: &str = include_str!("fixtures/oauth/signature.b64");

#[test]
fn openemrs_private_key_reads_and_signs_as_php_does() {
    let signer = Signer::from_encrypted_pem(PRIVATE, PASSPHRASE).expect("OpenEMR's key");
    let php = STANDARD.decode(SIGNATURE.trim()).expect("base64");
    // RSASSA-PKCS1-v1_5 is deterministic: the same key and message give the
    // same signature.
    assert_eq!(signer.sign_rs256(b"synthetic"), php);
    let verifier = Verifier::from_pem(PUBLIC).expect("OpenEMR's public key");
    assert!(verifier.verify_rs256(b"synthetic", &php));
}

#[test]
fn the_jwk_is_openemrs() {
    let verifier = Verifier::from_pem(PUBLIC).expect("public key");
    let php: serde_json::Value = serde_json::from_str(JWK).expect("json");
    assert_eq!(serde_json::json!({ "keys": [verifier.jwk()] }), php);
}

/// Writes a new pair for PHP to read back (`OPENEMR_KEY_OUT`, a directory).
#[test]
#[ignore = "writes keys for the PHP round trip"]
fn write_a_pair_for_php() {
    // W0.46. Only an explicit fixture run should select this writer.
    let out = std::env::var("OPENEMR_KEY_OUT").expect("set OPENEMR_KEY_OUT to a private directory");
    let dir = std::path::PathBuf::from(out);
    let passphrase = new_passphrase().expect("passphrase");
    let (private, public) = new_key_pair(&passphrase).expect("pair");
    std::fs::write(dir.join("oaprivate.key"), private.as_bytes()).expect("write");
    std::fs::write(dir.join("oapublic.key"), public).expect("write");
    std::fs::write(dir.join("passphrase.txt"), passphrase.as_bytes()).expect("write");
}

/// RS384, as a client signs its assertion, checked with the key a JSON Web
/// Key's parts make (`AC4.117`).
#[test]
fn an_rs384_signature_verifies_with_the_jwks_parts() {
    let signer = Signer::from_encrypted_pem(PRIVATE, PASSPHRASE).expect("OpenEMR's key");
    let jwk = Verifier::from_pem(PUBLIC).expect("public key").jwk();
    let part = |name: &str| {
        URL_SAFE_NO_PAD
            .decode(jwk[name].as_str().expect("a part"))
            .expect("base64url")
    };
    let verifier = Verifier::from_components(&part("n"), &part("e")).expect("key");
    let signature = signer.sign_rs384(b"synthetic");
    assert!(verifier.verify_rs384(b"synthetic", &signature));
    assert!(!verifier.verify_rs384(b"other", &signature));
    assert!(!verifier.verify_rs256(b"synthetic", &signature));
    assert_eq!(format!("{signer:?}"), "Signer(..)", "no key in a log");
}

#[test]
fn random_values_have_their_length_and_differ() {
    let (a, b) = (random_token(32), random_token(32));
    let (a, b) = (a.expect("token"), b.expect("token"));
    assert_eq!(URL_SAFE_NO_PAD.decode(&a).expect("base64url").len(), 32);
    assert_ne!(a, b);
    // Sixty characters drawn from 62: a handful of kinds would be a fault.
    let passphrase = new_passphrase().expect("passphrase");
    let kinds: HashSet<char> = passphrase.chars().collect();
    assert!(kinds.len() > 10, "{} kinds", kinds.len());
}
