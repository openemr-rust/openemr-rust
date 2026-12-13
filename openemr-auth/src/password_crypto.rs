//! OpenEMR's `PasswordBasedCrypto` (`AC4.68`): a value encrypted under a
//! password instead of the site's keys. OpenEMR's installer writes the first
//! user's TOTP secret this way, under the user's password hash, and the
//! first TOTP check moves it to the site's keys (`AC4.69`).
//!
//! Current layout (versions 4 to 7): the three-digit version prefix, then
//! base64 of `salt (32) ‖ HMAC-SHA-384 (48) ‖ IV (16) ‖ AES-256-CBC`. The
//! keys come from `PBKDF2-HMAC-SHA-384(password, salt, 100000, 32)`, then
//! HKDF-SHA-384 with the salt and the infos `aes-256-encryption` and
//! `sha-384-authentication`. The HMAC covers `IV ‖ ciphertext`.

use aes::Aes256;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest as _, Sha256, Sha384};

use crate::cryptogen::{CURRENT_VERSION, CryptoError, version_of};

const SALT_LENGTH: usize = 32;
const IV_LENGTH: usize = 16;
const BLOCK: usize = 16;
const HMAC_LENGTH: usize = 48;
const V2_HMAC_LENGTH: usize = 32;
/// `PasswordBasedCrypto::PBKDF2_ITERATIONS`.
pub const PBKDF2_ITERATIONS: u32 = 100_000;

/// The encryption and authentication keys for `password` and `salt`
/// (`deriveKeys`).
fn derive(password: &[u8], salt: &[u8]) -> ([u8; 32], [u8; 32]) {
    let mut pre = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha384>(password, salt, PBKDF2_ITERATIONS, &mut pre);
    let hkdf = Hkdf::<Sha384>::new(Some(salt), &pre);
    let mut encryption = [0u8; 32];
    let mut authentication = [0u8; 32];
    // 32 bytes is far below HKDF-SHA-384's limit, so these cannot fail.
    let _ = hkdf.expand(b"aes-256-encryption", &mut encryption);
    let _ = hkdf.expand(b"sha-384-authentication", &mut authentication);
    (encryption, authentication)
}

/// Encrypt `plaintext` under `password` as `PasswordBasedCrypto::encrypt`
/// does, with a random salt and IV, under the current version.
///
/// # Errors
///
/// `Random` when the system has no randomness.
pub fn encrypt(plaintext: &[u8], password: &str) -> Result<String, CryptoError> {
    let mut salt = [0u8; SALT_LENGTH];
    let mut iv = [0u8; IV_LENGTH];
    getrandom::fill(&mut salt).map_err(|_| CryptoError::Random)?;
    getrandom::fill(&mut iv).map_err(|_| CryptoError::Random)?;
    Ok(encrypt_with(plaintext, password, salt, iv))
}

/// `encrypt` with a given salt and IV, for tests against OpenEMR's output.
#[must_use]
pub fn encrypt_with(
    plaintext: &[u8],
    password: &str,
    salt: [u8; SALT_LENGTH],
    iv: [u8; IV_LENGTH],
) -> String {
    let (encryption, authentication) = derive(password.as_bytes(), &salt);
    let ciphertext = cbc::Encryptor::<Aes256>::new(&encryption.into(), &iv.into())
        .encrypt_padded_vec::<Pkcs7>(plaintext);
    let mut mac = <Hmac<Sha384> as KeyInit>::new_from_slice(&authentication)
        .unwrap_or_else(|_| unreachable!("HMAC takes any key length"));
    mac.update(&iv);
    mac.update(&ciphertext);
    let mut out = Vec::with_capacity(SALT_LENGTH + HMAC_LENGTH + IV_LENGTH + ciphertext.len());
    out.extend_from_slice(&salt);
    out.extend_from_slice(&mac.finalize().into_bytes());
    out.extend_from_slice(&iv);
    out.extend_from_slice(&ciphertext);
    format!("{CURRENT_VERSION:03}{}", STANDARD.encode(out))
}

/// Decrypt a value written under `password`, as
/// `PasswordBasedCrypto::decrypt` does: versions 2 and 3 use the SHA-256 of
/// the password as both keys and HMAC-SHA-256; versions 4 to 7 the derived
/// keys. **Differs from OpenEMR:** version 1, which has no HMAC, is refused,
/// as `cryptogen::decrypt` refuses it.
///
/// # Errors
///
/// `NotStandard` without a version prefix, `Unsupported(1)`, `Malformed`
/// for bad base64, a short payload, or bad padding, `Authentication` when
/// the HMAC does not match (the wrong password, or a changed value).
pub fn decrypt(value: &str, password: &str) -> Result<Vec<u8>, CryptoError> {
    let version = version_of(value)?;
    let payload = STANDARD
        .decode(&value[3..])
        .map_err(|_| CryptoError::Malformed)?;
    let (encryption, iv, ciphertext) = match version {
        1 => return Err(CryptoError::Unsupported(1)),
        2 | 3 => {
            if payload.len() < V2_HMAC_LENGTH + IV_LENGTH + BLOCK {
                return Err(CryptoError::Malformed);
            }
            let key: [u8; 32] = Sha256::digest(password.as_bytes()).into();
            let (mac, rest) = payload.split_at(V2_HMAC_LENGTH);
            let mut check = <Hmac<Sha256> as KeyInit>::new_from_slice(&key)
                .unwrap_or_else(|_| unreachable!("HMAC takes any key length"));
            check.update(rest);
            check
                .verify_slice(mac)
                .map_err(|_| CryptoError::Authentication)?;
            let (iv, ciphertext) = rest.split_at(IV_LENGTH);
            (key, iv.to_vec(), ciphertext.to_vec())
        }
        _ => {
            if payload.len() < SALT_LENGTH + HMAC_LENGTH + IV_LENGTH + BLOCK {
                return Err(CryptoError::Malformed);
            }
            let (salt, rest) = payload.split_at(SALT_LENGTH);
            let (encryption, authentication) = derive(password.as_bytes(), salt);
            let (mac, rest) = rest.split_at(HMAC_LENGTH);
            let mut check = <Hmac<Sha384> as KeyInit>::new_from_slice(&authentication)
                .unwrap_or_else(|_| unreachable!("HMAC takes any key length"));
            check.update(rest);
            check
                .verify_slice(mac)
                .map_err(|_| CryptoError::Authentication)?;
            let (iv, ciphertext) = rest.split_at(IV_LENGTH);
            (encryption, iv.to_vec(), ciphertext.to_vec())
        }
    };
    cbc::Decryptor::<Aes256>::new_from_slices(&encryption, &iv)
        .map_err(|_| CryptoError::KeyLength)?
        .decrypt_padded_vec::<Pkcs7>(&ciphertext)
        .map_err(|_| CryptoError::Malformed)
}

/// Properties over random input (the `tasks.md` "Fuzzing" item).
#[cfg(test)]
mod properties {
    use super::{decrypt, encrypt};
    use proptest::prelude::*;

    proptest! {
        // Each case runs PBKDF2, so few of them.
        #![proptest_config(ProptestConfig::with_cases(8))]

        #[test]
        fn a_value_reads_back_with_its_password_only(plaintext in prop::collection::vec(any::<u8>(), 0..48), password in ".{1,16}") {
            let value = encrypt(&plaintext, &password).expect("encrypts");
            prop_assert_eq!(decrypt(&value, &password), Ok(plaintext));
            let wrong = format!("{password}x");
            prop_assert!(decrypt(&value, &wrong).is_err());
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn any_value_is_read_without_a_panic(value in ".{0,40}|00[1-7][A-Za-z0-9+/=]{0,40}") {
            // Too short for a salt, an HMAC and an IV: refused before PBKDF2.
            prop_assert!(decrypt(&value, "p").is_err());
        }
    }
}
