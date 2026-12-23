//! A client assertion (`AC4.117`) and a client's key set: any text MUST
//! NOT panic either parser.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openemr_server::assertion::{key_set, parse};

fuzz_target!(|text: &str| {
    if let Some(assertion) = parse(text) {
        let _ = assertion.subject();
    }
    let _ = key_set(text);
});
