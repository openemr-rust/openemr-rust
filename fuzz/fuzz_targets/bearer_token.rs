//! An `Authorization` header and the token in it (`AP6.12`): any header
//! MUST NOT panic, and a token not signed by the site's key is refused.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openemr_auth::oauth_keys::{Signer, Verifier, new_key_pair};
use openemr_db::oauth_keys::OauthKeys;
use openemr_server::api::{bearer_claims, bearer_token};
use std::sync::LazyLock;

static KEYS: LazyLock<OauthKeys> = LazyLock::new(|| {
    let (private, public) = new_key_pair("synthetic passphrase").expect("pair");
    OauthKeys {
        signer: Signer::from_encrypted_pem(&private, "synthetic passphrase").expect("signer"),
        verifier: Verifier::from_pem(&public).expect("verifier"),
        encryption_key: String::new(),
    }
});

fuzz_target!(|header: &str| {
    let token = bearer_token(header);
    // Random input cannot carry a valid RS256 signature by the site's key.
    assert!(
        bearer_claims(&KEYS, token, 1_800_000_000.0).is_none(),
        "an unsigned token is refused"
    );
});
