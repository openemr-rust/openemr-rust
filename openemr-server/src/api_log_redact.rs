//! Taking secrets out of what is audited from the authorization server
//! (`AU5.22`, `AU5.23`), as OpenEMR's `ApiLogRedactor` does.

use serde_json::Value;

const SENTINEL: &str = "[REDACTED]";

const TOKEN_REQUEST: &[&str] = &[
    "client_assertion",
    "client_secret",
    "code",
    "code_verifier",
    "device_code",
    "password",
    "refresh_token",
];
const TOKEN_RESPONSE: &[&str] = &["access_token", "refresh_token", "id_token"];
const REGISTRATION: &[&str] = &["client_secret", "registration_access_token"];

/// Which part of the authorization server a URL names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Endpoint {
    Token,
    Registration,
    Client,
    Introspect,
    /// What a front-end page reads, which holds a CSRF token.
    SignIn,
    Other,
}

/// `None` for a URL outside the authorization server.
fn endpoint(url: &str) -> Option<Endpoint> {
    let path = url.split('?').next().unwrap_or_default();
    let path = path.trim_end_matches('/');
    let (_, rest) = path.split_once("/oauth2/")?;
    let rest = rest.split_once('/').map_or("", |(_site, rest)| rest);
    Some(match rest {
        "token" => Endpoint::Token,
        "registration" => Endpoint::Registration,
        "introspect" => Endpoint::Introspect,
        "login/state" | "consent/state" | "smart/patient-select/state" => Endpoint::SignIn,
        _ if rest.starts_with("client/") => Endpoint::Client,
        _ => Endpoint::Other,
    })
}

/// The URL as it is stored.
#[must_use]
pub fn url(url: &str) -> String {
    match url.split_once('?') {
        Some((path, query)) if !query.is_empty() && endpoint(url).is_some() => {
            format!("{path}?{SENTINEL}")
        }
        _ => url.to_owned(),
    }
}

/// The request body as it is stored.
#[must_use]
pub fn request(url: &str, body: String) -> String {
    match endpoint(url) {
        _ if body.is_empty() => body,
        None => body,
        Some(Endpoint::Token) => members(body, TOKEN_REQUEST),
        Some(Endpoint::Registration) => members(body, REGISTRATION),
        Some(_) => SENTINEL.to_owned(),
    }
}

/// The response body as it is stored.
#[must_use]
pub fn response(url: &str, body: String) -> String {
    match endpoint(url) {
        _ if body.is_empty() => body,
        Some(Endpoint::Token) => members(body, TOKEN_RESPONSE),
        Some(Endpoint::Registration | Endpoint::Client) => members(body, REGISTRATION),
        Some(Endpoint::Introspect | Endpoint::SignIn) => String::new(),
        _ => body,
    }
}

/// `body`, JSON or a form, with the value of every member named in `secret`
/// replaced; unchanged when it has none.
fn members(body: String, secret: &[&str]) -> String {
    if body.trim_start().starts_with(['{', '[']) {
        let Ok(mut value) = serde_json::from_str::<Value>(&body) else {
            return SENTINEL.to_owned();
        };
        return if hide(&mut value, secret) {
            value.to_string()
        } else {
            body
        };
    }
    let mut found = false;
    let mut out = form_urlencoded::Serializer::new(String::new());
    for (name, value) in form_urlencoded::parse(body.as_bytes()) {
        let hidden = named_in(&name, secret);
        found |= hidden;
        out.append_pair(&name, if hidden { SENTINEL } else { &value });
    }
    if found { out.finish() } else { body }
}

fn hide(value: &mut Value, secret: &[&str]) -> bool {
    let mut found = false;
    match value {
        Value::Object(map) => {
            for (name, member) in map {
                if secret.contains(&name.as_str()) {
                    *member = Value::String(SENTINEL.to_owned());
                    found = true;
                } else {
                    found |= hide(member, secret);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                found |= hide(item, secret);
            }
        }
        _ => {}
    }
    found
}

/// Whether a form name, or any bracketed part of it, is one PHP would file
/// under a secret key: PHP reads `.` and a space in a name as `_`.
fn named_in(name: &str, secret: &[&str]) -> bool {
    name.split(['[', ']'])
        .map(|part| part.trim_start().replace(['.', ' '], "_"))
        .any(|part| secret.contains(&part.as_str()))
}

#[cfg(test)]
mod tests {
    use super::{request, response, url};

    const TOKEN: &str = "/oauth2/default/token";

    #[test]
    fn a_token_request_keeps_no_secret() {
        let body = "grant_type=password&username=u&password=hunter2&client_secret=s3&code=c1\
                    &refresh_token=r1&client.assertion=a1&code_verifier[]=v1&x[device_code]=d1";
        let stored = request(TOKEN, body.to_owned());
        for secret in ["hunter2", "s3", "c1", "r1", "a1", "v1", "d1"] {
            assert!(
                !stored.contains(&format!("={secret}")),
                "{secret}: {stored}"
            );
        }
        assert!(
            stored.starts_with("grant_type=password&username=u&"),
            "{stored}"
        );
        let json = request(TOKEN, r#"{"a":[{"password":"hunter2"}]}"#.to_owned());
        assert!(!json.contains("hunter2"), "{json}");
        assert_eq!(
            request(TOKEN, r#"{"password":"hunter2""#.to_owned()),
            "[REDACTED]"
        );
        assert_eq!(request(TOKEN, "grant_type=x".to_owned()), "grant_type=x");
    }

    #[test]
    fn answers_keep_no_token_or_secret() {
        let tokens = r#"{"access_token":"a","id_token":"i","refresh_token":"r","expires_in":60}"#;
        let stored = response(TOKEN, tokens.to_owned());
        assert_eq!(stored.matches("[REDACTED]").count(), 3, "{stored}");
        assert!(stored.contains("60"), "{stored}");
        let client = r#"{"client_id":"c","client_secret":"s","registration_access_token":"t"}"#;
        for path in ["/oauth2/default/registration", "/oauth2/default/client/abc"] {
            let stored = response(path, client.to_owned());
            assert_eq!(stored.matches("[REDACTED]").count(), 2, "{stored}");
        }
        let claims = response(
            "/oauth2/default/introspect",
            r#"{"active":true}"#.to_owned(),
        );
        assert_eq!(claims, "");
        let page = r#"{"csrf_token":"t"}"#.to_owned();
        assert_eq!(response("/oauth2/default/login/state", page.clone()), "");
        assert_eq!(response("/oauth2/default/consent/state", page.clone()), "");
        let search = "/oauth2/default/smart/patient-select/state?search%5Blname%5D=x";
        assert_eq!(response(search, page), "");
    }

    #[test]
    fn other_paths_keep_no_body_or_query() {
        for path in [
            "/oauth2/default/login",
            "/oauth2/default/introspect",
            "/oauth2/default/token/x",
        ] {
            assert_eq!(request(path, "password=hunter2".to_owned()), "[REDACTED]");
        }
        assert_eq!(
            url("/oauth2/default/logout?id_token_hint=abc"),
            "/oauth2/default/logout?[REDACTED]"
        );
        assert_eq!(url("/oauth2/default/jwk?"), "/oauth2/default/jwk?");
    }

    #[test]
    fn the_standard_api_is_left_as_it_is() {
        let api = "/apis/default/api/patient?fname=/oauth2/token";
        assert_eq!(url(api), api);
        assert_eq!(request(api, "password=x".to_owned()), "password=x");
        assert_eq!(
            response(api, r#"{"access_token":"a"}"#.to_owned()),
            r#"{"access_token":"a"}"#
        );
    }
}
