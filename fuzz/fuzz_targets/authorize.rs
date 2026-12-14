//! An authorization request's query (`AC4.70`–`AC4.80`): any parameters
//! MUST NOT panic the checks made before and after the client is known.
//! The input is read as `a=b&c=d`.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openemr_server::authorize::{Params, before_client, form_encode, php_empty, redirect_matches};

fuzz_target!(|text: &str| {
    let params = Params::new(text.split('&').map(|pair| {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        (name.to_owned(), value.to_owned())
    }));
    let audiences = ["http://localhost/apis/default/fhir".to_owned()];
    let _ = before_client(&params, &audiences, &|launch| launch.len() == 8);
    let sent = params.get("redirect_uri");
    let _ = php_empty(sent);
    if let Some(sent) = sent {
        let registered = [
            "http://127.0.0.1/callback".to_owned(),
            "https://app.example/cb".to_owned(),
        ];
        let _ = redirect_matches(sent, &registered);
        let _ = form_encode(sent);
    }
});
