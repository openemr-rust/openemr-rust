//! OpenEMR's U2F security keys (AC4.67), as `yubico/u2flib-server`
//! registers and checks them, answered through WebAuthn.
//!
//! Browsers no longer have the U2F JavaScript API OpenEMR's pages call. A key
//! registered through it still answers WebAuthn `navigator.credentials.get`
//! with the `appid` extension set to OpenEMR's app id: the authenticator then
//! signs `sha256(appId) ‖ flags ‖ counter ‖ sha256(clientDataJSON)`, which is
//! the very layout `doAuthenticate` checks. So the registrations OpenEMR
//! stored are used as they are.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// A registration as OpenEMR keeps it in `login_mfa_registrations.var1`: the
/// JSON of u2flib's `Registration`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Registration {
    /// The credential id, base64url without padding.
    pub key_handle: String,
    /// The 65-byte uncompressed P-256 point, base64.
    pub public_key: String,
    /// The attestation certificate, base64; not checked, as in OpenEMR.
    #[serde(default)]
    pub certificate: String,
    /// The highest signature counter seen; `-1` before the first.
    pub counter: i64,
}

impl Registration {
    /// The JSON PHP's `json_encode` writes for it: these fields in this
    /// order, with `/` escaped as `\/`.
    #[must_use]
    pub fn to_php_json(&self) -> String {
        serde_json::to_string(self)
            .unwrap_or_default()
            .replace('/', "\\/")
    }
}

/// Why an answer is refused.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum U2fError {
    /// A field is not base64url, or the client data is not the JSON wanted.
    #[error("Malformed response")]
    Malformed,
    /// `type` is not `webauthn.get`.
    #[error("ClientData type is invalid")]
    BadType,
    /// The challenge is not the one given out.
    #[error("No matching request found")]
    NoMatchingRequest,
    /// The page is not at the app id's origin.
    #[error("App ID does not match the origin")]
    NoMatchingOrigin,
    /// The authenticator signed for another app id or relying party.
    #[error("App ID does not match the signed data")]
    WrongApplication,
    /// The stored public key does not decode.
    #[error("Decoding of public key failed")]
    PublicKey,
    /// The signature does not verify.
    #[error("Error when verifying signature")]
    Signature,
    /// The user did not touch the key.
    #[error("User presence byte value is invalid")]
    UserPresence,
    /// The counter did not move on: a cloned key, or a replay.
    #[error("Counter too low.")]
    CounterTooLow,
}

/// What a browser sends back from `navigator.credentials.get`, each field
/// base64url.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Assertion {
    /// The credential id: the registration's `keyHandle`.
    pub key_handle: String,
    /// `response.clientDataJSON`.
    pub client_data_json: String,
    /// `response.authenticatorData`.
    pub authenticator_data: String,
    /// `response.signature`, DER.
    pub signature: String,
}

#[derive(Deserialize)]
struct ClientData {
    #[serde(rename = "type")]
    kind: String,
    challenge: String,
    origin: String,
}

fn b64url(value: &str) -> Result<Vec<u8>, U2fError> {
    URL_SAFE_NO_PAD
        .decode(value.trim_end_matches('='))
        .map_err(|_| U2fError::Malformed)
}

/// Check `assertion` against `registration` for `app_id` (OpenEMR's
/// `"https://" . HTTP_HOST`, also the page's origin) and the `challenge`
/// given out. On success the registration carries the new counter.
///
/// # Errors
///
/// [`U2fError`], each case as `doAuthenticate` refuses it.
pub fn verify(
    registration: &Registration,
    app_id: &str,
    challenge: &[u8],
    assertion: &Assertion,
) -> Result<Registration, U2fError> {
    let client_data = b64url(&assertion.client_data_json)?;
    let parsed: ClientData =
        serde_json::from_slice(&client_data).map_err(|_| U2fError::Malformed)?;
    if parsed.kind != "webauthn.get" {
        return Err(U2fError::BadType);
    }
    if b64url(&parsed.challenge)? != challenge {
        return Err(U2fError::NoMatchingRequest);
    }
    if parsed.origin != app_id {
        return Err(U2fError::NoMatchingOrigin);
    }
    let authenticator_data = b64url(&assertion.authenticator_data)?;
    if authenticator_data.len() < 37 {
        return Err(U2fError::Malformed);
    }
    if authenticator_data[..32] != Sha256::digest(app_id.as_bytes())[..] {
        return Err(U2fError::WrongApplication);
    }
    let signature = b64url(&assertion.signature)?;
    let counter = check_signature(registration, &authenticator_data, &client_data, &signature)?;
    Ok(Registration {
        counter,
        ..registration.clone()
    })
}

/// The signature check `doAuthenticate` makes, given the 37 or more bytes
/// the key signed before the client data hash (for U2F, `sha256(appId) ‖
/// flags ‖ counter`): the counter it carries when it verifies, user
/// presence is set, and the counter has moved on.
///
/// # Errors
///
/// [`U2fError::PublicKey`], [`U2fError::Signature`],
/// [`U2fError::UserPresence`], [`U2fError::CounterTooLow`].
pub fn check_signature(
    registration: &Registration,
    signed_prefix: &[u8],
    client_data: &[u8],
    der_signature: &[u8],
) -> Result<i64, U2fError> {
    let point = STANDARD
        .decode(&registration.public_key)
        .or_else(|_| b64url(&registration.public_key))
        .map_err(|_| U2fError::PublicKey)?;
    let key = VerifyingKey::from_sec1_bytes(&point).map_err(|_| U2fError::PublicKey)?;
    let signature = Signature::from_der(der_signature).map_err(|_| U2fError::Signature)?;
    let mut message = signed_prefix.to_vec();
    message.extend_from_slice(&Sha256::digest(client_data));
    key.verify(&message, &signature)
        .map_err(|_| U2fError::Signature)?;
    let Some((&flags, rest)) = signed_prefix.get(32..).and_then(<[u8]>::split_first) else {
        return Err(U2fError::Signature);
    };
    if flags & 0x01 == 0 {
        return Err(U2fError::UserPresence);
    }
    let counter = rest
        .get(..4)
        .and_then(|b| <[u8; 4]>::try_from(b).ok())
        .map_or(0, u32::from_be_bytes);
    let counter = i64::from(counter);
    if counter > registration.counter {
        Ok(counter)
    } else {
        Err(U2fError::CounterTooLow)
    }
}

/// A new challenge: 32 random bytes, as u2flib's `createChallenge`.
///
/// # Errors
///
/// When the operating system gives no random bytes.
pub fn new_challenge() -> Result<[u8; 32], getrandom::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::SigningKey;
    use p256::ecdsa::signature::Signer as _;

    const APP_ID: &str = "https://emr.example.test";
    const CHALLENGE: [u8; 32] = [7; 32];

    fn key() -> SigningKey {
        SigningKey::from_slice(&[0x42; 32]).expect("key")
    }

    fn registration(counter: i64) -> Registration {
        let point = key().verifying_key().to_sec1_point(false);
        Registration {
            key_handle: URL_SAFE_NO_PAD.encode(b"handle/1"),
            public_key: STANDARD.encode(point.as_bytes()),
            certificate: String::new(),
            counter,
        }
    }

    fn assertion(
        app_id_signed: &str,
        origin: &str,
        kind: &str,
        flags: u8,
        counter: u32,
    ) -> Assertion {
        let client = format!(
            r#"{{"type":"{kind}","challenge":"{}","origin":"{origin}","crossOrigin":false}}"#,
            URL_SAFE_NO_PAD.encode(CHALLENGE)
        );
        let mut data = Sha256::digest(app_id_signed.as_bytes()).to_vec();
        data.push(flags);
        data.extend_from_slice(&counter.to_be_bytes());
        let mut message = data.clone();
        message.extend_from_slice(&Sha256::digest(client.as_bytes()));
        let signature: Signature = key().sign(&message);
        Assertion {
            key_handle: registration(0).key_handle,
            client_data_json: URL_SAFE_NO_PAD.encode(client),
            authenticator_data: URL_SAFE_NO_PAD.encode(data),
            signature: URL_SAFE_NO_PAD.encode(signature.to_der().as_bytes()),
        }
    }

    #[test]
    fn a_good_answer_moves_the_counter_on() {
        let answer = assertion(APP_ID, APP_ID, "webauthn.get", 0x01, 9);
        let updated = verify(&registration(-1), APP_ID, &CHALLENGE, &answer).expect("verified");
        assert_eq!(updated.counter, 9);
        assert_eq!(
            verify(&updated, APP_ID, &CHALLENGE, &answer),
            Err(U2fError::CounterTooLow)
        );
    }

    #[test]
    fn each_refusal_is_doauthenticates() {
        let ok = |a: &Assertion| verify(&registration(3), APP_ID, &CHALLENGE, a);
        assert_eq!(
            ok(&assertion(APP_ID, APP_ID, "webauthn.create", 1, 9)),
            Err(U2fError::BadType)
        );
        assert_eq!(
            ok(&assertion(
                APP_ID,
                "https://evil.test",
                "webauthn.get",
                1,
                9
            )),
            Err(U2fError::NoMatchingOrigin)
        );
        assert_eq!(
            ok(&assertion("emr.example.test", APP_ID, "webauthn.get", 1, 9)),
            Err(U2fError::WrongApplication)
        );
        assert_eq!(
            ok(&assertion(APP_ID, APP_ID, "webauthn.get", 0, 9)),
            Err(U2fError::UserPresence)
        );
        assert_eq!(
            ok(&assertion(APP_ID, APP_ID, "webauthn.get", 1, 3)),
            Err(U2fError::CounterTooLow)
        );
        assert_eq!(
            verify(
                &registration(3),
                APP_ID,
                &[8; 32],
                &assertion(APP_ID, APP_ID, "webauthn.get", 1, 9)
            ),
            Err(U2fError::NoMatchingRequest)
        );
        let mut forged = assertion(APP_ID, APP_ID, "webauthn.get", 1, 9);
        let mut data = URL_SAFE_NO_PAD
            .decode(&forged.authenticator_data)
            .expect("data");
        data[36] = 10;
        forged.authenticator_data = URL_SAFE_NO_PAD.encode(data);
        assert_eq!(ok(&forged), Err(U2fError::Signature));
        let mut short = assertion(APP_ID, APP_ID, "webauthn.get", 1, 9);
        short.authenticator_data = URL_SAFE_NO_PAD.encode([0; 20]);
        assert_eq!(ok(&short), Err(U2fError::Malformed));
    }

    #[test]
    fn each_challenge_is_new() {
        let (a, b) = (new_challenge(), new_challenge());
        assert_ne!(a.expect("random"), b.expect("random"));
    }

    #[test]
    fn registrations_round_trip_as_php_writes_them() {
        let stored = r#"{"keyHandle":"aGFuZGxlLzE","publicKey":"BAb\/x+==","certificate":"MII\/","counter":12}"#;
        let parsed: Registration = serde_json::from_str(stored).expect("json");
        assert_eq!(parsed.public_key, "BAb/x+==");
        assert_eq!(parsed.to_php_json(), stored);
    }
}

/// Properties over random input (the `tasks.md` "Fuzzing" item): a key's
/// answer comes from the browser.
#[cfg(test)]
mod properties {
    use super::{Assertion, Registration, verify};
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn a_made_up_answer_is_refused(
            client in ".{0,40}|[A-Za-z0-9_-]{0,80}",
            data in "[A-Za-z0-9_-]{0,80}",
            signature in "[A-Za-z0-9_-]{0,100}",
            public_key in "[A-Za-z0-9+/=]{0,90}",
        ) {
            let registration = Registration {
                key_handle: "k".to_owned(),
                public_key,
                certificate: String::new(),
                counter: -1,
            };
            let assertion = Assertion {
                key_handle: "k".to_owned(),
                client_data_json: client,
                authenticator_data: data,
                signature,
            };
            prop_assert!(verify(&registration, "https://emr.example", &[7; 32], &assertion).is_err());
        }
    }
}
