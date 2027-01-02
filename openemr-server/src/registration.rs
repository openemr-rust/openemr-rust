//! Dynamic client registration's checks (`AC4.81`–`AC4.88`), in
//! OpenEMR's order (`AuthorizationController::clientRegistration`), with
//! no I/O: the `jwks_uri` address check (`AC4.85`) is given as its
//! answer.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use openemr_core::scope::{Groups, list_has_context};
use serde_json::{Map, Value};

/// A refusal: an RFC 6749 error object (`AC4.180`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// `error`.
    pub code: &'static str,
    /// `error_description`.
    pub message: String,
    /// `hint`, when league gives one.
    pub hint: Option<String>,
}

impl Refusal {
    fn metadata(message: impl Into<String>) -> Self {
        Self {
            code: "invalid_client_metadata",
            message: message.into(),
            hint: None,
        }
    }

    fn redirect(message: &str) -> Self {
        Self {
            code: "invalid_redirect_uri",
            message: message.to_owned(),
            hint: None,
        }
    }

    /// league's `invalidScope`.
    #[must_use]
    pub fn invalid_scope(scope: &str) -> Self {
        Self {
            code: "invalid_scope",
            message: "The requested scope is invalid, unknown, or malformed".to_owned(),
            // League's `invalidScope`: an empty scope has its own hint.
            hint: Some(if scope.is_empty() {
                "Specify a scope in the request or set a default scope".to_owned()
            } else {
                format!("Check the `{}` scope", html_escape(scope))
            }),
        }
    }
}

/// PHP's `htmlspecialchars($s, ENT_QUOTES, 'UTF-8', false)`: the five
/// characters escaped, an existing entity left as it is.
#[must_use]
pub fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        match c {
            '&' if is_entity(&text[i..]) => out.push('&'),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#039;"),
            c => out.push(c),
        }
    }
    out
}

/// Whether `text` starts with an entity: `&name;`, `&#digits;` or
/// `&#xhex;`.
fn is_entity(text: &str) -> bool {
    let Some(end) = text.find(';') else {
        return false;
    };
    let body = &text[1..end];
    if let Some(hex) = body.strip_prefix("#x").or_else(|| body.strip_prefix("#X")) {
        !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit())
    } else if let Some(digits) = body.strip_prefix('#') {
        !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
    } else {
        body.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && body.chars().all(|c| c.is_ascii_alphanumeric())
    }
}

/// The metadata read, in OpenEMR's order (`AC4.84`), with the values each
/// may take when limited.
pub const KEYS: [(&str, &[&str]); 22] = [
    ("contacts", &[]),
    ("application_type", &[]),
    ("client_name", &[]),
    ("logo_uri", &[]),
    ("redirect_uris", &[]),
    ("post_logout_redirect_uris", &[]),
    (
        "token_endpoint_auth_method",
        &[
            "client_secret_basic",
            "client_secret_post",
            "private_key_jwt",
        ],
    ),
    ("policy_uri", &[]),
    ("tos_uri", &[]),
    ("jwks_uri", &[]),
    ("jwks", &[]),
    ("sector_identifier_uri", &[]),
    ("subject_type", &["pairwise", "public"]),
    ("default_max_age", &[]),
    ("require_auth_time", &[]),
    ("default_acr_values", &[]),
    ("initiate_login_uri", &[]),
    ("request_uris", &[]),
    ("response_types", &[]),
    ("scope", &[]),
    ("dsi_type", &["none", "evidence", "predictive"]),
    ("dsi_source_attributes", &[]),
];

/// The longest `client_name`, the column's length.
const MAX_CLIENT_NAME: usize = 80;

/// The metadata OpenEMR stores `|`-joined and answers as arrays.
pub const LIST_KEYS: [&str; 6] = [
    "contacts",
    "redirect_uris",
    "request_uris",
    "post_logout_redirect_uris",
    "response_types",
    "default_acr_values",
];

/// A registration that passed every check.
#[derive(Debug, Clone, PartialEq)]
pub struct Registration {
    /// `application_type` is `private` (`AC4.82`).
    pub confidential: bool,
    /// `scope`, as sent.
    pub scope: String,
    /// The grants (`AC4.86`).
    pub grant_types: Vec<String>,
    /// Each metadata value read, by name: the lists `|`-joined, `jwks`
    /// as JSON text, `dsi_source_attributes` as sent, the rest as sent.
    pub metadata: Map<String, Value>,
}

impl Registration {
    /// A metadata value as text, as OpenEMR stores it.
    #[must_use]
    pub fn text(&self, key: &str) -> Option<String> {
        self.metadata.get(key).and_then(php_string)
    }
}

/// PHP's string of a scalar: `true` "1", `false` "", a number in decimal.
fn php_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Bool(true) => Some("1".to_owned()),
        Value::Bool(false) => Some(String::new()),
        Value::Number(n) => Some(n.to_string()),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

/// Check a registration request (`AC4.81`–`AC4.88`). `known` is the
/// server's scopes, grouped (`AC4.158`); `jwks_uri_reason` answers why a
/// `jwks_uri` is not acceptable, or `None` (`AC4.85`).
///
/// # Errors
///
/// The first [`Refusal`], in OpenEMR's order.
pub fn check(
    content_type: Option<&str>,
    body: &[u8],
    known: &Groups,
    jwks_uri_reason: &dyn Fn(&str) -> Option<String>,
) -> Result<Registration, Refusal> {
    if !content_type.is_some_and(|t| t.starts_with("application/json")) {
        return Err(Refusal::metadata("Unexpected content type"));
    }
    let data: Map<String, Value> = match serde_json::from_slice::<Value>(body) {
        // Symfony's `getPayload` is always truthy, so an empty body, `{}`
        // and any list go on with no members (golden `registration-empty*`).
        Ok(Value::Object(map)) => map,
        Ok(Value::Array(_)) => Map::new(),
        Err(_) if body.iter().all(u8::is_ascii_whitespace) => Map::new(),
        Ok(_) => return Err(Refusal::metadata("Invalid JSON")),
        Err(_) => return Err(Refusal::metadata("No JSON body")),
    };
    let scope = match data.get("scope") {
        None => String::new(),
        Some(value) => {
            php_string(value).ok_or_else(|| Refusal::metadata("scope must be a string"))?
        }
    };
    let confidential = data.get("application_type").and_then(Value::as_str) == Some("private");
    let system = list_has_context(&scope, "system");
    let has_jwks = data.contains_key("jwks") || data.contains_key("jwks_uri");
    if confidential {
        if system && !has_jwks {
            return Err(Refusal::metadata("jwks is invalid"));
        }
    } else if system || list_has_context(&scope, "user") {
        return Err(Refusal::metadata(
            "system and user scopes are only allowed for confidential clients",
        ));
    }
    for one in scope.split(' ') {
        let granted = openemr_core::scope::Scope::parse(one).is_ok_and(|s| known.grants(&s));
        if !granted {
            return Err(Refusal::invalid_scope(one));
        }
    }

    let mut metadata = Map::new();
    for (key, supported) in KEYS {
        let Some(value) = data.get(key) else {
            continue;
        };
        let stored = if LIST_KEYS.contains(&key) {
            let items = value
                .as_array()
                .ok_or_else(|| Refusal::metadata(format!("{key} must be an array")))?;
            let texts: Option<Vec<String>> = items.iter().map(php_string).collect();
            let texts =
                texts.ok_or_else(|| Refusal::metadata(format!("{key} must be an array")))?;
            Value::String(texts.join("|"))
        } else if key == "dsi_source_attributes" {
            if !value.is_array() && !value.is_object() {
                return Err(Refusal::metadata(format!("{key} must be an array")));
            }
            value.clone()
        } else if key == "jwks" {
            Value::String(check_jwks(value)?)
        } else if key == "jwks_uri" {
            let uri = value
                .as_str()
                .ok_or_else(|| Refusal::metadata("jwks_uri must be a string"))?;
            if jwks_uri_reason(uri).is_some() {
                return Err(Refusal::metadata("jwks_uri is not an acceptable URL"));
            }
            value.clone()
        } else {
            if php_string(value).is_none() && !value.is_null() {
                return Err(Refusal::metadata(format!("{key} must be a scalar")));
            }
            value.clone()
        };
        if !supported.is_empty() {
            let text = php_string(&stored).unwrap_or_default();
            if !supported.contains(&text.as_str()) {
                return Err(Refusal::metadata(format!(
                    "Unsupported {key} value : {text}"
                )));
            }
        }
        metadata.insert(key.to_owned(), stored);
    }

    let grant_types = grant_types(data.get("grant_types"), confidential, system, has_jwks)?;

    let redirects = data
        .get("redirect_uris")
        .ok_or_else(|| Refusal::redirect("redirect_uris is invalid"))?;
    check_uris(redirects, Refusal::redirect)?;
    if let Some(logout) = data.get("post_logout_redirect_uris") {
        check_uris(logout, |m| Refusal::metadata(m))?;
    }
    // Last, being this server's own check.
    check_client_name(metadata.get("client_name"))?;

    Ok(Registration {
        confidential,
        scope,
        grant_types,
        metadata,
    })
}

/// `client_name`: given, and what its column holds (`AC4.188`).
fn check_client_name(value: Option<&Value>) -> Result<(), Refusal> {
    let name = value.and_then(php_string).unwrap_or_default();
    if name.trim().is_empty() {
        return Err(Refusal::metadata("client_name must be a non-empty string"));
    }
    if name.chars().count() > MAX_CLIENT_NAME {
        return Err(Refusal::metadata(
            "client_name must be at most 80 characters",
        ));
    }
    Ok(())
}

/// `jwks`: an object, or a JSON string of one, with a `keys` list of
/// objects each with a non-empty string `kty` (`AC4.85`). Its JSON text.
fn check_jwks(value: &Value) -> Result<String, Refusal> {
    let parsed;
    let jwks = match value {
        Value::String(text) => {
            parsed = serde_json::from_str::<Value>(text)
                .map_err(|_| Refusal::metadata("No JSON body"))?;
            &parsed
        }
        other => other,
    };
    let keys = jwks
        .as_object()
        .filter(|o| !o.is_empty())
        .and_then(|o| o.get("keys"))
        .and_then(Value::as_array)
        .ok_or_else(|| Refusal::metadata("jwks must be a JSON object containing a keys array"))?;
    // A set that can never check an assertion.
    if keys.is_empty() {
        return Err(Refusal::metadata("jwks must contain at least one key"));
    }
    for key in keys {
        let ok = key
            .as_object()
            .filter(|o| !o.is_empty())
            .and_then(|o| o.get("kty"))
            .and_then(Value::as_str)
            .is_some_and(|kty| !kty.is_empty());
        if !ok {
            return Err(Refusal::metadata("jwks contains an invalid JSON Web Key"));
        }
    }
    Ok(jwks.to_string())
}

/// The grants supported (`ClientGrantTypePolicy::SUPPORTED`).
const SUPPORTED_GRANTS: [&str; 4] = [
    "authorization_code",
    "refresh_token",
    "client_credentials",
    "password",
];

/// `ClientGrantTypePolicy::resolveRegistrationGrantTypes` (`AC4.86`).
fn grant_types(
    requested: Option<&Value>,
    confidential: bool,
    system: bool,
    has_jwks: bool,
) -> Result<Vec<String>, Refusal> {
    let backend = confidential && system && has_jwks;
    let Some(requested) = requested.filter(|v| !v.is_null()) else {
        let mut grants = vec!["authorization_code".to_owned()];
        if backend {
            grants.push("client_credentials".to_owned());
        }
        return Ok(grants);
    };
    let list = requested
        .as_array()
        .filter(|l| !l.is_empty())
        .ok_or_else(|| Refusal::metadata("grant_types must be a non-empty array"))?;
    let mut grants: Vec<String> = Vec::new();
    for grant in list {
        let grant = grant
            .as_str()
            .filter(|g| SUPPORTED_GRANTS.contains(g))
            .ok_or_else(|| Refusal::metadata("Unsupported grant_types value"))?;
        if !grants.iter().any(|g| g == grant) {
            grants.push(grant.to_owned());
        }
    }
    if grants == ["refresh_token"] {
        return Err(Refusal::metadata(
            "refresh_token requires a grant that issues refresh tokens",
        ));
    }
    if grants.iter().any(|g| g == "client_credentials") && !backend {
        return Err(Refusal::metadata(
            "client_credentials requires a confidential client with jwks or jwks_uri and system scopes",
        ));
    }
    grants.retain(|g| g != "password");
    if grants.iter().all(|g| g == "refresh_token") {
        return Ok(vec!["authorization_code".to_owned()]);
    }
    Ok(grants)
}

/// A redirect URI list (`AC4.87`), refused through `refuse`.
fn check_uris(value: &Value, refuse: impl Fn(&str) -> Refusal) -> Result<(), Refusal> {
    let list = value
        .as_array()
        .ok_or_else(|| refuse("redirect_uris is invalid"))?;
    if list.is_empty() {
        return Err(refuse("redirect_uris must be a non-empty array"));
    }
    for uri in list {
        let uri = uri
            .as_str()
            .filter(|u| !u.trim().is_empty())
            .ok_or_else(|| refuse("redirect_uri must be a non-empty string"))?;
        let Some((scheme, rest)) = split_scheme(uri) else {
            return Err(refuse("redirect_uri must be an absolute URL with a scheme"));
        };
        let scheme = scheme.to_ascii_lowercase();
        if scheme == "http" || scheme == "https" {
            if host(rest).is_none_or(str::is_empty) {
                return Err(refuse("web redirect_uri must have a non-empty host"));
            }
            if ambiguous(rest) {
                return Err(refuse(
                    "web redirect_uri must not contain user information or a backslash",
                ));
            }
        } else if !scheme.contains('.') {
            return Err(refuse(
                "redirect_uri scheme must be http, https, or a reverse-domain private-use scheme (RFC 8252 §7.1)",
            ));
        }
    }
    Ok(())
}

/// A URL's scheme (RFC 3986: a letter, then letters, digits, `+ - .`) and
/// what follows its `:`.
fn split_scheme(uri: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = uri.split_once(':')?;
    let mut chars = scheme.chars();
    let first = chars.next()?;
    (first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
    .then_some((scheme, rest))
}

/// Whether the part after the scheme's `:` has user information or a
/// backslash, which URI parsers read as different hosts (`AC4.87`).
fn ambiguous(rest: &str) -> bool {
    let after = rest.strip_prefix("//").unwrap_or(rest);
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    after[..end].contains('@') || rest.contains('\\')
}

/// The host of the part after the scheme's `:`, when it has an authority.
fn host(rest: &str) -> Option<&str> {
    let authority = rest.strip_prefix("//")?;
    let end = authority.find(['/', '?', '#']).unwrap_or(authority.len());
    let authority = &authority[..end];
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if let Some(v6) = host_port.strip_prefix('[') {
        return v6.find(']').map(|i| &host_port[..i + 2]);
    }
    Some(host_port.split(':').next().unwrap_or(""))
}

/// Why a `jwks_uri` is refused before its host is looked up
/// (`SsrfSafeUrlValidator`, https only), or the host to look up.
///
/// # Errors
///
/// The reason, in OpenEMR's words.
pub fn jwks_uri_host(url: &str) -> Result<String, &'static str> {
    let url = url.trim();
    if url.is_empty() {
        return Err("url is empty");
    }
    let Some((scheme, rest)) = split_scheme(url) else {
        return Err("url is missing a scheme");
    };
    if !scheme.eq_ignore_ascii_case("https") {
        return Err("url scheme is not on the allowlist");
    }
    let authority = rest.strip_prefix("//").unwrap_or("");
    let end = authority.find(['/', '?', '#']).unwrap_or(authority.len());
    if authority[..end].contains('@') {
        return Err("url contains userinfo which is not permitted");
    }
    let host = host(rest).unwrap_or("").to_ascii_lowercase();
    if host.is_empty() {
        return Err("url is missing a host");
    }
    let bare = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(&host)
        .to_owned();
    if [
        "metadata.google.internal",
        "metadata.goog",
        "metadata.azure.com",
        "metadata",
    ]
    .contains(&bare.as_str())
    {
        return Err("url host is a cloud metadata endpoint");
    }
    if bare == "localhost" || bare.ends_with(".localhost") {
        return Err("url host is a loopback address");
    }
    if let Ok(ip) = bare.parse::<IpAddr>()
        && let Some(reason) = unsafe_address(ip)
    {
        return Err(reason);
    }
    Ok(bare)
}

/// The IPv4 address `v6` is for: mapped (`::ffff:0:0/96`), or translated by
/// NAT64's well-known prefix (`64:ff9b::/96`).
fn embedded_v4(v6: Ipv6Addr) -> Option<Ipv4Addr> {
    v6.to_ipv4_mapped().or_else(|| {
        let o = v6.octets();
        (v6.segments()[0..6] == [0x0064, 0xff9b, 0, 0, 0, 0])
            .then(|| Ipv4Addr::new(o[12], o[13], o[14], o[15]))
    })
}

/// Shared, protocol-assignment, documentation and benchmarking space, none
/// of it reachable from anywhere.
fn special_v4(o: [u8; 4]) -> bool {
    matches!(
        o,
        [100, 64..=127, ..]
            | [192, 0, 0 | 2, _]
            | [198, 18 | 19, ..]
            | [198, 51, 100, _]
            | [203, 0, 113, _]
    )
}

/// Why an address may not be fetched (`classifyIp`), or `None`.
#[must_use]
pub fn unsafe_address(ip: IpAddr) -> Option<&'static str> {
    let ip = match ip {
        IpAddr::V6(v6) => embedded_v4(v6).map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 @ IpAddr::V4(_) => v4,
    };
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            if o == [169, 254, 169, 254] || o == [100, 100, 100, 200] {
                Some("url host is a cloud metadata endpoint")
            } else if o[0] == 127 || o[0] == 0 {
                Some("url host is a loopback address")
            } else if v4.is_link_local() {
                Some("url host is a link-local address")
            } else if v4.is_private() {
                Some("url host is a private-network address")
            } else if o[0] >= 240 || special_v4(o) {
                // PHP's FILTER_FLAG_NO_RES_RANGE and
                // FILTER_FLAG_GLOBAL_RANGE for IPv4 (the others are caught
                // above).
                Some("url host is a reserved address")
            } else {
                None
            }
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            if v6.is_loopback() || v6.is_unspecified() {
                Some("url host is a loopback address")
            } else if s[0] & 0xffc0 == 0xfe80 {
                Some("url host is a link-local address")
            } else if s[0] & 0xfe00 == 0xfc00 {
                Some("url host is a private-network address")
            } else if s[0] == 0x2001 && s[1] == 0x0db8
                || s[0..5] == [0, 0, 0, 0, 0] && s[5] == 0
                || s[0] == 0x0100 && s[1..4] == [0, 0, 0]
                || s[0] == 0x2001 && s[1] < 0x0200
                || s[0] == 0x2002
                // A NAT64 prefix whose operator says where the IPv4 sits.
                || s[0..3] == [0x0064, 0xff9b, 0x0001]
            {
                // FILTER_FLAG_NO_RES_RANGE for IPv6 (::/128, ::1, ::ffff:0:0/96
                // and fe80::/10 caught above): 2001:db8::/32, ::/96 (IPv4-
                // compatible), 100::/64, 2001::/23, 2002::/16.
                Some("url host is a reserved address")
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Groups {
        Groups::new(
            openemr_core::oauth::server_scopes(true)
                .iter()
                .map(String::as_str),
        )
    }

    fn run(body: &Value) -> Result<Registration, Refusal> {
        check(
            Some("application/json"),
            body.to_string().as_bytes(),
            &known(),
            &|uri| jwks_uri_host(uri).err().map(str::to_owned),
        )
    }

    fn message(body: &Value) -> String {
        run(body).expect_err("refused").message
    }

    /// `AC4.87`: a URI whose host parsers disagree on is refused.
    #[test]
    fn a_redirect_uri_names_one_host() {
        for uri in [
            "http://127.0.0.1:80@evil.example/cb",
            "https://app.example@evil.example/cb",
            "https://app.example\\@evil.example/cb",
        ] {
            assert_eq!(
                message(
                    &serde_json::json!({"client_name": "App", "scope": "openid", "redirect_uris": [uri]})
                ),
                "web redirect_uri must not contain user information or a backslash",
                "{uri}"
            );
        }
        let mail = serde_json::json!({"client_name": "App", "scope": "openid", "redirect_uris": ["https://app.example/cb?to=a@b.example"]});
        assert!(run(&mail).is_ok(), "an @ after the host is only text");
    }

    /// `AC4.188`.
    #[test]
    fn a_client_has_a_name_its_column_holds() {
        let named = |name: Value| serde_json::json!({"client_name": name, "scope": "openid", "redirect_uris": ["https://app.example/cb"]});
        for name in [Value::Null, "".into(), "  ".into()] {
            assert_eq!(
                message(&named(name)),
                "client_name must be a non-empty string"
            );
        }
        assert_eq!(
            message(
                &serde_json::json!({"scope": "openid", "redirect_uris": ["https://app.example/cb"]})
            ),
            "client_name must be a non-empty string"
        );
        assert_eq!(
            message(&named("n".repeat(81).into())),
            "client_name must be at most 80 characters"
        );
        assert!(run(&named("\u{e9}".repeat(80).into())).is_ok());
    }

    #[test]
    fn a_patient_app_registers() {
        let reg = run(&serde_json::json!({
            "client_name": "App",
            "redirect_uris": ["https://app.example/cb", "com.example.app:/cb"],
            "scope": "openid launch/patient patient/Observation.rs",
            "contacts": ["a@example.com", "b@example.com"],
            "token_endpoint_auth_method": "client_secret_post",
        }))
        .expect("registers");
        assert!(!reg.confidential);
        assert_eq!(reg.grant_types, ["authorization_code"]);
        assert_eq!(
            reg.text("contacts").as_deref(),
            Some("a@example.com|b@example.com")
        );
        assert_eq!(
            reg.text("redirect_uris").as_deref(),
            Some("https://app.example/cb|com.example.app:/cb")
        );
    }

    #[test]
    fn content_and_body_are_checked_first() {
        let refuse = |t: Option<&str>, b: &[u8]| {
            check(t, b, &known(), &|_| None)
                .expect_err("refused")
                .message
        };
        assert_eq!(refuse(Some("text/plain"), b"{}"), "Unexpected content type");
        assert_eq!(refuse(None, b"{}"), "Unexpected content type");
        assert_eq!(refuse(Some("application/json"), b"null"), "Invalid JSON");
        let missing = |body: &[u8]| {
            check(
                Some("application/json"),
                body,
                &Groups::new(["openid"]),
                &|_| None,
            )
            .expect_err("refused")
            .hint
        };
        for body in [&b"{}"[..], b"[]", b"", b" "] {
            assert_eq!(
                missing(body).as_deref(),
                Some("Specify a scope in the request or set a default scope")
            );
        }
        assert_eq!(refuse(Some("application/json"), b"{"), "No JSON body");
    }

    #[test]
    fn scopes_follow_the_client_kind() {
        assert_eq!(
            message(
                &serde_json::json!({"scope": "openid user/Patient.rs", "redirect_uris": ["https://a.example"]})
            ),
            "system and user scopes are only allowed for confidential clients"
        );
        assert_eq!(
            message(
                &serde_json::json!({"application_type": "private", "scope": "system/Patient.rs", "redirect_uris": ["https://a.example"]})
            ),
            "jwks is invalid"
        );
        let unknown = run(&serde_json::json!({"scope": "openid patient/Nothing.rs", "redirect_uris": ["https://a.example"]}))
            .expect_err("refused");
        assert_eq!(unknown.code, "invalid_scope");
        assert_eq!(
            unknown.hint.as_deref(),
            Some("Check the `patient/Nothing.rs` scope")
        );
        assert_eq!(
            run(&serde_json::json!({"redirect_uris": ["https://a.example"]}))
                .expect_err("no scope")
                .code,
            "invalid_scope",
            "an absent scope is checked as the empty string"
        );
    }

    #[test]
    fn a_backend_service_gets_client_credentials() {
        let reg = run(&serde_json::json!({
            "application_type": "private",
            "client_name": "Bulk",
            "redirect_uris": ["https://bulk.example/cb"],
            "scope": "system/Patient.rs system/*.$export",
            "jwks": {"keys": [{"kty": "RSA", "n": "x", "e": "AQAB"}]},
        }))
        .expect("registers");
        assert!(reg.confidential);
        assert_eq!(
            reg.grant_types,
            ["authorization_code", "client_credentials"]
        );
        assert_eq!(
            message(
                &serde_json::json!({"application_type": "private", "scope": "system/Patient.rs", "redirect_uris": ["https://a.example"], "jwks": {"keys": [{}]}})
            ),
            "jwks contains an invalid JSON Web Key"
        );
        assert_eq!(
            message(
                &serde_json::json!({"application_type": "private", "scope": "system/Patient.rs", "redirect_uris": ["https://a.example"], "jwks_uri": "https://127.0.0.1/jwks"})
            ),
            "jwks_uri is not an acceptable URL"
        );
    }

    #[test]
    fn grant_types_are_resolved_as_openemr_does() {
        let base = |grants: Value| serde_json::json!({"client_name": "App", "scope": "openid", "redirect_uris": ["https://a.example"], "grant_types": grants});
        assert_eq!(
            run(&base(serde_json::json!(["password", "refresh_token"])))
                .expect("ok")
                .grant_types,
            ["authorization_code"]
        );
        assert_eq!(
            run(&base(serde_json::json!([
                "authorization_code",
                "refresh_token",
                "authorization_code"
            ])))
            .expect("ok")
            .grant_types,
            ["authorization_code", "refresh_token"]
        );
        assert_eq!(
            message(&base(serde_json::json!(["refresh_token"]))),
            "refresh_token requires a grant that issues refresh tokens"
        );
        assert_eq!(
            message(&base(serde_json::json!([]))),
            "grant_types must be a non-empty array"
        );
        assert_eq!(
            message(&base(serde_json::json!(["implicit"]))),
            "Unsupported grant_types value"
        );
        assert!(
            message(&base(serde_json::json!(["client_credentials"])))
                .starts_with("client_credentials requires")
        );
    }

    #[test]
    fn redirect_uris_are_checked() {
        let with = |uris: Value| serde_json::json!({"scope": "openid", "redirect_uris": uris});
        assert_eq!(
            message(&serde_json::json!({"scope": "openid"})),
            "redirect_uris is invalid"
        );
        assert_eq!(
            message(&with(serde_json::json!([]))),
            "redirect_uris must be a non-empty array"
        );
        assert_eq!(
            message(&with(serde_json::json!([" "]))),
            "redirect_uri must be a non-empty string"
        );
        assert_eq!(
            message(&with(serde_json::json!(["/cb"]))),
            "redirect_uri must be an absolute URL with a scheme"
        );
        assert_eq!(
            message(&with(serde_json::json!(["https:///cb"]))),
            "web redirect_uri must have a non-empty host"
        );
        assert!(
            message(&with(serde_json::json!(["myapp:/cb"])))
                .starts_with("redirect_uri scheme must be")
        );
        let logout = run(&serde_json::json!({"scope": "openid", "redirect_uris": ["https://a.example"], "post_logout_redirect_uris": ["nope"]}))
            .expect_err("AC4.88");
        assert_eq!(logout.code, "invalid_client_metadata");
    }

    #[test]
    fn limited_values_are_refused_by_name() {
        assert_eq!(
            message(
                &serde_json::json!({"scope": "openid", "redirect_uris": ["https://a.example"], "subject_type": "other"})
            ),
            "Unsupported subject_type value : other"
        );
    }

    /// `AC4.84`: each member has its type, and one not listed is ignored.
    #[test]
    fn each_member_has_its_type() {
        let with = |name: &str, value: Value| {
            let mut body = serde_json::json!({"client_name": "App", "scope": "openid", "redirect_uris": ["https://a.example"]});
            body[name] = value;
            body
        };
        for name in LIST_KEYS.iter().filter(|n| **n != "redirect_uris") {
            for wrong in ["text".into(), serde_json::json!([["nested"]])] {
                assert_eq!(
                    message(&with(name, wrong)),
                    format!("{name} must be an array")
                );
            }
        }
        for name in ["logo_uri", "policy_uri", "client_name", "require_auth_time"] {
            assert_eq!(
                message(&with(name, serde_json::json!(["x"]))),
                format!("{name} must be a scalar")
            );
        }
        assert_eq!(
            message(&with("scope", serde_json::json!({"a": 1}))),
            "scope must be a string"
        );
        for name in ["token_endpoint_auth_method", "dsi_type"] {
            assert_eq!(
                message(&with(name, "none of these".into())),
                format!("Unsupported {name} value : none of these")
            );
        }
        let kept = run(&with("software_id", serde_json::json!({"any": ["thing"]}))).expect("ok");
        assert!(!kept.metadata.contains_key("software_id"));
    }

    /// `AC4.85`: a key set is an object, or a string of one.
    #[test]
    fn a_key_set_is_an_object_or_its_text() {
        let with = |jwks: Value| serde_json::json!({"application_type": "private", "client_name": "App", "scope": "openid", "redirect_uris": ["https://a.example"], "jwks": jwks});
        let text = r#"{"keys":[{"kty":"RSA"}]}"#;
        assert_eq!(
            run(&with(text.into())).expect("ok").text("jwks").as_deref(),
            Some(text)
        );
        for wrong in [
            Value::Null,
            serde_json::json!({}),
            serde_json::json!([]),
            serde_json::json!({"keys": {}}),
            "[]".into(),
        ] {
            assert_eq!(
                message(&with(wrong.clone())),
                "jwks must be a JSON object containing a keys array",
                "{wrong}"
            );
        }
        for key in [
            serde_json::json!({"kty": ""}),
            serde_json::json!({"kty": 1}),
            "RSA".into(),
        ] {
            assert_eq!(
                message(&with(serde_json::json!({"keys": [key]}))),
                "jwks contains an invalid JSON Web Key"
            );
        }
    }

    #[test]
    fn each_special_range_is_refused_and_its_neighbours_are_not() {
        // AC4.85
        let reason = |ip: &str| unsafe_address(ip.parse().expect("ip"));
        for (ip, why) in [
            ("100.100.100.200", "cloud metadata endpoint"),
            ("0.1.2.3", "loopback address"),
            ("169.254.1.1", "link-local address"),
            ("255.255.255.255", "reserved address"),
            ("100.64.0.0", "reserved address"),
            ("100.127.255.255", "reserved address"),
            ("192.0.0.1", "reserved address"),
            ("192.0.2.1", "reserved address"),
            ("198.18.0.0", "reserved address"),
            ("198.19.255.255", "reserved address"),
            ("198.51.100.1", "reserved address"),
            ("203.0.113.1", "reserved address"),
            ("::", "loopback address"),
            ("fe80::1", "link-local address"),
            ("fd00::1", "private-network address"),
            ("::1.2.3.4", "reserved address"),
            ("100::1", "reserved address"),
            ("2001::1", "reserved address"),
            ("2001:db8::1", "reserved address"),
            ("2002:0808:0808::1", "reserved address"),
            ("64:ff9b::169.254.169.254", "cloud metadata endpoint"),
            ("64:ff9b::10.0.0.1", "private-network address"),
            ("64:ff9b::127.0.0.1", "loopback address"),
            ("64:ff9b:1::8.8.8.8", "reserved address"),
        ] {
            assert_eq!(reason(ip), Some(&*format!("url host is a {why}")), "{ip}");
        }
        for ip in [
            "100.63.255.255",
            "100.128.0.0",
            "192.0.1.1",
            "192.88.99.1",
            "198.17.255.255",
            "198.20.0.0",
            "2001:4860:4860::8888",
            "64:ff9b::8.8.8.8",
        ] {
            assert_eq!(reason(ip), None, "{ip}");
        }
    }

    #[test]
    fn metadata_by_name_is_refused() {
        for host in ["metadata.google.internal", "Metadata.goog", "metadata"] {
            assert_eq!(
                jwks_uri_host(&format!("https://{host}/keys")),
                Err("url host is a cloud metadata endpoint"),
                "{host}"
            );
        }
    }

    #[test]
    fn a_key_set_with_no_keys_is_refused() {
        // AC4.85
        let body = serde_json::json!({"application_type": "private", "client_name": "App", "scope": "system/Patient.rs", "redirect_uris": ["https://a.example"], "jwks": {"keys": []}});
        assert_eq!(
            run(&body).expect_err("refused").message,
            "jwks must contain at least one key"
        );
    }

    #[test]
    fn unsafe_jwks_uris_are_named() {
        assert_eq!(
            jwks_uri_host("http://a.example/j"),
            Err("url scheme is not on the allowlist")
        );
        assert_eq!(
            jwks_uri_host("https://u:p@a.example/j"),
            Err("url contains userinfo which is not permitted")
        );
        assert_eq!(
            jwks_uri_host("https://169.254.169.254/"),
            Err("url host is a cloud metadata endpoint")
        );
        assert_eq!(
            jwks_uri_host("https://10.1.2.3/"),
            Err("url host is a private-network address")
        );
        assert_eq!(
            jwks_uri_host("https://[::1]/"),
            Err("url host is a loopback address")
        );
        assert_eq!(
            jwks_uri_host("https://[::ffff:192.168.0.1]/"),
            Err("url host is a private-network address")
        );
        assert_eq!(
            jwks_uri_host("https://api.localhost/"),
            Err("url host is a loopback address")
        );
        assert_eq!(
            jwks_uri_host("https://Keys.Example:8443/jwks"),
            Ok("keys.example".to_owned())
        );
        assert_eq!(unsafe_address("8.8.8.8".parse().expect("ip")), None);
        assert_eq!(
            unsafe_address("240.0.0.1".parse().expect("ip")),
            Some("url host is a reserved address")
        );
    }
}

/// Properties over random input (the `tasks.md` "Fuzzing" item): a
/// registration comes from anyone, before any client exists.
#[cfg(test)]
mod properties {
    use super::{Refusal, check_uris, html_escape, jwks_uri_host, unsafe_address};
    use proptest::prelude::*;
    use serde_json::json;
    use std::net::{IpAddr, Ipv4Addr};

    fn refuse(message: &str) -> Refusal {
        Refusal::metadata(message)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn escaping_leaves_no_markup_and_is_idempotent(text in ".{0,32}|[&#;a-zA-Z0-9<>\"']{0,16}") {
            let escaped = html_escape(&text);
            prop_assert!(!escaped.contains(['<', '>', '"', '\'']));
            prop_assert_eq!(html_escape(&escaped), escaped);
        }

        #[test]
        fn any_redirect_uri_is_checked_without_a_panic(uri in ".{0,40}|(https?|[a-z]{1,6}(\\.[a-z]{1,6})?):(//)?[^/?#]{0,16}[/?#]?.{0,8}") {
            if check_uris(&json!([uri]), refuse).is_ok() {
                let (scheme, rest) = uri.split_once(':').expect("an accepted uri has a scheme");
                let scheme = scheme.to_ascii_lowercase();
                prop_assert!(scheme == "http" || scheme == "https" || scheme.contains('.'));
                if !scheme.contains('.') {
                    prop_assert!(rest.starts_with("//"));
                }
            }
        }

        #[test]
        fn an_accepted_jwks_host_is_lower_case_and_not_local(url in ".{0,40}|[hH][tT][tT][pP][sS]?://([^/?#]{0,16}|\\[[0-9a-f:.]{0,20}\\])(:[0-9]{1,5})?[/?#]?.{0,8}") {
            // An empty host in brackets (`https://[]`) passes, as in OpenEMR,
            // and is refused when it does not resolve.
            if let Ok(host) = jwks_uri_host(&url) {
                prop_assert!(!host.contains(['/', '?', '#', '@']));
                prop_assert_eq!(host.to_ascii_lowercase(), host.clone());
                prop_assert!(host != "localhost" && !host.ends_with(".localhost"));
                if let Ok(ip) = host.parse::<IpAddr>() {
                    prop_assert_eq!(unsafe_address(ip), None);
                }
            }
        }

        #[test]
        fn a_private_address_is_refused_however_written(
            first in prop::sample::select(vec![0u8, 10, 127, 169, 172, 192, 240, 255]),
            rest in any::<[u8; 3]>(),
        ) {
            let o = match first {
                169 => [169, 254, rest[1], rest[2]],
                172 => [172, 16 | (rest[0] & 15), rest[1], rest[2]],
                192 => [192, 168, rest[1], rest[2]],
                _ => [first, rest[0], rest[1], rest[2]],
            };
            let v4 = Ipv4Addr::from(o);
            prop_assert!(unsafe_address(IpAddr::V4(v4)).is_some());
            let url = format!("https://{v4}/keys");
            prop_assert!(jwks_uri_host(&url).is_err());
            let mapped = IpAddr::V6(v4.to_ipv6_mapped());
            prop_assert_eq!(unsafe_address(mapped), unsafe_address(IpAddr::V4(v4)));
            let url = format!("https://[{mapped}]/keys");
            prop_assert!(jwks_uri_host(&url).is_err());
        }
    }
}
