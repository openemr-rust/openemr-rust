//! What a FHIR write reads first (`spec/fhir` `FH7.200`):
//! `RestControllerHelper::parseJsonRequestBody`, and PHP's `json_decode`.

use axum::Json;
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};

/// The largest body OpenEMR reads (`MAX_REQUEST_BODY_SIZE`, 2 MiB).
pub(crate) const MAX_BODY: usize = 2_097_152;

/// The nesting at which PHP's `json_decode` gives up, at its default depth.
const MAX_DEPTH: usize = 512;

/// An `OperationOutcome` of one issue (`UtilsService::createOperationOutcomeResource`).
pub(crate) fn outcome(status: StatusCode, severity: &str, code: &str, text: &str) -> Response {
    let body = json!({
        "resourceType": "OperationOutcome",
        "issue": [{ "severity": severity, "code": code, "details": { "text": text } }],
    });
    (status, Json(body)).into_response()
}

fn too_large() -> Response {
    outcome(
        StatusCode::PAYLOAD_TOO_LARGE,
        "error",
        "too-costly",
        "Request body too large",
    )
}

/// The body, refused when it is too large or empty (`FH7.200`).
///
/// # Errors
///
/// The refusal.
pub(crate) async fn read(headers: &HeaderMap, body: Body) -> Result<Bytes, Response> {
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|v| v.parse::<u128>().ok());
    if declared.is_some_and(|length| length > MAX_BODY as u128) {
        return Err(too_large());
    }
    let bytes = axum::body::to_bytes(body, MAX_BODY)
        .await
        .map_err(|_| too_large())?;
    if bytes.is_empty() {
        return Err(outcome(
            StatusCode::BAD_REQUEST,
            "error",
            "invalid",
            "Request body is empty or could not be read",
        ));
    }
    Ok(bytes)
}

/// The body as the PHP array OpenEMR makes of it: an object's members, or a
/// list's items under their indexes (`FH7.200`).
///
/// # Errors
///
/// The refusal of a body that is not JSON, or not an object or a list.
pub(crate) fn decode(bytes: &[u8]) -> Result<Map<String, Value>, Response> {
    let invalid = |text: &str| outcome(StatusCode::BAD_REQUEST, "error", "invalid", text);
    match php_json_decode(bytes) {
        Err(reason) => Err(invalid(&format!("Invalid JSON: {reason}"))),
        Ok(Value::Object(members)) => Ok(members),
        Ok(Value::Array(items)) => Ok(items
            .into_iter()
            .enumerate()
            .map(|(index, item)| (index.to_string(), item))
            .collect()),
        Ok(_) => Err(invalid("Request body must be a JSON object")),
    }
}

const UNPAIRED: &str = "Single unpaired UTF-16 surrogate in unicode escape";
const CONTROL: &str = "Control character error, possibly incorrectly encoded";
const MALFORMED: &str = "Malformed UTF-8 characters, possibly incorrectly encoded";

/// The four hex digits at `from` as a UTF-16 unit.
fn unit(bytes: &[u8], from: usize) -> Option<u16> {
    bytes
        .get(from..from + 4)
        .and_then(|hex| std::str::from_utf8(hex).ok())
        .and_then(|hex| u16::from_str_radix(hex, 16).ok())
}

/// The length of the UTF-8 character at `at`, if it is one.
fn utf8_length(bytes: &[u8], at: usize) -> Option<usize> {
    let end = (at + 4).min(bytes.len());
    let valid = match std::str::from_utf8(&bytes[at..end]) {
        Ok(text) => text,
        Err(error) => std::str::from_utf8(&bytes[at..at + error.valid_up_to()]).ok()?,
    };
    valid.chars().next().map(char::len_utf8)
}

/// The first problem PHP's scanner meets inside a string: its offset and
/// `json_last_error_msg`.
fn lexical_error(bytes: &[u8]) -> Option<(usize, &'static str)> {
    let mut at = 0;
    let mut in_string = false;
    while at < bytes.len() {
        let byte = bytes[at];
        if !in_string {
            in_string = byte == b'"';
            at += 1;
            continue;
        }
        match byte {
            b'"' => in_string = false,
            b'\\' => {
                if bytes.get(at + 1) == Some(&b'u')
                    && let Some(first) = unit(bytes, at + 2)
                {
                    if (0xD800..0xDC00).contains(&first) {
                        let paired = bytes.get(at + 6) == Some(&b'\\')
                            && bytes.get(at + 7) == Some(&b'u')
                            && unit(bytes, at + 8).is_some_and(|u| (0xDC00..0xE000).contains(&u));
                        if !paired {
                            return Some((at, UNPAIRED));
                        }
                        at += 12;
                        continue;
                    }
                    if (0xDC00..0xE000).contains(&first) {
                        return Some((at, UNPAIRED));
                    }
                }
                at += 2;
                continue;
            }
            0x00..=0x1F => return Some((at, CONTROL)),
            0x80..=0xFF => match utf8_length(bytes, at) {
                Some(length) => {
                    at += length;
                    continue;
                }
                None => return Some((at, MALFORMED)),
            },
            _ => {}
        }
        at += 1;
    }
    None
}

/// Where nesting first reaches PHP's limit, outside strings.
fn too_deep_at(bytes: &[u8]) -> Option<usize> {
    let (mut depth, mut in_string, mut escaped) = (0usize, false, false);
    for (at, &byte) in bytes.iter().enumerate() {
        if in_string {
            match (escaped, byte) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => {
                depth += 1;
                if depth >= MAX_DEPTH {
                    return Some(at);
                }
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

/// The byte offset serde's error points at.
fn offset_of(bytes: &[u8], error: &serde_json::Error) -> usize {
    let mut line_start = 0;
    let mut line = 1;
    for (at, &byte) in bytes.iter().enumerate() {
        if line == error.line() {
            break;
        }
        if byte == b'\n' {
            line += 1;
            line_start = at + 1;
        }
    }
    line_start + error.column().saturating_sub(1)
}

/// serde's reading, with no recursion limit: the caller has checked the depth.
fn parse(bytes: &[u8]) -> Result<Value, serde_json::Error> {
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    deserializer.disable_recursion_limit();
    let value = serde::Deserialize::deserialize(&mut deserializer)?;
    deserializer.end()?;
    Ok(value)
}

/// PHP's `json_decode($body, true)`: the value, or `json_last_error_msg`.
///
/// # Errors
///
/// PHP's message for the first error it meets.
pub(crate) fn php_json_decode(bytes: &[u8]) -> Result<Value, &'static str> {
    let lexical = lexical_error(bytes);
    let limit = too_deep_at(bytes);
    let text = limit.map_or(bytes, |at| &bytes[..at]);
    let syntax = match parse(text) {
        Ok(value) if limit.is_none() && lexical.is_none() => return Ok(value),
        Ok(_) => None,
        // Cut at the limit, the text ends early; that is not its error.
        Err(error) if limit.is_some() && error.is_eof() => None,
        Err(error) => Some(offset_of(text, &error)),
    };
    let first = [
        lexical,
        syntax.map(|at| (at, "Syntax error")),
        limit.map(|at| (at, "Maximum stack depth exceeded")),
    ]
    .into_iter()
    .flatten()
    .min_by_key(|(at, _)| *at);
    Err(first.map_or("Syntax error", |(_, message)| message))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::php_json_decode;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2048))]

        /// Any bytes are read or refused, never a panic; and valid JSON
        /// within PHP's depth reads as serde reads it.
        #[test]
        fn any_body_is_read_or_refused(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
            let _ = php_json_decode(&bytes);
        }

        #[test]
        fn json_reads_as_json(value in prop::collection::vec(".{0,8}", 0..4)) {
            let text = serde_json::to_string(&value).unwrap();
            prop_assert_eq!(php_json_decode(text.as_bytes()), Ok(serde_json::json!(value)));
        }
    }

    #[test]
    fn errors_are_named_as_php_names_them() {
        let decode = |s: &[u8]| php_json_decode(s);
        assert!(decode(br#"{"a": [1, {"b": null}]}"#).is_ok());
        assert_eq!(decode(b"not json"), Err("Syntax error"));
        assert_eq!(decode(b"{} x"), Err("Syntax error"));
        assert_eq!(decode(b"  "), Err("Syntax error"));
        let malformed = Err("Malformed UTF-8 characters, possibly incorrectly encoded");
        assert_eq!(decode(b"{\"a\":\"\xff\"}"), malformed);
        assert_eq!(decode(b"{\"a\":\"\xc3(\"}"), malformed);
        assert_eq!(
            decode(b"{\"a\":\"x\x01\"}"),
            Err("Control character error, possibly incorrectly encoded")
        );
        let unpaired = Err("Single unpaired UTF-16 surrogate in unicode escape");
        assert_eq!(decode(b"{\"a\":\"\x5cud800\"}"), unpaired);
        assert_eq!(decode(b"{\"a\":\"\x5cudc00\"}"), unpaired);
        assert!(decode(b"{\"a\":\"\x5cud83d\x5cude00 \xc3\xa9\"}").is_ok());
        let nest = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
        assert!(decode(nest(511).as_bytes()).is_ok());
        assert_eq!(
            decode(nest(512).as_bytes()),
            Err("Maximum stack depth exceeded")
        );
        assert_eq!(
            decode(nest(5000).as_bytes()),
            Err("Maximum stack depth exceeded")
        );
        // An error before the limit is that error.
        assert_eq!(
            decode(format!("x{}", nest(600)).as_bytes()),
            Err("Syntax error")
        );
    }
}
