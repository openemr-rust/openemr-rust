//! Client assertions (`private_key_jwt`, RFC 7523; `AC4.115`–`AC4.118`),
//! checked as OpenEMR's `JWTClientAuthenticationService` does over
//! lcobucci/jwt. Pure: the caller fetches the key set and keeps the
//! replay history.

use base64::Engine as _;
use base64::engine::general_purpose::GeneralPurpose;
use base64::engine::{DecodePaddingMode, GeneralPurposeConfig};
use openemr_auth::oauth_keys::Verifier;
use serde_json::{Map, Value};

/// The leeway of the time checks (`MAX_CLOCK_DRIFT_MINUTES`).
pub const DRIFT_SECONDS: f64 = 60.0;
/// How far ahead `exp` may be (`MAX_JWT_EXPIRATION_HOURS`).
pub const MAX_LIFETIME_SECONDS: f64 = 24.0 * 3600.0;
/// How old `iat` may be.
pub const MAX_AGE_SECONDS: f64 = 300.0;

const URL_SAFE_ANY_PAD: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::URL_SAFE,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// A parsed, unverified assertion.
#[derive(Debug, Clone)]
pub struct Assertion {
    header: Map<String, Value>,
    claims: Map<String, Value>,
    input: String,
    signature: Vec<u8>,
}

/// A refusal of an assertion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejection {
    /// league's `invalidClient` (401): unparsable, or no usable key.
    Client,
    /// `invalid_request` naming `client_assertion`, with this hint.
    Request(&'static str),
    /// A failed constraint: `invalid_client`, status 400.
    Failed,
}

/// A JSON object with no empty name (`guardAgainstEmptyStringKeys`).
fn object(part: &str) -> Option<Map<String, Value>> {
    match serde_json::from_slice(&URL_SAFE_ANY_PAD.decode(part).ok()?).ok()? {
        Value::Object(map) if !map.contains_key("") => Some(map),
        _ => None,
    }
}

/// A date claim as lcobucci reads it (`convertDate`): a number, or a
/// string PHP's `is_numeric` takes (its own whitespace around it), and
/// finite, so `"NaN"` and `"inf"`, which Rust would parse, are refused.
fn date(value: &Value) -> Option<f64> {
    let seconds = match value {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s
            .trim_matches([' ', '\t', '\n', '\r', '\u{b}', '\u{c}'])
            .parse::<f64>()
            .ok()?,
        _ => return None,
    };
    seconds.is_finite().then_some(seconds)
}

/// Parse `jwt` (`Parser::parse`): three parts, a JSON object header
/// without `enc`, a JSON object of claims whose dates are numbers.
#[must_use]
pub fn parse(jwt: &str) -> Option<Assertion> {
    let parts: Vec<&str> = jwt.split('.').collect();
    let [header, claims, signature] = parts.as_slice() else {
        return None;
    };
    let header_map = object(header)?;
    if header_map.contains_key("enc") {
        return None;
    }
    let claims_map = object(claims)?;
    for name in ["iat", "nbf", "exp"] {
        if let Some(value) = claims_map.get(name) {
            date(value)?;
        }
    }
    Some(Assertion {
        header: header_map,
        claims: claims_map,
        input: format!("{header}.{claims}"),
        signature: URL_SAFE_ANY_PAD.decode(signature).ok()?,
    })
}

impl Assertion {
    /// `sub`, when a non-empty string: the client it names.
    #[must_use]
    pub fn subject(&self) -> Option<&str> {
        self.claims
            .get("sub")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
    }

    fn text(&self, name: &str) -> Option<&str> {
        self.claims.get(name).and_then(Value::as_str)
    }

    fn time(&self, name: &str) -> Option<f64> {
        self.claims.get(name).and_then(date)
    }

    /// `performAdditionalValidations`.
    fn additional(&self, client_id: &str, now: f64) -> Result<(), Rejection> {
        if self.text("sub") != Some(client_id) {
            return Err(Rejection::Request("Invalid subject claim"));
        }
        if self.text("iss") != Some(client_id) {
            return Err(Rejection::Request("Invalid issuer claim"));
        }
        if self
            .time("exp")
            .is_some_and(|exp| exp > now + MAX_LIFETIME_SECONDS)
        {
            return Err(Rejection::Request(
                "Token expiration exceeds maximum allowed time",
            ));
        }
        if self
            .time("iat")
            .is_some_and(|iat| iat < now - MAX_AGE_SECONDS)
        {
            return Err(Rejection::Request("Token issued too far in the past"));
        }
        if !self.claims.contains_key("jti") {
            return Err(Rejection::Request("Missing jti claim"));
        }
        Ok(())
    }

    /// The checks that need no key: of the claims, for `client_id` and the
    /// token URL `audience`, at `now` (`AC4.117`).
    ///
    /// # Errors
    ///
    /// The [`Rejection`].
    pub fn claims_hold(&self, client_id: &str, audience: &str, now: f64) -> Result<(), Rejection> {
        self.additional(client_id, now)?;
        if self.valid_at(now) && self.audience_has(audience) {
            Ok(())
        } else {
            Err(Rejection::Failed)
        }
    }

    /// Whether the key set `text` has the RSA key the header names; false
    /// when it names none.
    #[must_use]
    pub fn names_a_key_of(&self, text: &str) -> bool {
        let Some(kid) = self.header.get("kid").and_then(Value::as_str) else {
            return false;
        };
        key_set(text).is_ok_and(|keys| {
            keys.iter().any(|key| {
                key.get("kty").and_then(Value::as_str) == Some("RSA")
                    && key.get("kid").and_then(Value::as_str) == Some(kid)
            })
        })
    }

    fn audience_has(&self, url: &str) -> bool {
        match self.claims.get("aud") {
            Some(Value::String(aud)) => aud == url,
            Some(Value::Array(auds)) => auds.iter().any(|a| a.as_str() == Some(url)),
            _ => false,
        }
    }

    /// `PermissiveValidAt` with a minute's leeway for `iat` and `nbf`;
    /// `exp` is required, and has none.
    fn valid_at(&self, now: f64) -> bool {
        let issued = self
            .time("iat")
            .is_none_or(|iat| iat <= now + DRIFT_SECONDS);
        let usable = self
            .time("nbf")
            .is_none_or(|nbf| nbf <= now + DRIFT_SECONDS);
        let unexpired = self.time("exp").is_some_and(|exp| now < exp);
        issued && usable && unexpired
    }
}

/// Most keys a key set may hold: each one costs work to read.
const MAX_KEYS: usize = 50;

/// The RSA keys of a key set (`JsonWebKeySet`).
///
/// # Errors
///
/// [`Rejection::Client`] when it is not JSON with a `keys` array of at
/// most 50.
pub fn key_set(text: &str) -> Result<Vec<Map<String, Value>>, Rejection> {
    let value: Value = serde_json::from_str(text).map_err(|_| Rejection::Client)?;
    let keys = value
        .get("keys")
        .and_then(Value::as_array)
        .filter(|keys| keys.len() <= MAX_KEYS)
        .ok_or(Rejection::Client)?;
    Ok(keys.iter().filter_map(|k| k.as_object().cloned()).collect())
}

/// A member of `key`, decoded, without leading zeros.
fn number(key: &Map<String, Value>, name: &str) -> Option<Vec<u8>> {
    let mut bytes = URL_SAFE_ANY_PAD.decode(key.get(name)?.as_str()?).ok()?;
    let zeros = bytes.iter().take_while(|b| **b == 0).count();
    bytes.drain(..zeros);
    Some(bytes)
}

/// Whether an assertion may be signed with `key`: an RSA key of 2048 to
/// 8192 bits, not set aside for another algorithm or use (later OpenEMR's
/// `JsonWebKeySet`).
fn signs(key: &Map<String, Value>) -> bool {
    let is = |name: &str, wanted: &str| {
        key.get(name)
            .is_none_or(|value| value.as_str() == Some(wanted))
    };
    let verifies = key.get("key_ops").is_none_or(|ops| {
        ops.as_array()
            .is_some_and(|ops| ops.iter().any(|op| op == "verify"))
    });
    key.get("kty").and_then(Value::as_str) == Some("RSA")
        && is("alg", "RS384")
        && is("use", "sig")
        && verifies
        && number(key, "n").is_some_and(|n| (256..=1024).contains(&n.len()))
        && number(key, "e").is_some_and(|e| (1..=32).contains(&e.len()))
}

/// The key that checks an assertion: the one whose `kid` is the header's,
/// else, for a header without one, the only key that could.
fn key_for(keys: &[Map<String, Value>], kid: Option<&Value>) -> Result<Verifier, Rejection> {
    let mut usable = keys.iter().filter(|k| signs(k));
    let key = match kid {
        None => usable.next().filter(|_| usable.next().is_none()),
        Some(Value::String(kid)) if !kid.is_empty() => {
            usable.find(|k| k.get("kid").and_then(Value::as_str) == Some(kid))
        }
        Some(_) => None,
    }
    .ok_or(Rejection::Client)?;
    let part = |name: &str| number(key, name).ok_or(Rejection::Client);
    Verifier::from_components(&part("n")?, &part("e")?).map_err(|_| Rejection::Client)
}

/// What an accepted assertion records (`AC4.118`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    /// `jti`.
    pub jti: String,
    /// `exp`, seconds since the epoch.
    pub exp: i64,
}

/// Check `assertion` from `client_id` against its key set, for the
/// token URL `audience`, at `now` (`AC4.117`). The replay check is the
/// caller's.
///
/// # Errors
///
/// The [`Rejection`].
pub fn check(
    assertion: &Assertion,
    client_id: &str,
    audience: &str,
    keys: &[Map<String, Value>],
    now: f64,
) -> Result<Accepted, Rejection> {
    assertion.claims_hold(client_id, audience, now)?;
    // The algorithm first: another one is a failed check, whatever the keys.
    if assertion.header.get("alg").and_then(Value::as_str) != Some("RS384") {
        return Err(Rejection::Failed);
    }
    let verifier = key_for(keys, assertion.header.get("kid"))?;
    let signed = verifier.verify_rs384(assertion.input.as_bytes(), &assertion.signature);
    let jti = assertion.text("jti").filter(|j| !j.is_empty());
    let exp = assertion.time("exp");
    if !signed {
        return Err(Rejection::Failed);
    }
    let (Some(jti), Some(exp)) = (jti, exp) else {
        return Err(Rejection::Failed);
    };
    #[allow(clippy::cast_possible_truncation, reason = "a time in seconds")]
    let exp = exp.floor() as i64;
    Ok(Accepted {
        jti: jti.to_owned(),
        exp,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(value: &Value) -> String {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_string())
    }

    fn jwt(claims: &Value) -> String {
        format!(
            "{}.{}.c2ln",
            part(&serde_json::json!({"alg": "RS384"})),
            part(claims)
        )
    }

    #[test]
    fn dates_and_names_lcobucci_refuses_are_malformed() {
        for date in [
            "NaN",
            "nan",
            "inf",
            "-Infinity",
            "1e400",
            "",
            " ",
            "\u{a0}5",
        ] {
            assert!(
                parse(&jwt(&serde_json::json!({"exp": date}))).is_none(),
                "{date:?}"
            );
        }
        for date in [" 1700000000", "1700000000\n", "+5", ".5", "5.", "1e9"] {
            assert!(
                parse(&jwt(&serde_json::json!({"exp": date}))).is_some(),
                "{date:?}"
            );
        }
        assert!(parse(&jwt(&serde_json::json!({"": "x"}))).is_none());
        assert!(
            parse(&format!(
                "{}.{}.",
                part(&serde_json::json!({"alg": "RS384", "": 1})),
                part(&serde_json::json!({}))
            ))
            .is_none()
        );
    }

    #[test]
    fn assertions_parse_as_lcobucci_reads_them() {
        assert!(parse("a.b").is_none());
        assert!(parse(&jwt(&serde_json::json!({"exp": "soon"}))).is_none());
        assert!(
            parse(&format!(
                "{}.{}.",
                part(&serde_json::json!({"enc": "x"})),
                part(&serde_json::json!({}))
            ))
            .is_none()
        );
        let parsed =
            parse(&jwt(&serde_json::json!({"sub": "c1", "exp": "1700000000"}))).expect("parsed");
        assert_eq!(parsed.subject(), Some("c1"));
        assert!(
            parse(&jwt(&serde_json::json!({"sub": ""})))
                .expect("parsed")
                .subject()
                .is_none()
        );
    }

    #[test]
    fn the_claims_are_checked_before_the_key() {
        let now = 1_700_000_000.0;
        let refused = |claims: Value| {
            check(
                &parse(&jwt(&claims)).expect("parsed"),
                "c1",
                "https://t",
                &[],
                now,
            )
        };
        assert_eq!(
            refused(serde_json::json!({"sub": "c2", "iss": "c1"})),
            Err(Rejection::Request("Invalid subject claim"))
        );
        assert_eq!(
            refused(serde_json::json!({"sub": "c1"})),
            Err(Rejection::Request("Invalid issuer claim"))
        );
        assert_eq!(
            refused(serde_json::json!({"sub": "c1", "iss": "c1", "exp": now + 90_000.0})),
            Err(Rejection::Request(
                "Token expiration exceeds maximum allowed time"
            ))
        );
        assert_eq!(
            refused(serde_json::json!({"sub": "c1", "iss": "c1", "iat": now - 301.0})),
            Err(Rejection::Request("Token issued too far in the past"))
        );
        assert_eq!(
            refused(serde_json::json!({"sub": "c1", "iss": "c1"})),
            Err(Rejection::Request("Missing jti claim"))
        );
        assert_eq!(
            refused(serde_json::json!({"sub": "c1", "iss": "c1", "jti": "j", "aud": "https://t"})),
            Err(Rejection::Failed),
            "no exp"
        );
        assert_eq!(
            refused(
                serde_json::json!({"sub": "c1", "iss": "c1", "jti": "j", "exp": now + 60.0, "aud": "https://u"})
            ),
            Err(Rejection::Failed),
            "another audience"
        );
        assert_eq!(
            refused(
                serde_json::json!({"sub": "c1", "iss": "c1", "jti": "j", "exp": now + 60.0, "aud": "https://t"})
            ),
            Err(Rejection::Client),
            "no key"
        );
    }

    #[test]
    fn an_assertion_is_expired_from_its_exp_and_early_by_a_minute() {
        // AC4.117: with no key, one whose claims hold is refused for the key.
        let now = 1_700_000_000.0;
        let told = |exp: f64, nbf: f64| {
            let claims = serde_json::json!(
                {"sub": "c1", "iss": "c1", "jti": "j", "aud": "https://t", "exp": exp, "nbf": nbf}
            );
            check(
                &parse(&jwt(&claims)).expect("parsed"),
                "c1",
                "https://t",
                &[],
                now,
            )
        };
        assert_eq!(told(now + 1.0, now + 60.0), Err(Rejection::Client));
        assert_eq!(told(now, now), Err(Rejection::Failed), "expired");
        assert_eq!(
            told(now + 90.0, now + 61.0),
            Err(Rejection::Failed),
            "early"
        );
    }

    #[test]
    fn the_key_is_the_one_named_and_fit_to_sign() {
        // AC4.117
        let modulus = |bytes: usize| URL_SAFE_ANY_PAD.encode(vec![0xff_u8; bytes]);
        let key = |kid: &str, member: &str, value: Value| {
            let mut key = serde_json::json!(
                {"kty": "RSA", "kid": kid, "n": modulus(256), "e": "AQAB"}
            );
            if !member.is_empty() {
                key[member] = value;
            }
            key.as_object().cloned().expect("object")
        };
        let found =
            |keys: &[Map<String, Value>], kid: Option<Value>| key_for(keys, kid.as_ref()).is_ok();
        let named = || Some(Value::from("a"));
        let plain = key("a", "", Value::Null);
        let second = key("b", "use", "sig".into());
        assert!(found(std::slice::from_ref(&plain), None));
        assert!(found(&[plain.clone(), second.clone()], named()));
        assert!(!found(&[plain.clone(), second.clone()], None), "which?");
        for kid in [Value::from(""), Value::from(1), Value::from("c")] {
            assert!(
                !found(std::slice::from_ref(&plain), Some(kid.clone())),
                "{kid}"
            );
        }
        for (member, value) in [
            ("alg", Value::from("RS256")),
            ("use", "enc".into()),
            ("key_ops", serde_json::json!(["encrypt"])),
            ("key_ops", "verify".into()),
            ("n", modulus(255).into()),
            ("n", modulus(1025).into()),
            ("e", modulus(33).into()),
            ("kty", "EC".into()),
        ] {
            let unfit = key("a", member, value.clone());
            assert!(!found(&[unfit], named()), "{member}: {value}");
        }
        for (member, value) in [
            ("alg", Value::from("RS384")),
            ("key_ops", serde_json::json!(["sign", "verify"])),
        ] {
            assert!(found(&[key("a", member, value)], named()), "{member}");
        }
        // One unfit for signing does not make the other ambiguous.
        assert!(found(&[plain, key("b", "use", "enc".into())], None));
    }

    #[test]
    fn key_sets_must_hold_a_keys_array() {
        assert_eq!(key_set("[]"), Err(Rejection::Client));
        assert_eq!(
            key_set("{\"keys\": [{\"kty\": \"RSA\"}, 1]}").map(|k| k.len()),
            Ok(1)
        );
        let many = |n: usize| serde_json::json!({"keys": vec![serde_json::json!({}); n]});
        assert_eq!(key_set(&many(50).to_string()).map(|k| k.len()), Ok(50));
        assert_eq!(key_set(&many(51).to_string()), Err(Rejection::Client));
    }
}

/// Properties over random input (the `tasks.md` "Fuzzing" item): an
/// assertion comes from anyone who calls the token endpoint.
#[cfg(test)]
mod properties {
    use super::{key_set, parse};
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use proptest::prelude::*;
    use serde_json::json;

    fn date() -> impl Strategy<Value = serde_json::Value> {
        prop_oneof![
            any::<i64>().prop_map(|n| json!(n)),
            any::<f64>()
                .prop_filter("JSON has finite numbers only", |f| f.is_finite())
                .prop_map(|f| json!(f)),
            "[ \\t+-]?([0-9]{0,12}(\\.[0-9]{0,6})?(e[0-9]{1,3})?|nan|inf|infinity|NaN)[ \\n]?"
                .prop_map(|s| json!(s)),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn any_assertion_is_read_without_a_panic(jwt in ".{0,64}|[A-Za-z0-9_=-]{0,40}\\.[A-Za-z0-9_=-]{0,40}\\.[A-Za-z0-9_=-]{0,40}") {
            if let Some(parsed) = parse(&jwt) {
                let _ = parsed.subject();
            }
        }

        #[test]
        fn a_parsed_date_is_finite(exp in date(), iat in date()) {
            let part = |v: serde_json::Value| URL_SAFE_NO_PAD.encode(v.to_string());
            let jwt = format!("{}.{}.", part(json!({"alg": "RS384"})), part(json!({"exp": exp, "iat": iat})));
            if let Some(parsed) = parse(&jwt) {
                for name in ["exp", "iat"] {
                    prop_assert!(parsed.time(name).is_some_and(f64::is_finite));
                }
            }
        }

        #[test]
        fn any_key_set_is_read_without_a_panic(text in ".{0,64}|\\{\"keys\":\\[(\\{\"kty\":\"RSA\",\"n\":\"[A-Za-z0-9_-]{0,12}\",\"e\":\"AQAB\"\\},?){0,3}\\]\\}") {
            let _ = key_set(&text);
        }
    }
}
