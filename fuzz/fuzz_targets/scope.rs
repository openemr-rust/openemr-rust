//! A SMART scope from a client (`AC4.150`): parsing any text MUST NOT
//! panic, and a scope that parses keeps its own text as its identifier.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openemr_core::scope::{Scope, parse_str};

fuzz_target!(|text: &str| {
    if let Ok(scope) = Scope::parse(text) {
        let _ = scope.lookup_key();
        let _ = scope.permissions();
        let again = Scope::parse(scope.identifier());
        assert!(again.is_ok(), "a parsed scope's identifier parses again");
    }
    let _ = parse_str(text);
});
