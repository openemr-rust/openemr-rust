//! U2F answers checked as `yubico/u2flib-server` 1.0.2, OpenEMR's library,
//! checks them (AC4.67). The values come from `fixtures/u2f-golden.php`,
//! run against that library: it made a key, signed a U2F answer, and
//! `doAuthenticate` accepted it, moving the counter from 4 to 5.

use openemr_auth::u2f::{Registration, U2fError, check_signature};

/// The registration after `doAuthenticate`, as `json_encode` wrote it.
const AFTER: &str = r#"{"keyHandle":"Z29sZGVuLWhhbmRsZQ","publicKey":"BJxFiyTgI+GClZCTtiXtianzlbtY4n2uJTc1ZM+aVMIMGeI0yN3a9A+4pmCOCbU+m3Gtk83DkHfKCHe6WoJ34z0=","certificate":"bm90IGEgY2VydGlmaWNhdGUv","counter":5}"#;
/// `sha256(appId) ‖ flags ‖ counter`.
const PREFIX: &str = "717fafc50a5e14143a9419f7daa79363b3596e8dfb776f2d8ac06dab6e1693160100000005";
const CLIENT_DATA: &str = r#"{"typ":"navigator.id.getAssertion","challenge":"ZgWqi5Dx4bGFBUY_tR1Q8_05IIi1YzNXMEtefb-T6kc","origin":"https:\/\/emr.example.test"}"#;
const SIGNATURE: &str = "3045022100c8259b818d51e86dc5e7a81db11d5f8a53036dfd2bd195bf259fbef81f930b09022064d58dc64e14df454edceb86058b943244c456c465e9492cf8523db42010c017";

fn hex(value: &str) -> Vec<u8> {
    (0..value.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&value[i..i + 2], 16).expect("hex"))
        .collect()
}

#[test]
fn an_answer_u2flib_accepts_is_accepted() {
    let after: Registration = serde_json::from_str(AFTER).expect("json");
    let before = Registration {
        counter: 4,
        ..after.clone()
    };
    let counter = check_signature(
        &before,
        &hex(PREFIX),
        CLIENT_DATA.as_bytes(),
        &hex(SIGNATURE),
    );
    assert_eq!(counter, Ok(5));
    assert_eq!(
        Registration {
            counter: 5,
            ..before
        }
        .to_php_json(),
        AFTER
    );
    assert_eq!(
        check_signature(
            &after,
            &hex(PREFIX),
            CLIENT_DATA.as_bytes(),
            &hex(SIGNATURE)
        ),
        Err(U2fError::CounterTooLow)
    );
}
