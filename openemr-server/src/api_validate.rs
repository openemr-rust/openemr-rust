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
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "whole and below 1e15, so exact"
                )]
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

/// PHP's `FILTER_VALIDATE_EMAIL` with `FILTER_FLAG_EMAIL_UNICODE`: as
/// [`is_email`], and a local part may also hold characters beyond ASCII.
#[must_use]
pub fn is_email_unicode(text: &str) -> bool {
    let Some((local, domain)) = text.rsplit_once('@') else {
        return false;
    };
    let ascii: String = local
        .chars()
        .map(|c| if c.is_ascii() { c } else { 'a' })
        .collect();
    is_email(&format!("{ascii}@{domain}"))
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    /// `lengthBetween(min, max)`: the byte length.
    LengthBetween(usize, usize),
    /// `length(n)`: exactly `n` bytes.
    Length(usize),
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
    /// `callback(...)` that refuses by throwing `InvalidValueException`,
    /// already decided: whether it passed, and the reason and message it
    /// throws when not.
    Thrown(bool, String, String),
    /// `string()`: a JSON string; a failure ends the chain.
    IsString,
    /// `datetime('Y-m-d')`: `YYYY-MM-DD`, a real date.
    Date,
    /// `datetime('Y-m-d H:i:s')`: `YYYY-MM-DD HH:MM:SS`, a real date and time.
    DateTime,
    /// `regex(...)` of one of the patterns the validators use.
    Regex(Pattern),
    /// `between(min, max)`: the number, both ends included.
    Between(i64, i64),
}

/// A pattern a `regex` rule tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern {
    /// `/^[1-9][0-9]*$/`.
    PositiveInteger,
    /// `/^[0-9]{1,4}$/`.
    UpToFourDigits,
    /// `/^[A-Za-z0-9 .\-_\/]{1,255}$/`.
    LotNumber,
}

impl Pattern {
    /// Whether `text` matches, as `preg_match` does (a `$` also before a
    /// final newline).
    #[must_use]
    pub fn matches(self, text: &str) -> bool {
        let text = text.strip_suffix('\n').unwrap_or(text);
        let bytes = text.as_bytes();
        match self {
            Self::PositiveInteger => {
                bytes.first().is_some_and(|b| (b'1'..=b'9').contains(b))
                    && bytes.iter().all(u8::is_ascii_digit)
            }
            Self::UpToFourDigits => {
                (1..=4).contains(&bytes.len()) && bytes.iter().all(u8::is_ascii_digit)
            }
            Self::LotNumber => {
                (1..=255).contains(&bytes.len())
                    && bytes
                        .iter()
                        .all(|b| b.is_ascii_alphanumeric() || b" .-_/".contains(b))
            }
        }
    }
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

/// Whether `text` is `YYYY-MM-DD` naming a real date, as PHP's
/// `date_create_from_format('Y-m-d')` reads it back unchanged.
#[must_use]
pub fn is_ymd(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| -> Option<u32> {
        let s = &text[r];
        s.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| s.parse().ok())
            .flatten()
    };
    let (Some(y), Some(m), Some(d)) = (digits(0..4), digits(5..7), digits(8..10)) else {
        return false;
    };
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    y > 0 && (1..=days).contains(&d)
}

/// Whether `text` is `YYYY-MM-DD HH:MM:SS` naming a real date and time, as
/// `date_create_from_format('Y-m-d H:i:s')` reads it back unchanged.
#[must_use]
pub fn is_ymd_his(text: &str) -> bool {
    let Some((date, time)) = text.split_once(' ') else {
        return false;
    };
    let t = time.as_bytes();
    if !is_ymd(date) || t.len() != 8 || t[2] != b':' || t[5] != b':' {
        return false;
    }
    let part = |r: std::ops::Range<usize>| -> Option<u32> {
        let s = &time[r];
        s.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| s.parse().ok())
            .flatten()
    };
    matches!(
        (part(0..2), part(3..5), part(6..8)),
        (Some(h), Some(m), Some(s)) if h < 24 && m < 60 && s < 60
    )
}

/// A failure's reason and message when `failed`.
fn unless(
    passed: bool,
    reason: &str,
    message: impl FnOnce() -> String,
) -> Option<(String, String)> {
    (!passed).then(|| (reason.to_owned(), message()))
}

/// A rule that reads `value` as text over it: its failure, if any.
fn check_text(
    rule: &Rule,
    name: &str,
    value: &Value,
) -> Result<Option<(String, String)>, Unreadable> {
    let text = php_string(value).ok_or(Unreadable)?;
    Ok(match rule {
        Rule::LengthBetween(min, _) if text.len() < *min => Some((
            "LengthBetween::TOO_SHORT".to_owned(),
            format!("{name} must be {min} characters or longer"),
        )),
        Rule::LengthBetween(_, max) => {
            unless(text.len() <= *max, "LengthBetween::TOO_LONG", || {
                format!("{name} must be {max} characters or shorter")
            })
        }
        Rule::Length(n) if text.len() < *n => Some((
            "Length::TOO_SHORT".to_owned(),
            format!("{name} is too short and must be {n} characters long"),
        )),
        Rule::Length(n) => unless(text.len() == *n, "Length::TOO_LONG", || {
            format!("{name} is too long and must be {n} characters long")
        }),
        Rule::Numeric => unless(
            value.is_number() || (!value.is_boolean() && is_numeric(&text)),
            "Numeric::NOT_NUMERIC",
            || format!("{name} must be numeric"),
        ),
        Rule::Email => unless(is_email(&text), "Email::INVALID_VALUE", || {
            format!("{name} must be a valid email address")
        }),
        Rule::Url => unless(is_url(&text), "Url::INVALID_URL", || {
            format!("{name} must be a valid URL")
        }),
        Rule::Uuid => unless(is_uuid_format(&text), "Uuid::INVALID_UUID", || {
            format!("{name} must be a valid UUID (valid format)")
        }),
        Rule::Date => unless(is_ymd(&text), "DateTime::INVALID_VALUE", || {
            format!("{name} must be a valid date")
        }),
        Rule::DateTime => unless(is_ymd_his(&text), "DateTime::INVALID_VALUE", || {
            format!("{name} must be a valid date")
        }),
        Rule::Regex(pattern) => unless(pattern.matches(&text), "Regex::NO_MATCH", || {
            format!("{name} is invalid")
        }),
        Rule::Between(min, max) => {
            let number: f64 = text.trim().parse().unwrap_or(0.0);
            #[expect(clippy::cast_precision_loss, reason = "the bounds are small")]
            let (floor, ceiling) = (*min as f64, *max as f64);
            if number > ceiling {
                Some((
                    "Between::TOO_BIG".to_owned(),
                    format!("{name} must be less than or equal to {max}"),
                ))
            } else {
                unless(number >= floor, "Between::TOO_SMALL", || {
                    format!("{name} must be greater than or equal to {min}")
                })
            }
        }
        Rule::Callback(_) | Rule::Thrown(..) | Rule::IsString => None,
    })
}

/// One rule over a present, non-empty `value`: its failure, if any, and
/// whether the chain ends.
fn check(
    rule: &Rule,
    name: &str,
    value: &Value,
) -> Result<(Option<(String, String)>, bool), Unreadable> {
    Ok(match rule {
        Rule::Callback(passed) => (
            unless(*passed, "Callback::INVALID_VALUE", || {
                format!("{name} is invalid")
            }),
            false,
        ),
        Rule::Thrown(passed, reason, message) => {
            (unless(*passed, reason, || message.clone()), false)
        }
        Rule::IsString => {
            let failure = unless(value.is_string(), "IsString::NOT_A_STRING", || {
                format!("{name} must be a string")
            });
            let stop = failure.is_some();
            (failure, stop)
        }
        _ => (check_text(rule, name, value)?, false),
    })
}

/// Run `chains` over `fields` as Particle does, answering its messages:
/// `{key: {"Rule::REASON": message}}`, empty when valid. `Err` when a
/// value cannot be read as text (an array or object) by a rule that reads
/// it, which OpenEMR answers with an internal error.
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
        match fields.get(chain.key) {
            None if chain.required => {
                failures.insert(
                    "Required::NON_EXISTENT_KEY".to_owned(),
                    json!(format!(
                        "{} must be provided, but does not exist",
                        chain.key
                    )),
                );
            }
            None => {}
            Some(value) => {
                let empty = matches!(value, Value::Null)
                    || value.as_str().is_some_and(str::is_empty)
                    || value.as_array().is_some_and(Vec::is_empty);
                if empty {
                    if !chain.allow_empty {
                        failures.insert(
                            "NotEmpty::EMPTY_VALUE".to_owned(),
                            json!(format!("{name} must not be empty")),
                        );
                    }
                } else {
                    for rule in &chain.rules {
                        let (failure, stop) = check(rule, &name, value)?;
                        if let Some((reason, message)) = failure {
                            failures.insert(reason, json!(message));
                        }
                        if stop {
                            break;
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
mod pattern_tests {
    use super::{Chain, Pattern, Rule, validate};
    use serde_json::json;

    #[test]
    fn patterns_match_as_preg_match_does() {
        assert!(Pattern::PositiveInteger.matches("9801"));
        assert!(Pattern::PositiveInteger.matches("12\n"));
        assert!(!Pattern::PositiveInteger.matches("0"));
        assert!(!Pattern::PositiveInteger.matches(""));
        assert!(Pattern::UpToFourDigits.matches("0207"));
        assert!(!Pattern::UpToFourDigits.matches("12345"));
        assert!(Pattern::LotNumber.matches("L-1 a/b_c.d"));
        assert!(!Pattern::LotNumber.matches("L#1"));
    }

    #[test]
    fn between_names_the_end_passed() {
        let chains = vec![Chain::optional(
            "amount_administered",
            vec![Rule::Numeric, Rule::Between(0, 50)],
        )];
        let big = validate(
            &chains,
            json!({"amount_administered": 60})
                .as_object()
                .expect("object"),
        );
        assert_eq!(
            serde_json::Value::Object(big.expect("readable")),
            json!({"amount_administered": {"Between::TOO_BIG": "amount administered must be less than or equal to 50"}})
        );
        let small = validate(
            &chains,
            json!({"amount_administered": "-1"})
                .as_object()
                .expect("object"),
        );
        assert_eq!(
            serde_json::Value::Object(small.expect("readable")),
            json!({"amount_administered": {"Between::TOO_SMALL": "amount administered must be greater than or equal to 0"}})
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn date_times_are_read_as_php_reads_y_m_d_h_i_s() {
        use super::is_ymd_his;
        assert!(is_ymd_his("2020-02-29 23:59:59"));
        assert!(!is_ymd_his("2021-02-29 00:00:00"));
        assert!(!is_ymd_his("2020-01-01"));
        assert!(!is_ymd_his("2020-01-01 24:00:00"));
        assert!(!is_ymd_his("2020-01-01 1:00:00"));
    }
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
    fn dates_are_real_and_written_in_full() {
        assert!(is_ymd("1980-02-03"));
        assert!(is_ymd("2024-02-29"));
        for no in [
            "1980-2-3",
            "2021-02-30",
            "2023-02-29",
            "1980-13-01",
            "0000-01-01",
            "19800203",
            "1980-02-03 ",
        ] {
            assert!(!is_ymd(no), "{no}");
        }
        assert!(is_email_unicode("jörg@example.org"));
        assert!(!is_email("jörg@example.org"));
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
