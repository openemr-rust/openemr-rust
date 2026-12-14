//! A standard API request body (`AP6`): any bytes MUST NOT panic the
//! body reader, PHP's reading of its values, or the text checks.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openemr_server::api_validate::{
    body_fields, is_email, is_email_unicode, is_numeric, is_url, is_ymd, is_ymd_his, mysql_number,
    php_string,
};

fuzz_target!(|body: &[u8]| {
    for value in body_fields(body).values() {
        if let Some(text) = php_string(value) {
            let _ = (is_numeric(&text), mysql_number(&text));
            let _ = (is_email(&text), is_email_unicode(&text), is_url(&text));
            let _ = (is_ymd(&text), is_ymd_his(&text));
        }
    }
});
