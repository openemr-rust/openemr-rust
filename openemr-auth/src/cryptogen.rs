//! OpenEMR's `CryptoGen` value format (AC4.56): the encrypted values it
//! stores in the database, such as TOTP secrets, and the drive key files.
//!
//! A value is a three-digit key version, then base64 of an HMAC, the IV, and
//! the AES-256-CBC ciphertext (PKCS#7). Versions 4 to 7 use HMAC-SHA-384;
//! 2 and 3 use HMAC-SHA-256. Version 1, with no HMAC, is not read: it was
//! replaced in OpenEMR 5.0.1 and an unauthenticated value is refused.

use aes::Aes256;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Sha256, Sha384};

/// The key version OpenEMR 8.6.0 writes (`KeyVersion::CURRENT`).
pub const CURRENT_VERSION: u8 = 7;

const IV_LENGTH: usize = 16;

/// Why a value could not be read or written. The messages name no key and
/// no value.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CryptoError {
    /// No three-digit prefix naming a known key version.
    #[error("not a CryptoGen value")]
    NotStandard,
    /// A version this crate refuses to read (1).
    #[error("unsupported key version {0}")]
    Unsupported(u8),
    /// The base64 or the layout is wrong.
    #[error("malformed CryptoGen value")]
    Malformed,
    /// The HMAC does not match: the wrong keys, or a changed value.
    #[error("CryptoGen value failed authentication")]
    Authentication,
    /// A key is not 32 bytes.
    #[error("CryptoGen key is not 32 bytes")]
    KeyLength,
    /// No random IV could be had.
    #[error("no randomness for the IV")]
    Random,
}

/// The two keys of one key version: `a` encrypts, `b` authenticates
/// (`<version>a` and `<version>b` in OpenEMR).
#[derive(Clone)]
pub struct KeyPair {
    /// The AES-256 key.
    pub encryption: Vec<u8>,
    /// The HMAC key.
    pub authentication: Vec<u8>,
}

impl std::fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyPair(..)")
    }
}

/// The version a value's prefix names, as `KeyVersion::fromPrefix` reads
/// it: three ASCII digits, a version from 1 to 7.
///
/// # Errors
///
/// `NotStandard` when there is no such prefix.
pub fn version_of(value: &str) -> Result<u8, CryptoError> {
    let prefix = value.as_bytes().get(..3).ok_or(CryptoError::NotStandard)?;
    if !prefix.iter().all(u8::is_ascii_digit) {
        return Err(CryptoError::NotStandard);
    }
    let version = prefix
        .iter()
        .fold(0u16, |n, d| n * 10 + u16::from(d - b'0'));
    u8::try_from(version)
        .ok()
        .filter(|v| (1..=CURRENT_VERSION).contains(v))
        .ok_or(CryptoError::NotStandard)
}

/// Whether a value carries a version prefix (`cryptCheckStandard`); one that
/// does not is stored in the clear, and `decryptFromDatabase` returns it as
/// it is.
#[must_use]
pub fn is_standard(value: &str) -> bool {
    version_of(value).is_ok()
}

/// Read a value written under `keys`, which must be the keys of the version
/// the value names (`decryptStandard`). An empty value reads as empty.
///
/// # Errors
///
/// A `CryptoError` when the value is not a readable `CryptoGen` value or the
/// keys do not authenticate it.
pub fn decrypt(value: &str, keys: &KeyPair) -> Result<Vec<u8>, CryptoError> {
    if value.is_empty() {
        return Ok(Vec::new());
    }
    let version = version_of(value)?;
    let mac_length = match version {
        2 | 3 => 32,
        4..=7 => 48,
        other => return Err(CryptoError::Unsupported(other)),
    };
    let raw = STANDARD
        .decode(&value[3..])
        .map_err(|_| CryptoError::Malformed)?;
    if raw.len() < mac_length + IV_LENGTH {
        return Err(CryptoError::Malformed);
    }
    let (mac, rest) = raw.split_at(mac_length);
    let (iv, ciphertext) = rest.split_at(IV_LENGTH);
    let authentic = if mac_length == 48 {
        verify::<Hmac<Sha384>>(&keys.authentication, rest, mac)?
    } else {
        verify::<Hmac<Sha256>>(&keys.authentication, rest, mac)?
    };
    if !authentic {
        return Err(CryptoError::Authentication);
    }
    let cipher = cbc::Decryptor::<Aes256>::new_from_slices(&keys.encryption, iv)
        .map_err(|_| CryptoError::KeyLength)?;
    cipher
        .decrypt_padded_vec::<Pkcs7>(ciphertext)
        .map_err(|_| CryptoError::Malformed)
}

fn verify<M: Mac + KeyInit>(key: &[u8], data: &[u8], mac: &[u8]) -> Result<bool, CryptoError> {
    let mut check = <M as KeyInit>::new_from_slice(key).map_err(|_| CryptoError::KeyLength)?;
    check.update(data);
    Ok(check.verify_slice(mac).is_ok())
}

/// Write a value under the current version's keys with a random IV
/// (`encryptStandard`).
///
/// # Errors
///
/// `KeyLength` for a key that is not 32 bytes, `Random` when the system has
/// no randomness.
pub fn encrypt(plaintext: &[u8], keys: &KeyPair) -> Result<String, CryptoError> {
    let mut iv = [0u8; IV_LENGTH];
    getrandom::fill(&mut iv).map_err(|_| CryptoError::Random)?;
    encrypt_with_iv(plaintext, keys, iv)
}

/// `encrypt` with a given IV, for tests against OpenEMR's output.
///
/// # Errors
///
/// `KeyLength` for a key that is not 32 bytes.
pub fn encrypt_with_iv(
    plaintext: &[u8],
    keys: &KeyPair,
    iv: [u8; IV_LENGTH],
) -> Result<String, CryptoError> {
    let cipher = cbc::Encryptor::<Aes256>::new_from_slices(&keys.encryption, &iv)
        .map_err(|_| CryptoError::KeyLength)?;
    let ciphertext = cipher.encrypt_padded_vec::<Pkcs7>(plaintext);
    let mut mac = <Hmac<Sha384> as KeyInit>::new_from_slice(&keys.authentication)
        .map_err(|_| CryptoError::KeyLength)?;
    mac.update(&iv);
    mac.update(&ciphertext);
    let mut raw = mac.finalize().into_bytes().to_vec();
    raw.extend_from_slice(&iv);
    raw.extend_from_slice(&ciphertext);
    Ok(format!("{CURRENT_VERSION:03}{}", STANDARD.encode(raw)))
}

/// Properties over random input (the `tasks.md` "Fuzzing" item): a stored
/// value is read back from a database anyone with access could change.
#[cfg(test)]
mod properties {
    use super::{CURRENT_VERSION, CryptoError, KeyPair, decrypt, encrypt, version_of};
    use proptest::prelude::*;

    fn keys(seed: u8) -> KeyPair {
        KeyPair {
            encryption: vec![seed; 32],
            authentication: vec![seed.wrapping_add(1); 32],
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn a_value_reads_back(plaintext in prop::collection::vec(any::<u8>(), 0..64), seed in any::<u8>()) {
            let value = encrypt(&plaintext, &keys(seed)).expect("encrypts");
            prop_assert_eq!(version_of(&value), Ok(CURRENT_VERSION));
            prop_assert_eq!(decrypt(&value, &keys(seed)), Ok(plaintext));
        }

        #[test]
        fn a_changed_value_or_other_keys_are_refused(plaintext in prop::collection::vec(any::<u8>(), 1..32), at in any::<prop::sample::Index>(), seed in any::<u8>()) {
            let value = encrypt(&plaintext, &keys(seed)).expect("encrypts");
            prop_assert!(decrypt(&value, &keys(seed.wrapping_add(2))).is_err());
            // Change one character after the version, to another base64 one.
            let i = 3 + at.index(value.len() - 3);
            let swapped = if &value[i..=i] == "A" { "B" } else { "A" };
            let changed = format!("{}{swapped}{}", &value[..i], &value[i + 1..]);
            prop_assert!(decrypt(&changed, &keys(seed)).is_err());
        }

        #[test]
        fn any_value_is_read_without_a_panic(value in ".{0,80}|00[1-7][A-Za-z0-9+/=]{0,120}") {
            match decrypt(&value, &keys(7)) {
                Ok(plain) => prop_assert!(value.is_empty() && plain.is_empty()),
                Err(e) => prop_assert_ne!(e, CryptoError::Random),
            }
        }
    }
}
