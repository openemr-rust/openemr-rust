//! The standard API's route table (`AP6.24`): any method and path MUST NOT
//! panic the router, and a route found has its parameters in the path.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openemr_server::api::resolve;

const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

fuzz_target!(|input: (u8, &str)| {
    let (method, path) = input;
    let method = METHODS[usize::from(method) % METHODS.len()];
    if let Some((_, values)) = resolve(method, path) {
        for value in values {
            assert!(path.contains(value), "a parameter comes from the path");
        }
    }
});
