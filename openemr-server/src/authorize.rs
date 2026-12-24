//! The authorization request's checks (`AC4.92`–`AC4.99`), in the
//! order OpenEMR's `oauthAuthorizationFlow`, `CustomAuthCodeGrant` and
//! league/oauth2-server 8.5.5's `AuthCodeGrant` make them. Pure: the
//! caller finds the client and checks a launch token.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use openemr_core::scope::{Groups, Scope};

use crate::registration::Refusal;

/// The request's parameters: the last value of each name, as PHP reads a
/// query string; a name sent as an array (`name[]`) is kept apart.
#[derive(Debug, Default, Clone)]
pub struct Params {
    values: BTreeMap<String, String>,
    arrays: Vec<String>,
}

impl Params {
    /// The parameters of `pairs`, already percent-decoded.
    #[must_use]
    pub fn new(pairs: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut params = Self::default();
        for (name, value) in pairs {
            if let Some(open) = name.find('[') {
                let base = name[..open].to_owned();
                params.values.remove(&base);
                params.arrays.push(base);
            } else {
                params.arrays.retain(|a| *a != name);
                params.values.insert(name, value);
            }
        }
        params
    }

    /// The value of `name`, when sent as a single value.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    /// Whether `name` was sent at all.
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.values.contains_key(name) || self.arrays.iter().any(|a| a == name)
    }
}

/// PHP's `empty` of a string parameter.
#[must_use]
pub fn php_empty(value: Option<&str>) -> bool {
    matches!(value, None | Some("" | "0"))
}

/// A client as the checks need it.
#[derive(Debug, Clone)]
pub struct Client {
    /// `client_id`.
    pub id: String,
    /// `client_role`.
    pub role: String,
    /// `client_name`.
    pub name: String,
    /// The registered redirect URIs.
    pub redirect_uris: Vec<String>,
    /// `is_confidential`.
    pub confidential: bool,
    /// `is_enabled`.
    pub enabled: bool,
    /// The registered grant types.
    pub grant_types: Vec<String>,
}

/// A refusal: an error object, or (once the redirect URI is known) a
/// redirect to it carrying the error (`AC4.180`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// The HTTP status of the error object.
    pub status: u16,
    /// `error`.
    pub code: &'static str,
    /// `error_description`.
    pub message: String,
    /// `hint`.
    pub hint: Option<String>,
    /// Where the error is sent instead, when it is.
    pub redirect: Option<String>,
}

impl Refused {
    pub(crate) fn new(
        status: u16,
        code: &'static str,
        message: &str,
        hint: Option<String>,
    ) -> Self {
        Self {
            status,
            code,
            message: message.to_owned(),
            hint,
            redirect: None,
        }
    }

    /// league's `invalidRequest`.
    pub(crate) fn invalid_request(parameter: &str, hint: Option<&str>) -> Self {
        Self::new(
            400,
            "invalid_request",
            "The request is missing a required parameter, includes an invalid parameter value, includes a parameter more than once, or is otherwise malformed.",
            Some(hint.map_or_else(
                || format!("Check the `{parameter}` parameter"),
                str::to_owned,
            )),
        )
    }

    /// league's `invalidClient` (401).
    pub(crate) fn invalid_client() -> Self {
        Self::new(401, "invalid_client", "Client authentication failed", None)
    }

    /// league's `invalidGrant`.
    pub(crate) fn invalid_grant(hint: &str) -> Self {
        Self::new(
            400,
            "invalid_grant",
            "The provided authorization grant (e.g., authorization code, resource owner credentials) or refresh token is invalid, expired, revoked, does not match the redirection URI used in the authorization request, or was issued to another client.",
            Some(hint.to_owned()),
        )
    }

    /// `ClientGrantTypePolicy::unauthorizedClient`.
    pub(crate) fn unauthorized_client(grant: &str, redirect: Option<String>) -> Self {
        Self {
            redirect,
            ..Self::new(
                400,
                "unauthorized_client",
                "The authenticated client is not authorized to use this authorization grant type.",
                Some(format!(
                    "Grant type {grant} is not registered for this client."
                )),
            )
        }
    }

    /// `AC4.180`'s members, in league's order, with `message` repeating
    /// the description as league 8 still sends it.
    #[must_use]
    pub fn members(&self) -> Vec<(&'static str, String)> {
        let mut members = vec![
            ("error", self.code.to_owned()),
            ("error_description", self.message.clone()),
        ];
        if let Some(hint) = &self.hint {
            members.push(("hint", hint.clone()));
        }
        members.push(("message", self.message.clone()));
        members
    }

    /// The redirect's `Location`, with `state` when the request had one
    /// (RFC 6749 §4.1.2.1).
    #[must_use]
    pub fn location(&self, state: Option<&str>) -> Option<String> {
        let uri = self.redirect.as_deref()?;
        let mut members = self.members();
        if let Some(state) = state {
            members.push(("state", state.to_owned()));
        }
        let query = members
            .iter()
            .map(|(k, v)| format!("{k}={}", form_encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        Some(format!(
            "{uri}{}{query}",
            if uri.contains('?') { '&' } else { '?' }
        ))
    }
}

/// PHP's `http_build_query` encoding (RFC 1738: a space is `+`).
#[must_use]
pub fn form_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                out.push(char::from(byte));
            }
            b' ' => out.push('+'),
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

/// What a valid request holds (`AC4.98`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Held {
    /// `client_id`.
    pub client_id: String,
    /// The client's role.
    pub client_role: String,
    /// The client's name, shown at login and consent.
    pub client_name: String,
    /// The `redirect_uri` sent, if one was.
    pub redirect_uri: Option<String>,
    /// Where the answer goes: the one sent, else the client's only one.
    pub answer_to: String,
    /// The scopes, in the order sent.
    pub scopes: Vec<String>,
    /// `scope` as sent.
    pub scope: Option<String>,
    /// `state`.
    pub state: Option<String>,
    /// `code_challenge`.
    pub code_challenge: Option<String>,
    /// `code_challenge_method` (`S256`).
    pub code_challenge_method: Option<String>,
    /// `launch`, when not empty.
    pub launch: Option<String>,
    /// `nonce`, when not empty.
    pub nonce: Option<String>,
}

/// The checks before the client is known: `response_type`, the audience
/// and launch, and the challenge method. The `client_id` to look up.
///
/// # Errors
///
/// The refusal, as an error object.
pub fn before_client<'a>(
    params: &'a Params,
    audiences: &[String],
    launch_issued_here: &dyn Fn(&str) -> bool,
) -> Result<&'a str, Refused> {
    match params.get("response_type") {
        None | Some("") => return Err(Refused::invalid_request("response_type", None)),
        Some("code") if params.get("client_id").is_some() => {}
        Some(_) => {
            return Err(Refused::new(
                400,
                "unsupported_response_type",
                "The authorization grant type is not supported by the authorization server.",
                Some("Check that all required parameters have been provided".to_owned()),
            ));
        }
    }
    let audience = params.get("aud");
    let launch = params.get("launch");
    let known_audience = audience.is_some_and(|a| audiences.iter().any(|x| x == a));
    let audience_refused =
        || Refused::invalid_request("aud", Some("Aud parameter did not match authorized server"));
    if !php_empty(launch) {
        if !known_audience {
            return Err(audience_refused());
        }
        if !launch.is_some_and(launch_issued_here) {
            return Err(Refused::invalid_request(
                "launch",
                Some(
                    "launch parameter was incorrectly formatted or did not originate from this server",
                ),
            ));
        }
    } else if !php_empty(audience) && !known_audience {
        return Err(audience_refused());
    }
    if params.has("code_challenge")
        && params.get("code_challenge_method").unwrap_or("plain") != "S256"
    {
        return Err(Refused::invalid_request(
            "code_challenge_method",
            Some("Code challenge method must be one of `S256`"),
        ));
    }
    params
        .get("client_id")
        .ok_or_else(|| Refused::invalid_request("client_id", None))
}

/// An http URI on a loopback address, without its port (`AC4.96`); `None`
/// for any other. The whole authority must be the address and, at most, a
/// port: a browser reads `http://127.0.0.1:1@host/` as a URI on `host`.
fn loopback_without_port(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("http://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let (host, after) = ["127.0.0.1", "[::1]"]
        .into_iter()
        .find_map(|host| Some((host, authority.strip_prefix(host)?)))?;
    if !after.is_empty() {
        let port = after.strip_prefix(':')?;
        if !port.bytes().all(|b| b.is_ascii_digit()) || port.parse::<u16>().is_err() {
            return None;
        }
    }
    Some(format!("http://{host}{tail}"))
}

/// league's `RedirectUriValidator`: an exact match, except that an http
/// loopback URI (`127.0.0.1`, `[::1]`) matches whatever its port.
#[must_use]
pub fn redirect_matches(sent: &str, registered: &[String]) -> bool {
    match loopback_without_port(sent) {
        Some(stripped) => registered
            .iter()
            .any(|r| loopback_without_port(r).as_deref() == Some(stripped.as_str())),
        None => registered.iter().any(|r| r == sent),
    }
}

/// Whether `challenge` is 43 to 128 characters of `A-Z a-z 0-9 - . _ ~`.
fn challenge_ok(challenge: &str) -> bool {
    (43..=128).contains(&challenge.len())
        && challenge
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

/// The PKCE challenge (`AC4.97`): its method is checked earlier.
fn challenge(
    params: &Params,
    confidential: bool,
) -> Result<(Option<String>, Option<String>), Refused> {
    Ok(match params.get("code_challenge") {
        Some(challenge) => {
            if !challenge_ok(challenge) {
                return Err(Refused::invalid_request(
                    "code_challenge",
                    Some("Code challenge must follow the specifications of RFC-7636."),
                ));
            }
            (Some(challenge.to_owned()), Some("S256".to_owned()))
        }
        None if !confidential => {
            return Err(Refused::invalid_request(
                "code_challenge",
                Some("Code challenge must be provided for public clients"),
            ));
        }
        None => (None, None),
    })
}

/// Whether a client registered for `registered` may use `grant`
/// (`ClientGrantTypePolicy::isGrantAllowed`, `AC4.86`): a registration
/// naming none of the supported grants has `authorization_code`; a client
/// with a grant that issues refresh tokens may also refresh them.
#[must_use]
pub fn grant_allowed(registered: &[String], grant: &str) -> bool {
    const SUPPORTED: [&str; 4] = [
        "authorization_code",
        "refresh_token",
        "client_credentials",
        "password",
    ];
    let mut effective: Vec<&str> = registered
        .iter()
        .map(String::as_str)
        .filter(|g| SUPPORTED.contains(g))
        .collect();
    if effective.is_empty() {
        effective.push("authorization_code");
    }
    effective.contains(&grant)
        || (grant == "refresh_token"
            && effective
                .iter()
                .any(|g| *g == "authorization_code" || *g == "password"))
}

/// The checks once the client is looked up (`None`: unknown).
///
/// # Errors
///
/// The refusal: an error object, or a redirect for `invalid_scope` and
/// `unauthorized_client` when the URI is known.
pub fn with_client(
    params: &Params,
    client: Option<&Client>,
    known: &Groups,
) -> Result<Held, Refused> {
    let client = client
        .filter(|c| c.enabled)
        .ok_or_else(Refused::invalid_client)?;
    let sent = if params.has("redirect_uri") {
        let Some(uri) = params.get("redirect_uri") else {
            return Err(Refused::invalid_request("redirect_uri", None));
        };
        if !redirect_matches(uri, &client.redirect_uris) {
            return Err(Refused::invalid_client());
        }
        Some(uri.to_owned())
    } else {
        if client.redirect_uris.len() != 1 {
            return Err(Refused::invalid_client());
        }
        None
    };
    let answer_to = sent
        .clone()
        .unwrap_or_else(|| client.redirect_uris[0].clone());
    let scope = params.get("scope");
    let scopes: Vec<String> = scope
        .unwrap_or_default()
        .trim()
        .split(' ')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if let Some(bad) = scopes
        .iter()
        .find(|s| !Scope::parse(s).is_ok_and(|p| known.grants(&p)))
    {
        let refusal = Refusal::invalid_scope(bad);
        return Err(Refused {
            status: 400,
            code: refusal.code,
            message: refusal.message,
            hint: refusal.hint,
            redirect: Some(answer_to),
        });
    }
    let (code_challenge, code_challenge_method) = challenge(params, client.confidential)?;
    if !grant_allowed(&client.grant_types, "authorization_code") {
        return Err(Refused::unauthorized_client(
            "authorization_code",
            sent.clone(),
        ));
    }
    let kept = |name: &str| {
        params
            .get(name)
            .filter(|v| !php_empty(Some(v)))
            .map(str::to_owned)
    };
    Ok(Held {
        client_id: client.id.clone(),
        client_role: client.role.clone(),
        client_name: client.name.clone(),
        redirect_uri: sent,
        answer_to,
        scopes,
        scope: scope.map(str::to_owned),
        state: params.get("state").map(str::to_owned),
        code_challenge,
        code_challenge_method,
        launch: kept("launch"),
        nonce: kept("nonce"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_follow_openemrs_policy() {
        let list = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(grant_allowed(&[], "authorization_code"));
        assert!(
            !grant_allowed(&[], "password"),
            "none named is authorization_code only"
        );
        assert!(grant_allowed(&[], "refresh_token"));
        assert!(!grant_allowed(
            &list(&["client_credentials"]),
            "refresh_token"
        ));
        assert!(grant_allowed(&list(&["password"]), "refresh_token"));
        assert!(!grant_allowed(&list(&["authorization_code"]), "password"));
    }

    fn params(pairs: &[(&str, &str)]) -> Params {
        Params::new(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
        )
    }

    fn audiences() -> Vec<String> {
        vec!["https://emr.example/apis/default/fhir".to_owned()]
    }

    fn client() -> Client {
        Client {
            id: "c1".to_owned(),
            role: "patient".to_owned(),
            name: "App".to_owned(),
            redirect_uris: vec!["https://app.example/cb".to_owned()],
            confidential: false,
            enabled: true,
            grant_types: vec!["authorization_code".to_owned()],
        }
    }

    const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

    fn first(pairs: &[(&str, &str)]) -> Result<String, Refused> {
        before_client(&params(pairs), &audiences(), &|t| t == "issued").map(str::to_owned)
    }

    #[test]
    fn response_type_and_client_id_come_first() {
        assert_eq!(
            first(&[]).unwrap_err().hint.as_deref(),
            Some("Check the `response_type` parameter")
        );
        assert_eq!(
            first(&[("response_type", "token"), ("client_id", "c")])
                .unwrap_err()
                .code,
            "unsupported_response_type"
        );
        assert_eq!(
            first(&[("response_type", "code")]).unwrap_err().code,
            "unsupported_response_type",
            "league needs client_id to answer"
        );
        assert_eq!(
            first(&[("response_type", "code"), ("client_id", "c")]).unwrap(),
            "c"
        );
    }

    #[test]
    fn audience_and_launch() {
        let base = [("response_type", "code"), ("client_id", "c")];
        let with = |extra: &[(&'static str, &'static str)]| {
            let mut all = base.to_vec();
            all.extend_from_slice(extra);
            first(&all)
        };
        assert!(with(&[("aud", "https://emr.example/apis/default/fhir")]).is_ok());
        assert!(with(&[("aud", "0")]).is_ok(), "PHP's empty");
        assert_eq!(
            with(&[("aud", "https://other.example")])
                .unwrap_err()
                .hint
                .as_deref(),
            Some("Aud parameter did not match authorized server")
        );
        assert!(
            with(&[("launch", "issued")]).is_err(),
            "a launch needs the audience"
        );
        assert!(
            with(&[
                ("launch", "issued"),
                ("aud", "https://emr.example/apis/default/fhir")
            ])
            .is_ok()
        );
        assert_eq!(
            with(&[
                ("launch", "forged"),
                ("aud", "https://emr.example/apis/default/fhir")
            ])
            .unwrap_err()
            .hint
            .as_deref(),
            Some(
                "launch parameter was incorrectly formatted or did not originate from this server"
            )
        );
        for method in [None, Some("plain"), Some("S512"), Some("s256"), Some("")] {
            let mut asked = vec![("code_challenge", CHALLENGE)];
            asked.extend(method.map(|m| ("code_challenge_method", m)));
            let refusal = with(&asked).unwrap_err();
            assert_eq!(
                (refusal.code, refusal.hint.as_deref()),
                (
                    "invalid_request",
                    Some("Code challenge method must be one of `S256`")
                ),
                "{method:?}"
            );
        }
        assert!(
            with(&[
                ("code_challenge", CHALLENGE),
                ("code_challenge_method", "S256")
            ])
            .is_ok()
        );
    }

    #[test]
    fn the_client_and_its_redirect_uri() {
        let known = Groups::new(["openid", "patient/Patient.rs"]);
        let ok = params(&[
            ("code_challenge", CHALLENGE),
            ("state", "s1"),
            ("scope", " openid  patient/Patient.rs "),
        ]);
        let held = with_client(&ok, Some(&client()), &known).expect("held");
        assert_eq!(held.answer_to, "https://app.example/cb");
        assert_eq!(held.redirect_uri, None);
        assert_eq!(held.scopes, ["openid", "patient/Patient.rs"]);
        assert_eq!(held.state.as_deref(), Some("s1"));

        assert_eq!(with_client(&ok, None, &known).unwrap_err().status, 401);
        let disabled = Client {
            enabled: false,
            ..client()
        };
        assert_eq!(
            with_client(&ok, Some(&disabled), &known).unwrap_err().code,
            "invalid_client"
        );
        let two = Client {
            redirect_uris: vec![
                "https://a.example".to_owned(),
                "https://b.example".to_owned(),
            ],
            ..client()
        };
        assert_eq!(
            with_client(&ok, Some(&two), &known).unwrap_err().code,
            "invalid_client",
            "which one?"
        );
        let wrong = params(&[("redirect_uri", "https://evil.example/cb")]);
        assert_eq!(
            with_client(&wrong, Some(&client()), &known)
                .unwrap_err()
                .code,
            "invalid_client"
        );
        let array = params(&[("redirect_uri[]", "https://app.example/cb")]);
        assert_eq!(
            with_client(&array, Some(&client()), &known)
                .unwrap_err()
                .code,
            "invalid_request"
        );
    }

    #[test]
    fn scope_challenge_and_grant() {
        let known = Groups::new(["openid", "patient/Patient.rs"]);
        let refused = with_client(
            &params(&[("scope", "openid user/Patient.rs"), ("state", "x y")]),
            Some(&client()),
            &known,
        )
        .unwrap_err();
        assert_eq!(refused.code, "invalid_scope");
        assert_eq!(
            refused.hint.as_deref(),
            Some("Check the `user/Patient.rs` scope")
        );
        assert_eq!(
            refused.location(Some("x y")).expect("redirect"),
            "https://app.example/cb?error=invalid_scope&error_description=The+requested+scope+is+invalid%2C+unknown%2C+or+malformed&hint=Check+the+%60user%2FPatient.rs%60+scope&message=The+requested+scope+is+invalid%2C+unknown%2C+or+malformed&state=x+y"
        );
        assert_eq!(
            with_client(&params(&[]), Some(&client()), &known)
                .unwrap_err()
                .hint
                .as_deref(),
            Some("Code challenge must be provided for public clients")
        );
        let short = params(&[("code_challenge", "abc")]);
        assert_eq!(
            with_client(&short, Some(&client()), &known)
                .unwrap_err()
                .hint
                .as_deref(),
            Some("Code challenge must follow the specifications of RFC-7636.")
        );
        let confidential = Client {
            confidential: true,
            ..client()
        };
        assert!(
            with_client(&params(&[]), Some(&confidential), &known).is_ok(),
            "PKCE is optional for a confidential client"
        );
        let backend = Client {
            confidential: true,
            grant_types: vec!["client_credentials".to_owned()],
            ..client()
        };
        let refused = with_client(
            &params(&[("redirect_uri", "https://app.example/cb")]),
            Some(&backend),
            &known,
        )
        .unwrap_err();
        assert_eq!(
            (refused.code, refused.redirect.as_deref()),
            ("unauthorized_client", Some("https://app.example/cb"))
        );
        let unknown_only = Client {
            confidential: true,
            grant_types: vec!["implicit".to_owned()],
            ..client()
        };
        assert!(
            with_client(&params(&[]), Some(&unknown_only), &known).is_ok(),
            "no known grant: authorization_code"
        );
    }

    /// `AC4.96`: only a loopback address and a port are a loopback URI.
    #[test]
    fn a_loopback_redirect_is_its_whole_authority() {
        let registered = vec![
            "http://127.0.0.1/cb".to_owned(),
            "http://[::1]/cb".to_owned(),
        ];
        for sent in [
            "http://127.0.0.1:80@evil.example/cb",
            "http://127.0.0.1@evil.example/cb",
            "http://[::1]:80@evil.example/cb",
            "http://[::1]evil.example/cb",
            "http://127.0.0.1.evil.example/cb",
            "http://127.0.0.1:80\\@evil.example/cb",
            "http://127.0.0.1:/cb",
            "http://127.0.0.1:65536/cb",
            "http://127.0.0.1:+80/cb",
        ] {
            assert!(!redirect_matches(sent, &registered), "{sent}");
        }
    }

    #[test]
    fn loopback_redirects_ignore_the_port() {
        let registered = vec![
            "http://127.0.0.1/cb".to_owned(),
            "http://[::1]:9/cb".to_owned(),
        ];
        assert!(redirect_matches("http://127.0.0.1:5000/cb", &registered));
        assert!(redirect_matches("http://[::1]:7/cb", &registered));
        assert!(!redirect_matches(
            "http://127.0.0.1:5000/other",
            &registered
        ));
        assert!(!redirect_matches("https://127.0.0.1:5000/cb", &registered));
        assert!(!redirect_matches(
            "http://localhost:5000/cb",
            &["http://localhost/cb".to_owned()]
        ));
    }
}

/// Properties over random input (the `tasks.md` "Fuzzing" item): an
/// authorization request comes from anyone's browser.
#[cfg(test)]
mod properties {
    use super::{form_encode, redirect_matches};
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn form_encoding_reads_back(value in ".{0,32}") {
            let encoded = form_encode(&value);
            prop_assert!(encoded.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.+%".contains(&b)));
            let decoded: Vec<(String, String)> = form_urlencoded::parse(format!("k={encoded}").as_bytes())
                .into_owned()
                .collect();
            prop_assert_eq!(decoded, vec![("k".to_owned(), value)]);
        }

        #[test]
        fn a_registered_uri_matches_itself(uri in ".{0,40}|https?://[a-z0-9.:\\[\\]]{0,20}(/[a-z]{0,8})?") {
            prop_assert!(redirect_matches(&uri, std::slice::from_ref(&uri)));
            prop_assert!(!redirect_matches(&uri, &[]));
        }

        #[test]
        fn a_loopback_uri_matches_on_any_port(
            host in prop::sample::select(vec!["127.0.0.1", "[::1]"]),
            sent in 1u16..,
            registered in prop::option::of(1u16..),
            path in "(/[a-z]{1,8}){0,2}",
        ) {
            let with = |port: Option<u16>| match port {
                Some(port) => format!("http://{host}:{port}{path}"),
                None => format!("http://{host}{path}"),
            };
            prop_assert!(redirect_matches(&with(Some(sent)), &[with(registered)]));
            let other = format!("http://{host}{path}/other");
            prop_assert!(!redirect_matches(&with(Some(sent)), &[other]));
        }

        #[test]
        fn another_host_matches_only_exactly(sent in 1u16.., registered in 1u16.., path in "(/[a-z]{1,8}){0,2}") {
            let uri = |port: u16| format!("http://app.example:{port}{path}");
            prop_assert_eq!(redirect_matches(&uri(sent), &[uri(registered)]), sent == registered);
        }
    }
}
