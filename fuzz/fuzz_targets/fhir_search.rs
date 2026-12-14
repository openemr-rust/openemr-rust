//! A FHIR search's query (`FH7`): any pairs of names and values MUST NOT
//! panic the search reader. The input is read as `a=b&c=d`.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openemr_server::fhir_search::search;

fuzz_target!(|text: &str| {
    let pairs: Vec<(String, String)> = text
        .split('&')
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (name.to_owned(), value.to_owned())
        })
        .collect();
    let _ = search(&pairs);
});
