//! The OAuth 2 keys against keys OpenEMR made (`AC4.146`, `AC4.149`):
//! synthetic fixtures from PHP's OpenSSL, in `tests/fixtures/oauth`.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use openemr_auth::oauth_keys::{Signer, Verifier, new_key_pair, new_passphrase};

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
    // Skipped when no directory is asked for: CI runs every ignored test.
    let Ok(out) = std::env::var("OPENEMR_KEY_OUT") else {
        return;
    };
    let dir = std::path::PathBuf::from(out);
    let passphrase = new_passphrase().expect("passphrase");
    let (private, public) = new_key_pair(&passphrase).expect("pair");
    std::fs::write(dir.join("oaprivate.key"), private.as_bytes()).expect("write");
    std::fs::write(dir.join("oapublic.key"), public).expect("write");
    std::fs::write(dir.join("passphrase.txt"), passphrase.as_bytes()).expect("write");
}
