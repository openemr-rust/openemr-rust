//! The key set of a client that authenticates by assertion and registered a
//! `jwks_uri` (`AC4.117`), had before the request takes the database
//! connection it works on: the client's server may be slow, and a
//! connection held for it is one every other request goes without.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use openemr_db::oauth_clients;
use sqlx::PgPool;
use tokio::sync::Semaphore;

use crate::assertion::{self, Assertion};
use crate::authorize::Params;
use crate::jwks_fetch;
use crate::oauth::jwks_uri_addresses;
use crate::oauth_consent::unix_now;
use crate::oauth_token::{Failure, JWT_BEARER};

/// How long a fetched key set is used again.
const KEPT: Duration = Duration::from_mins(5);
/// The most key sets kept.
const MOST_KEPT: usize = 256;
/// The most fetches at once, and for one client.
const FETCHES: usize = 16;
const FETCHES_PER_CLIENT: usize = 2;

static KEY_SETS: LazyLock<KeySets> = LazyLock::new(KeySets::default);
static ALL_FETCHES: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(FETCHES));

/// A key set, and the address it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fetched {
    pub(crate) uri: String,
    pub(crate) text: Arc<str>,
}

/// The key sets kept, by address, and each client's fetches under way.
#[derive(Debug, Default)]
struct KeySets {
    kept: Mutex<HashMap<String, (Instant, Arc<str>)>>,
    fetching: Mutex<HashMap<String, usize>>,
}

/// One of a client's fetches; dropping it makes room for another.
struct Slot<'a>(&'a KeySets, String);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        let mut fetching = self
            .0
            .fetching
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = fetching.get_mut(&self.1) {
            *count -= 1;
            if *count == 0 {
                fetching.remove(&self.1);
            }
        }
    }
}

impl KeySets {
    /// The set kept for `uri`, when it is fresh at `now` and has the key
    /// that `parsed` names: a client that changed its keys is asked again.
    fn kept(&self, uri: &str, parsed: &Assertion, now: Instant) -> Option<Arc<str>> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let (at, text) = kept.get(uri)?;
        (now.saturating_duration_since(*at) < KEPT && parsed.names_a_key_of(text))
            .then(|| Arc::clone(text))
    }

    fn keep(&self, uri: &str, text: &Arc<str>, now: Instant) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|_, (at, _)| now.saturating_duration_since(*at) < KEPT);
        if kept.len() < MOST_KEPT {
            kept.insert(uri.to_owned(), (now, Arc::clone(text)));
        }
    }

    fn slot(&self, client_id: &str) -> Option<Slot<'_>> {
        let mut fetching = self.fetching.lock().unwrap_or_else(PoisonError::into_inner);
        let count = fetching.entry(client_id.to_owned()).or_default();
        if *count >= FETCHES_PER_CLIENT {
            return None;
        }
        *count += 1;
        Some(Slot(self, client_id.to_owned()))
    }
}

/// The key set the request's assertion needs fetched, holding no connection
/// while it is. `None` when it needs none, or it cannot be had, the reason
/// logged: the client is then refused when it is authenticated.
///
/// # Errors
///
/// When the database fails.
pub(crate) async fn needed(
    pool: &PgPool,
    params: &Params,
    token_url: &str,
) -> Result<Option<Fetched>, Failure> {
    let assertion = params
        .get("client_assertion")
        .filter(|a| !a.is_empty() && params.get("client_assertion_type") == Some(JWT_BEARER));
    let Some(parsed) = assertion.and_then(assertion::parse) else {
        return Ok(None);
    };
    let Some(id) = parsed.subject() else {
        return Ok(None);
    };
    let client = {
        let mut conn = pool.acquire().await?;
        oauth_clients::authorizing(&mut conn, id).await?
    };
    let Some(client) = client.filter(|c| c.is_enabled == 1) else {
        return Ok(None);
    };
    let uri = client.jwks_uri.unwrap_or_default();
    // An assertion refused for its claims needs no key.
    #[allow(clippy::cast_precision_loss, reason = "seconds since the epoch")]
    let now = unix_now() as f64;
    if uri.is_empty()
        || parsed
            .claims_hold(&client.client_id, token_url, now)
            .is_err()
    {
        return Ok(None);
    }
    if let Some(text) = KEY_SETS.kept(&uri, &parsed, Instant::now()) {
        return Ok(Some(Fetched { uri, text }));
    }
    fetched(pool, &client.client_id, uri).await
}

/// Fetch `uri`, checked again as at registration.
async fn fetched(pool: &PgPool, client_id: &str, uri: String) -> Result<Option<Fetched>, Failure> {
    let Some(_slot) = KEY_SETS.slot(client_id) else {
        tracing::warn!(
            client_id,
            "too many fetches of the client's key set at once"
        );
        return Ok(None);
    };
    let _any = ALL_FETCHES.acquire().await?;
    let addresses = match jwks_uri_addresses(&uri).await {
        Ok(addresses) => addresses,
        Err(reason) => {
            tracing::error!(client_id, %reason, "Rejected persisted jwks_uri as unsafe outbound target");
            let mut conn = pool.acquire().await?;
            openemr_db::audit::new_event(
                &mut conn,
                "oauth-jwks-uri-rejected",
                "",
                "",
                false,
                &format!("jwks_uri rejected at read path for client_id={client_id}: {reason}"),
            )
            .await?;
            return Ok(None);
        }
    };
    match jwks_fetch::fetch(&uri, &addresses).await {
        Ok(body) => {
            let text: Arc<str> = String::from_utf8_lossy(&body).into();
            KEY_SETS.keep(&uri, &text, Instant::now());
            Ok(Some(Fetched { uri, text }))
        }
        Err(reason) => {
            tracing::error!(client_id, %reason, "Failed to retrieve the client's key set");
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naming(kid: Option<&str>) -> Assertion {
        use base64::Engine as _;
        let part = |v: &serde_json::Value| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string())
        };
        let header = match kid {
            Some(kid) => serde_json::json!({"alg": "RS384", "kid": kid}),
            None => serde_json::json!({"alg": "RS384"}),
        };
        let jwt = format!("{}.{}.c2ln", part(&header), part(&serde_json::json!({})));
        assertion::parse(&jwt).expect("parses")
    }

    /// `AC4.117`: kept five minutes, and only for a key it holds.
    #[test]
    fn a_key_set_is_kept_while_it_has_the_key() {
        let sets = KeySets::default();
        let text: Arc<str> = r#"{"keys":[{"kty":"RSA","kid":"a"}]}"#.into();
        let start = Instant::now();
        sets.keep("https://c.example/jwks", &text, start);
        let kept = |kid, at| sets.kept("https://c.example/jwks", &naming(kid), at);
        assert_eq!(kept(Some("a"), start), Some(Arc::clone(&text)));
        assert_eq!(kept(Some("b"), start), None, "a new key");
        assert_eq!(kept(None, start), None, "no key named");
        assert_eq!(kept(Some("a"), start + KEPT), None, "old");
        assert_eq!(
            sets.kept("https://d.example/jwks", &naming(Some("a")), start),
            None
        );
    }

    #[test]
    fn a_client_has_two_fetches_at_once() {
        let sets = KeySets::default();
        let first = sets.slot("a");
        let second = sets.slot("a");
        assert!(first.is_some() && second.is_some() && sets.slot("a").is_none());
        assert!(sets.slot("b").is_some(), "another client's own");
        drop(first);
        assert!(sets.slot("a").is_some());
    }
}
