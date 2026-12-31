//! A NUL in what a client sends, which PostgreSQL's text cannot hold
//! (`AC4.193`).

use serde_json::Value;

/// Whether a JSON value holds a NUL in a text or a member's name.
fn in_json(value: &Value) -> bool {
    match value {
        Value::String(text) => text.contains('\0'),
        Value::Array(items) => items.iter().any(in_json),
        Value::Object(members) => members
            .iter()
            .any(|(name, value)| name.contains('\0') || in_json(value)),
        _ => false,
    }
}

/// Whether a request's query or its body, a form's or JSON, holds a NUL.
pub(crate) fn is_in(query: Option<&str>, body: &[u8]) -> bool {
    let encoded = |bytes: &[u8]| bytes.windows(3).any(|three| three == b"%00");
    query.is_some_and(|q| encoded(q.as_bytes()))
        || match serde_json::from_slice::<Value>(body) {
            Ok(value) => in_json(&value),
            Err(_) => body.contains(&0) || encoded(body),
        }
}

#[cfg(test)]
mod tests {
    use super::is_in;
    use serde_json::json;

    /// `AC4.193`
    #[test]
    fn a_nul_is_found_as_it_would_be_read() {
        assert!(is_in(Some("a=1&client_id=x%00"), b""));
        assert!(is_in(None, b"client_id=%00&a=1"));
        assert!(is_in(None, b"client_id=\0"));
        for held in [json!({ "a": ["x\0"] }), json!({ "\0": 1 })] {
            assert!(is_in(None, held.to_string().as_bytes()), "{held}");
        }
    }

    #[test]
    fn what_only_looks_like_a_nul_is_not_one() {
        assert!(!is_in(None, b""));
        // An encoded percent sign, then two digits.
        assert!(!is_in(Some("a=%2500"), b"a=%2500"));
        for plain in [json!({ "a": "%00" }), json!({ "a": r"\u0" })] {
            assert!(!is_in(None, plain.to_string().as_bytes()), "{plain}");
        }
    }
}
