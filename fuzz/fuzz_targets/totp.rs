//! A TOTP secret as stored and a code as typed (`AC4`): any text MUST NOT
//! panic the base32 reader or the code check.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openemr_auth::totp::{base32_decode, matched_step};

fuzz_target!(|input: (&str, &str, u64)| {
    let (secret, given, now) = input;
    let _ = base32_decode(secret);
    let _ = matched_step(secret, given, now);
});
