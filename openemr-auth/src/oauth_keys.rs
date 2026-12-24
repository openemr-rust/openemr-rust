//! The OAuth 2 server's keys (`AC4.146`, `AC4.149`), in OpenEMR's
//! formats: an RSA 2048-bit signing key, its private half as encrypted
//! PKCS#8 PEM (PBES2: PBKDF2-HMAC-SHA-256 and AES-256-CBC, as OpenSSL
//! writes for `openssl_pkey_export`), its public half as SPKI PEM; the
//! passphrase; and `oauth2key`.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use rsa::pkcs1v15::{Signature, SigningKey, VerifyingKey};
use rsa::pkcs8::der::pem::PemLabel as _;
use rsa::pkcs8::der::zeroize::Zeroizing;
use rsa::pkcs8::pkcs5::pbes2;
use rsa::pkcs8::{
    DecodePrivateKey as _, DecodePublicKey as _, EncodePrivateKey as _, EncodePublicKey as _,
    EncryptedPrivateKeyInfoRef, LineEnding, PrivateKeyInfoRef,
};
use rsa::rand_core::{TryCryptoRng, TryRng};
use rsa::sha2::{Sha256, Sha384};
use rsa::signature::{SignatureEncoding as _, Signer as _, Verifier as _};
use rsa::traits::PublicKeyParts as _;
use rsa::{PrivateKey, PublicKey};

/// The key size OpenEMR makes.
pub const BITS: usize = 2048;

/// The passphrase's length and alphabet (`RandomGenUtils::produceRandomString`).
pub const PASSPHRASE_LEN: usize = 60;
const ALPHABET: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// Why a key could not be made or read. No message holds key material.
#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    /// The operating system's random source failed.
    #[error("the random source failed")]
    Random,
    /// The private key does not decrypt under the passphrase, or is not an
    /// RSA key.
    #[error("the private key could not be read")]
    Private,
    /// The public key is not an RSA SPKI PEM.
    #[error("the public key could not be read")]
    Public,
    /// The key could not be made or written.
    #[error("the key pair could not be made")]
    Make,
}

/// The operating system's random source, for the RSA and PKCS#5 crates.
struct OsRandom;

/// The random source failed.
#[derive(Debug, thiserror::Error)]
#[error("the operating system's random source failed")]
struct RandomFailed;

impl TryRng for OsRandom {
    type Error = RandomFailed;
    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        let mut bytes = [0u8; 4];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }
    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        let mut bytes = [0u8; 8];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }
    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        getrandom::fill(dst).map_err(|_| RandomFailed)
    }
}

impl TryCryptoRng for OsRandom {}

/// A new passphrase: 60 characters from `A-Z a-z 0-9`, each uniform.
///
/// # Errors
///
/// [`KeyError::Random`].
pub fn new_passphrase() -> Result<Zeroizing<String>, KeyError> {
    let mut out = Zeroizing::new(String::with_capacity(PASSPHRASE_LEN));
    let mut byte = [0u8; 1];
    while out.len() < PASSPHRASE_LEN {
        getrandom::fill(&mut byte).map_err(|_| KeyError::Random)?;
        // 248 = 4 × 62: rejecting the rest keeps every character equally likely.
        if byte[0] < 248 {
            out.push(char::from(ALPHABET[usize::from(byte[0] % 62)]));
        }
    }
    Ok(out)
}

/// A new `oauth2key`: 32 random bytes, base64. It is kept for the site and
/// encrypts nothing here (`AC4.147`).
///
/// # Errors
///
/// [`KeyError::Random`].
pub fn new_encryption_key() -> Result<Zeroizing<String>, KeyError> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    getrandom::fill(bytes.as_mut()).map_err(|_| KeyError::Random)?;
    Ok(Zeroizing::new(STANDARD.encode(bytes.as_ref())))
}

/// `bytes` random bytes as unpadded base64url (`HttpUtils::base64url_encode`,
/// `AC4.90`).
///
/// # Errors
///
/// [`KeyError::Random`].
pub fn random_token(bytes: usize) -> Result<String, KeyError> {
    let mut buffer = Zeroizing::new(vec![0u8; bytes]);
    getrandom::fill(&mut buffer).map_err(|_| KeyError::Random)?;
    Ok(URL_SAFE_NO_PAD.encode(&*buffer))
}

/// A new key pair as the two files hold it: the private key encrypted
/// under `passphrase`, and the public key.
///
/// # Errors
///
/// [`KeyError::Make`].
pub fn new_key_pair(passphrase: &str) -> Result<(Zeroizing<String>, String), KeyError> {
    let key = PrivateKey::new(&mut OsRandom, BITS).map_err(|_| KeyError::Make)?;
    let der = key.to_pkcs8_der().map_err(|_| KeyError::Make)?;
    let info = PrivateKeyInfoRef::try_from(der.as_bytes()).map_err(|_| KeyError::Make)?;
    let params = pbes2::Parameters::generate_pbkdf2(&mut OsRandom).map_err(|_| KeyError::Make)?;
    let encrypted = info
        .encrypt_with_params(params, passphrase.as_bytes())
        .map_err(|_| KeyError::Make)?;
    let private = encrypted
        .to_pem(EncryptedPrivateKeyInfoRef::PEM_LABEL, LineEnding::LF)
        .map_err(|_| KeyError::Make)?;
    let public = key
        .to_public_key()
        .to_public_key_pem(LineEnding::LF)
        .map_err(|_| KeyError::Make)?;
    Ok((private, public))
}

/// The signing key, from the private key file and its passphrase.
#[derive(Clone)]
pub struct Signer {
    key: SigningKey<Sha256>,
    rs384: SigningKey<Sha384>,
}

impl std::fmt::Debug for Signer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Signer(..)")
    }
}

impl Signer {
    /// Read the encrypted PKCS#8 PEM `private_pem` under `passphrase`.
    ///
    /// # Errors
    ///
    /// [`KeyError::Private`].
    pub fn from_encrypted_pem(private_pem: &str, passphrase: &str) -> Result<Self, KeyError> {
        let key = PrivateKey::from_pkcs8_encrypted_pem(private_pem, passphrase.as_bytes())
            .map_err(|_| KeyError::Private)?;
        Ok(Self {
            key: SigningKey::new(key.clone()),
            rs384: SigningKey::new(key),
        })
    }

    /// An RS256 (RSASSA-PKCS1-v1_5 with SHA-256) signature of `message`.
    #[must_use]
    pub fn sign_rs256(&self, message: &[u8]) -> Vec<u8> {
        self.key.sign(message).to_vec()
    }

    /// An RS384 (RSASSA-PKCS1-v1_5 with SHA-384) signature of `message`,
    /// as a client signs its assertion (`AC4.117`).
    #[must_use]
    pub fn sign_rs384(&self, message: &[u8]) -> Vec<u8> {
        self.rs384.sign(message).to_vec()
    }
}

/// A public key, read from SPKI PEM.
#[derive(Debug, Clone)]
pub struct Verifier {
    key: PublicKey,
}

impl Verifier {
    /// Read `public_pem`.
    ///
    /// # Errors
    ///
    /// [`KeyError::Public`].
    pub fn from_pem(public_pem: &str) -> Result<Self, KeyError> {
        let key = PublicKey::from_public_key_pem(public_pem).map_err(|_| KeyError::Public)?;
        Ok(Self { key })
    }

    /// The RSA key of a JSON Web Key's `n` and `e` (big-endian bytes).
    ///
    /// # Errors
    ///
    /// [`KeyError::Public`] when they make no usable RSA key.
    pub fn from_components(n: &[u8], e: &[u8]) -> Result<Self, KeyError> {
        let bits =
            |bytes: &[u8]| u32::try_from(bytes.len().max(8) * 8).map_err(|_| KeyError::Public);
        let n = rsa::BoxedUint::from_be_slice(n, bits(n)?).map_err(|_| KeyError::Public)?;
        let e = rsa::BoxedUint::from_be_slice(e, bits(e)?).map_err(|_| KeyError::Public)?;
        let key = PublicKey::new(n, e).map_err(|_| KeyError::Public)?;
        Ok(Self { key })
    }

    /// Whether `signature` is an RS256 signature of `message`.
    #[must_use]
    pub fn verify_rs256(&self, message: &[u8], signature: &[u8]) -> bool {
        Signature::try_from(signature).is_ok_and(|s| {
            VerifyingKey::<Sha256>::new(self.key.clone())
                .verify(message, &s)
                .is_ok()
        })
    }

    /// Whether `signature` is an RS384 signature of `message`.
    #[must_use]
    pub fn verify_rs384(&self, message: &[u8], signature: &[u8]) -> bool {
        Signature::try_from(signature).is_ok_and(|s| {
            VerifyingKey::<Sha384>::new(self.key.clone())
                .verify(message, &s)
                .is_ok()
        })
    }

    /// The JSON Web Key `AC4.149` serves: `kty`, `n`, `e` (base64url
    /// without padding, big-endian, no leading zeros), `use`.
    #[must_use]
    pub fn jwk(&self) -> serde_json::Value {
        serde_json::json!({
            "kty": "RSA",
            "n": URL_SAFE_NO_PAD.encode(self.key.n_bytes()),
            "e": URL_SAFE_NO_PAD.encode(self.key.e_bytes()),
            "use": "sig",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passphrases_are_sixty_alphanumerics() {
        let a = new_passphrase().expect("passphrase");
        let b = new_passphrase().expect("passphrase");
        assert_eq!(a.len(), PASSPHRASE_LEN);
        assert!(a.bytes().all(|c| c.is_ascii_alphanumeric()));
        assert_ne!(*a, *b);
    }

    #[test]
    fn encryption_keys_are_32_bytes_in_base64() {
        let key = new_encryption_key().expect("key");
        assert_eq!(STANDARD.decode(key.as_bytes()).expect("base64").len(), 32);
    }

    #[test]
    fn a_new_pair_reads_back_and_signs() {
        let (private, public) = new_key_pair("synthetic passphrase").expect("pair");
        assert!(private.starts_with("-----BEGIN ENCRYPTED PRIVATE KEY-----"));
        let signer = Signer::from_encrypted_pem(&private, "synthetic passphrase").expect("signer");
        let verifier = Verifier::from_pem(&public).expect("verifier");
        let signature = signer.sign_rs256(b"message");
        assert!(verifier.verify_rs256(b"message", &signature));
        assert!(!verifier.verify_rs256(b"other", &signature));
        assert!(!verifier.verify_rs384(b"message", &signature));
        assert!(matches!(
            Signer::from_encrypted_pem(&private, "wrong"),
            Err(KeyError::Private)
        ));
    }
}
