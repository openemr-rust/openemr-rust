//! A launch token's decrypted context (`AC4.168`, `AC4.169`): any bytes
//! MUST NOT panic the reader, the item check, or PHP's URL check.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openemr_server::launch::{check_item, php_valid_url, read};

fuzz_target!(|bytes: &[u8]| {
    let _ = read(bytes);
    if let Ok(value) = serde_json::from_slice(bytes) {
        let _ = check_item(&value);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        let _ = php_valid_url(text);
    }
});
