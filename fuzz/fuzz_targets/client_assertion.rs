//! A client assertion (`AC4.117`) and a client's key set: any text MUST
//! NOT panic either parser, or the check of one against the other, which
//! accepts nothing unsigned.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openemr_server::assertion::{check, key_set, parse};

fuzz_target!(|text: &str| {
    // The assertion, and after the first line feed its client's key set.
    let (jwt, set) = text.split_once('\n').unwrap_or((text, text));
    let keys = key_set(set);
    assert!(keys.as_ref().map_or(0, Vec::len) <= 50);
    let Some(assertion) = parse(jwt) else {
        return;
    };
    let _ = assertion.names_a_key_of(set);
    if let (Some(client), Ok(keys)) = (assertion.subject(), keys) {
        let accepted = check(&assertion, client, "https://t", &keys, 1_700_000_000.0);
        // No fuzzed text carries a signature of one of its own keys.
        assert!(accepted.is_err());
    }
});
