//! A U2F answer from the browser (`AC4`) and a stored registration: any
//! text MUST NOT panic the check, and no made-up answer passes it.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openemr_auth::u2f::{Assertion, Registration, verify};

const APP_ID: &str = "https://localhost";
const CHALLENGE: [u8; 32] = [7; 32];

/// P-256's generator, uncompressed, as a registration stores a key.
const POINT: &str =
    "BGsX0fLhLEJH+Lzm5WOkQPJ3A32BLeszoPShOUXYmMKWT+NC4v4af5uO5+tKfA+eFivOM1drMV7Oy7ZAaDe/UfU=";

fuzz_target!(|input: (&str, &str, &str, &str)| {
    let (client_data_json, authenticator_data, signature, stored) = input;
    let registration = serde_json::from_str::<Registration>(stored).unwrap_or(Registration {
        key_handle: "synthetic".to_owned(),
        public_key: POINT.to_owned(),
        certificate: String::new(),
        counter: -1,
    });
    let _ = registration.to_php_json();
    let assertion = Assertion {
        key_handle: registration.key_handle.clone(),
        client_data_json: client_data_json.to_owned(),
        authenticator_data: authenticator_data.to_owned(),
        signature: signature.to_owned(),
    };
    assert!(
        verify(&registration, APP_ID, &CHALLENGE, &assertion).is_err(),
        "a made-up answer is refused"
    );
});
