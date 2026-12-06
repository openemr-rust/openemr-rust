//! OpenEMR's request validation (the Particle validator its services use,
//! `spec/api` `AP6.38`), and the PHP readings of a JSON body it rests on.

use serde_json::{Map, Value, json};

/// A body as OpenEMR reads it: `(array) json_decode(body)`. A body that is
/// not a JSON object gives no fields (`AP6.38`).
#[must_use]
pub fn body_fields(body: &[u8]) -> Map<String, Value> {
    match serde_json::from_slice(body) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// The fields of `fields` named in `allowed` (`BaseService::filterData`),
/// in the body's order.
#[must_use]
pub fn filter(fields: &Map<String, Value>, allowed: &[&str]) -> Map<String, Value> {
    fields
        .iter()
        .filter(|(name, _)| allowed.contains(&name.as_str()))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// A JSON value as PHP's string conversion writes it; `None` for null,
/// an array, or an object.
#[must_use]
pub fn php_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Bool(true) => Some("1".to_owned()),
        Value::Bool(false) => Some(String::new()),
        Value::Number(n) => Some(match n.as_f64() {
            Some(f) if n.is_f64() && f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 => {
                #[allow(clippy::cast_possible_truncation)]
                let whole = f as i64;
                whole.to_string()
            }
            _ => n.to_string(),
        }),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

/// PHP's `is_numeric`: optional whitespace, a sign, digits with an
/// optional fraction, an optional exponent, then optional whitespace.
#[must_use]
pub fn is_numeric(text: &str) -> bool {
    let s = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let s = s.trim_end_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let s = s.strip_prefix(['+', '-']).unwrap_or(s);
    let (mantissa, exponent) = match s.find(['e', 'E']) {
        Some(at) => (&s[..at], Some(&s[at + 1..])),
        None => (s, None),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
    let mantissa_ok = digits(whole)
        && digits(fraction)
        && (!whole.is_empty() || !fraction.is_empty())
        && (mantissa.contains('.') || !whole.is_empty());
    let exponent_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['+', '-']).unwrap_or(e);
        !e.is_empty() && digits(e)
    });
    mantissa_ok && exponent_ok
}

/// The number MySQL reads from `text` when it compares it with a number:
/// the longest number its text begins with, after leading whitespace;
/// `0` when none.
#[must_use]
pub fn mysql_number(text: &str) -> f64 {
    let s = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    (1..=s.len())
        .rev()
        .filter(|&end| s.is_char_boundary(end))
        .map(|end| &s[..end])
        .find(|prefix| is_numeric(prefix) && !prefix.ends_with(char::is_whitespace))
        .and_then(|prefix| prefix.parse::<f64>().ok())
        .unwrap_or(0.0)
}

/// The characters of an unquoted email local part
/// (`FILTER_VALIDATE_EMAIL`).
fn atext(c: char) -> bool {
    c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~".contains(c)
}

/// PHP's `FILTER_VALIDATE_EMAIL`, for its common forms: a dot-atom local
/// part of at most 64 characters, `@`, and a domain of one or more
/// labels of letters, digits, and inner hyphens, each followed by a dot,
/// then a top-level label beginning with a letter. Quoted local parts and
/// address literals are refused.
#[must_use]
pub fn is_email(text: &str) -> bool {
    let Some((local, domain)) = text.rsplit_once('@') else {
        return false;
    };
    let local_ok = !local.is_empty()
        && local.len() <= 64
        && local
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(atext));
    let label = |l: &str| {
        !l.is_empty()
            && l.len() < 64
            && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    let labels: Vec<&str> = domain.split('.').collect();
    let domain_ok = labels.len() >= 2
        && labels.iter().all(|l| label(l))
        && labels.last().is_some_and(|tld| {
            tld.starts_with(|c: char| c.is_ascii_alphabetic()) || tld.starts_with("xn--")
        });
    text.len() <= 254 && local_ok && domain_ok
}

/// PHP's `FILTER_VALIDATE_URL`, for its common forms: a scheme, then a
/// host (letters, digits, hyphens, and dots, or an IPv6 literal) unless
/// the scheme is `mailto`, `news`, or `file`; no spaces or controls.
#[must_use]
pub fn is_url(text: &str) -> bool {
    if text.is_empty()
        || text
            .chars()
            .any(|c| c.is_ascii_control() || c == ' ' || !c.is_ascii())
    {
        return false;
    }
    let Some((scheme, rest)) = text.split_once(':') else {
        return false;
    };
    let scheme_ok = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    if !scheme_ok {
        return false;
    }
    let lower = scheme.to_ascii_lowercase();
    let host = rest.strip_prefix("//").map(|after| {
        let authority = after.split(['/', '?', '#']).next().unwrap_or("");
        let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        if host_port.starts_with('[') {
            host_port.split_once(']').map_or("", |(h, _)| h).to_owned() + "]"
        } else {
            host_port.split(':').next().unwrap_or("").to_owned()
        }
    });
    match host.as_deref() {
        None | Some("") => matches!(lower.as_str(), "mailto" | "news" | "file"),
        Some(h) if h.starts_with('[') => h.len() > 2,
        Some(h) => {
            if lower == "http" || lower == "https" {
                h.split('.').all(|l| {
                    !l.is_empty()
                        && l.len() < 64
                        && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                        && !l.starts_with('-')
                        && !l.ends_with('-')
                })
            } else {
                true
            }
        }
    }
}

/// A rule after a chain's presence and emptiness checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// `lengthBetween(min, max)`: the byte length.
    LengthBetween(usize, usize),
    /// `numeric()`.
    Numeric,
    /// `email()`.
    Email,
    /// `url()`.
    Url,
    /// `uuid()`: the 8-4-4-4-12 hex format.
    Uuid,
    /// `callback(...)`, already decided: whether it answered `true`.
    Callback(bool),
}

/// A field held an array or object, which PHP cannot read as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreadable;

/// One field's checks (Particle's `Chain`).
#[derive(Debug, Clone)]
pub struct Chain {
    /// The field.
    pub key: &'static str,
    /// The name messages use; the key with `_` as spaces when none.
    pub name: Option<&'static str>,
    /// Whether the field must be present.
    pub required: bool,
    /// Whether an empty value (`""`, null) passes and ends the checks.
    pub allow_empty: bool,
    /// The rules, in order; every one runs.
    pub rules: Vec<Rule>,
}

impl Chain {
    /// `required(key)`: present and not empty.
    #[must_use]
    pub const fn required(key: &'static str, rules: Vec<Rule>) -> Self {
        Self {
            key,
            name: None,
            required: true,
            allow_empty: false,
            rules,
        }
    }

    /// The name messages use.
    #[must_use]
    pub fn named(self, name: &'static str) -> Self {
        Self {
            name: Some(name),
            ..self
        }
    }

    /// `optional(key)`: may be absent or empty.
    #[must_use]
    pub const fn optional(key: &'static str, rules: Vec<Rule>) -> Self {
        Self {
            key,
            name: None,
            required: false,
            allow_empty: true,
            rules,
        }
    }
}

fn is_uuid_format(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(p, n)| p.len() == n && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Run `chains` over `fields` as Particle does, answering its messages:
/// `{key: {"Rule::REASON": message}}`, empty when valid. `Err` when a
/// value cannot be read as text (an array or object), which OpenEMR
/// answers with an internal error.
///
/// # Errors
///
/// A field to be checked holds an array or object.
pub fn validate(
    chains: &[Chain],
    fields: &Map<String, Value>,
) -> Result<Map<String, Value>, Unreadable> {
    let mut messages = Map::new();
    for chain in chains {
        let name = chain
            .name
            .map_or_else(|| chain.key.replace('_', " "), str::to_owned);
        let mut failures = Map::new();
        let mut fail = |reason: &str, message: String| {
            failures.insert(reason.to_owned(), json!(message));
        };
        match fields.get(chain.key) {
            None => {
                if chain.required {
                    fail(
                        "Required::NON_EXISTENT_KEY",
                        format!("{} must be provided, but does not exist", chain.key),
                    );
                }
            }
            Some(value) => {
                let empty = matches!(value, Value::Null)
                    || value.as_str().is_some_and(str::is_empty)
                    || value.as_array().is_some_and(Vec::is_empty);
                if empty {
                    if !chain.allow_empty {
                        fail("NotEmpty::EMPTY_VALUE", format!("{name} must not be empty"));
                    }
                } else {
                    let text = php_string(value).ok_or(Unreadable)?;
                    for rule in &chain.rules {
                        match *rule {
                            Rule::LengthBetween(min, max) => {
                                if text.len() < min {
                                    fail(
                                        "LengthBetween::TOO_SHORT",
                                        format!("{name} must be {min} characters or longer"),
                                    );
                                } else if text.len() > max {
                                    fail(
                                        "LengthBetween::TOO_LONG",
                                        format!("{name} must be {max} characters or shorter"),
                                    );
                                }
                            }
                            Rule::Numeric => {
                                if !(value.is_number() || is_numeric(&text)) {
                                    fail("Numeric::NOT_NUMERIC", format!("{name} must be numeric"));
                                }
                            }
                            Rule::Email => {
                                if !is_email(&text) {
                                    fail(
                                        "Email::INVALID_VALUE",
                                        format!("{name} must be a valid email address"),
                                    );
                                }
                            }
                            Rule::Url => {
                                if !is_url(&text) {
                                    fail("Url::INVALID_URL", format!("{name} must be a valid URL"));
                                }
                            }
                            Rule::Uuid => {
                                if !is_uuid_format(&text) {
                                    fail(
                                        "Uuid::INVALID_UUID",
                                        format!("{name} must be a valid UUID (valid format)"),
                                    );
                                }
                            }
                            Rule::Callback(passed) => {
                                if !passed {
                                    fail("Callback::INVALID_VALUE", format!("{name} is invalid"));
                                }
                            }
                        }
                    }
                }
            }
        }
        if !failures.is_empty() {
            messages.insert(chain.key.to_owned(), Value::Object(failures));
        }
    }
    Ok(messages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn php_numbers_are_read_as_is_numeric_reads_them() {
        for yes in ["1", " 1", "1 ", "-1.5", ".5", "5.", "1e3", "+2E-2"] {
            assert!(is_numeric(yes), "{yes}");
        }
        for no in ["", "abc", "12ab", "1e", ".", "0x1A", "1 2", "e3"] {
            assert!(!is_numeric(no), "{no}");
        }
    }

    #[test]
    fn mysql_reads_the_number_text_begins_with() {
        assert!((mysql_number(" 3abc") - 3.0).abs() < f64::EPSILON);
        assert!((mysql_number("3e0") - 3.0).abs() < f64::EPSILON);
        assert!((mysql_number("1.5x") - 1.5).abs() < f64::EPSILON);
        assert!(mysql_number("abc").abs() < f64::EPSILON);
    }

    #[test]
    fn emails_and_urls_as_php_filters_them() {
        assert!(is_email("clinic@example.org"));
        assert!(is_email("a.b+c@mail.example.co"));
        for no in [
            "nope",
            "x",
            "a@localhost",
            "a..b@example.org",
            "a@-x.org",
            "a@example.1",
        ] {
            assert!(!is_email(no), "{no}");
        }
        assert!(is_url("https://example.org/a?b#c"));
        assert!(is_url("mailto:x@example.org"));
        assert!(is_url("ftp://host"));
        for no in [
            "not a url",
            "example.org",
            "http://",
            "http://ex ample.org",
            "https://-x.org",
        ] {
            assert!(!is_url(no), "{no}");
        }
    }

    #[test]
    fn particle_messages_name_the_key_or_the_name() {
        let chains = [
            Chain::required("name", vec![Rule::LengthBetween(2, 255)]),
            Chain::required(
                "facility_npi",
                vec![Rule::Numeric, Rule::LengthBetween(10, 15)],
            ),
            Chain::optional("email", vec![Rule::Email]),
        ];
        let fields = body_fields(br#"{"facility_npi": "12ab", "email": null}"#);
        assert_eq!(
            Value::Object(validate(&chains, &fields).expect("readable")),
            json!({
                "name": {"Required::NON_EXISTENT_KEY": "name must be provided, but does not exist"},
                "facility_npi": {
                    "Numeric::NOT_NUMERIC": "facility npi must be numeric",
                    "LengthBetween::TOO_SHORT": "facility npi must be 10 characters or longer"
                }
            })
        );
        assert!(validate(&chains, &body_fields(br#"{"name": ["a"]}"#)).is_err());
    }

    #[test]
    fn bodies_that_are_not_objects_have_no_fields() {
        assert!(body_fields(b"nope").is_empty());
        assert!(body_fields(b"[1, 2]").is_empty());
        assert_eq!(
            php_string(&json!(1_234_567_893)).as_deref(),
            Some("1234567893")
        );
        assert_eq!(php_string(&json!(1.0)).as_deref(), Some("1"));
        assert_eq!(php_string(&json!(false)).as_deref(), Some(""));
    }
}
