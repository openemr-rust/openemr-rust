//! A registration's `jwks_uri` (`AC4.81`–`AC4.91`): reading its host from
//! any text MUST NOT panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openemr_server::registration::{html_escape, jwks_uri_host};

fuzz_target!(|text: &str| {
    let _ = jwks_uri_host(text);
    let _ = html_escape(text);
});
