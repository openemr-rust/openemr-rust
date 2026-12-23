//! TOTP codes as OpenEMR checks them (AC4.58): RFC 6238 with HMAC-SHA-1,
//! six digits, 30-second steps, through `RobThree\TwoFactorAuth::verifyCode`
//! with a discrepancy of one step.
//!
//! ```
//! use openemr_auth::totp;
//!
//! // RFC 6238's SHA-1 test key, "12345678901234567890", in base32.
//! let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
//! let key = totp::base32_decode(secret).unwrap();
//! assert_eq!(totp::code(&key, 1), "287082"); // 59 s after the epoch
//!
//! // A code is accepted one step either side; 0 means no match.
//! assert_eq!(totp::matched_step(secret, "287082", 59), 1);
//! assert_eq!(totp::matched_step(secret, "287082", 59 + 60), 0);
//! assert_eq!(totp::matched_step(secret, "000000", 59), 0);
//! ```

use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;

/// Seconds per step.
pub const PERIOD: u64 = 30;
/// Digits per code.
pub const DIGITS: u32 = 6;

const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Decode a secret as `RobThree` does: upper-case RFC 4648 letters and
/// digits, `=` ignored anywhere, trailing bits under a byte dropped. Any
/// other character, lower case included, makes it unreadable.
#[must_use]
pub fn base32_decode(secret: &str) -> Option<Vec<u8>> {
    let mut bits: u64 = 0;
    let mut count = 0u32;
    let mut out = Vec::with_capacity(secret.len() * 5 / 8);
    for &c in secret.as_bytes() {
        if c == b'=' {
            continue;
        }
        let value = BASE32.iter().position(|&d| d == c)?;
        bits = (bits << 5) | u64::try_from(value).ok()?;
        count += 5;
        if count >= 8 {
            count -= 8;
            out.push(u8::try_from((bits >> count) & 0xff).ok()?);
        }
    }
    Some(out)
}

/// The code for one step (`getCode`).
#[must_use]
pub fn code(key: &[u8], step: u64) -> String {
    let Ok(mut mac) = <Hmac<Sha1> as KeyInit>::new_from_slice(key) else {
        return String::new();
    };
    mac.update(&step.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let offset = usize::from(hash[hash.len() - 1] & 0x0f);
    let part = u32::from_be_bytes([
        hash[offset],
        hash[offset + 1],
        hash[offset + 2],
        hash[offset + 3],
    ]) & 0x7fff_ffff;
    format!("{:06}", part % 10u32.pow(DIGITS))
}

/// The step a code matches, one either side of `unix_seconds` allowed, or
/// 0 for none (`Totp::validateCodeAndGetSlice`). Every candidate is
/// computed and compared without an early exit, and the latest matching
/// step wins, as in `verifyCode`. An empty or `"0"` code, or an empty or
/// unreadable secret, matches nothing.
#[must_use]
pub fn matched_step(secret: &str, given: &str, unix_seconds: u64) -> u64 {
    if given.is_empty() || given == "0" || secret.is_empty() {
        return 0;
    }
    let Some(key) = base32_decode(secret) else {
        return 0;
    };
    let now = unix_seconds / PERIOD;
    let mut matched = 0;
    for step in [now.saturating_sub(1), now, now + 1] {
        if equal(code(&key, step).as_bytes(), given.as_bytes()) {
            matched = step;
        }
    }
    matched
}

/// A new secret as `RobThree`'s `createSecret(160)` makes it: 32 base32
/// characters, each from a random byte's low five bits, 160 bits in all.
///
/// # Errors
///
/// When the system has no randomness.
pub fn new_secret() -> Result<String, getrandom::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(bytes
        .iter()
        .map(|b| char::from(BASE32[usize::from(b & 31)]))
        .collect())
}

/// The `otpauth://` URI an authenticator app scans (`getQRText`), with
/// `rawurlencode`d parts: the label is the user name, the issuer
/// `OpenEMR`.
#[must_use]
pub fn otpauth_uri(issuer: &str, label: &str, secret: &str) -> String {
    format!(
        "otpauth://totp/{}?secret={}&issuer={}&period={PERIOD}&algorithm=SHA1&digits={DIGITS}",
        rawurlencode(label),
        rawurlencode(secret),
        rawurlencode(issuer)
    )
}

/// PHP's `rawurlencode`: RFC 3986 unreserved bytes kept, the rest `%XX`.
fn rawurlencode(value: &str) -> String {
    use std::fmt::Write as _;
    value.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
        out
    })
}

/// Compare in time that depends only on the lengths.
fn equal(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 6238 appendix B, SHA-1 key "12345678901234567890": the last six of
    /// each eight-digit code.
    #[test]
    fn rfc_6238_vectors() {
        let key = b"12345678901234567890";
        for (time, expected) in [
            (59u64, "287082"),
            (1_111_111_109, "081804"),
            (1_111_111_111, "050471"),
            (1_234_567_890, "005924"),
            (2_000_000_000, "279037"),
            (20_000_000_000, "353130"),
        ] {
            assert_eq!(code(key, time / PERIOD), expected, "{time}");
        }
    }

    #[test]
    fn new_secrets_are_32_base32_characters() {
        let a = new_secret().expect("secret");
        assert_eq!(a.len(), 32);
        assert_eq!(base32_decode(&a).map(|k| k.len()), Some(20));
        assert_ne!(a, new_secret().expect("secret"));
    }

    #[test]
    fn otpauth_uris_read_as_robthrees() {
        assert_eq!(
            otpauth_uri("OpenEMR", "dr o'neil@x", "JBSWY3DPEHPK3PXP"),
            "otpauth://totp/dr%20o%27neil%40x?secret=JBSWY3DPEHPK3PXP&issuer=OpenEMR&period=30&algorithm=SHA1&digits=6"
        );
    }

    #[test]
    fn secrets_decode_as_robthree_decodes_them() {
        // "12345678901234567890" in base32.
        assert_eq!(
            base32_decode("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ").as_deref(),
            Some(&b"12345678901234567890"[..])
        );
        assert_eq!(base32_decode("MZXW6===").as_deref(), Some(&b"foo"[..]));
        assert_eq!(base32_decode("").as_deref(), Some(&b""[..]));
        assert_eq!(base32_decode("mzxw6"), None);
        assert_eq!(base32_decode("MZXW1"), None);
    }

    #[test]
    fn one_step_either_side_and_the_latest_wins() {
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        let key = base32_decode(secret).expect("key");
        let now = 1_234_567_890;
        let step = now / PERIOD;
        assert_eq!(matched_step(secret, &code(&key, step), now), step);
        assert_eq!(matched_step(secret, &code(&key, step - 1), now), step - 1);
        assert_eq!(matched_step(secret, &code(&key, step + 1), now), step + 1);
        assert_eq!(matched_step(secret, &code(&key, step - 2), now), 0);
        assert_eq!(matched_step(secret, &code(&key, step + 2), now), 0);
        assert_eq!(matched_step(secret, "", now), 0);
        assert_eq!(matched_step("", &code(b"", step), now), 0, "no secret");
        assert_eq!(matched_step(secret, "0", now), 0);
        assert_eq!(matched_step("", &code(&key, step), now), 0);
        assert_eq!(
            matched_step(&secret.to_lowercase(), &code(&key, step), now),
            0
        );
        assert_eq!(
            matched_step(secret, &format!(" {}", code(&key, step)), now),
            0
        );
    }
}

/// Properties over random input (the `tasks.md` "Fuzzing" item): a secret
/// is read from the database and a code is typed by anyone.
#[cfg(test)]
mod properties {
    use super::{BASE32, PERIOD, base32_decode, code, matched_step};
    use proptest::prelude::*;

    fn encode(bytes: &[u8]) -> String {
        let (mut bits, mut count, mut out) = (0u64, 0u32, String::new());
        for &b in bytes {
            bits = (bits << 8) | u64::from(b);
            count += 8;
            while count >= 5 {
                count -= 5;
                out.push(char::from(
                    BASE32[usize::try_from((bits >> count) & 31).expect("small")],
                ));
            }
        }
        if count > 0 {
            out.push(char::from(
                BASE32[usize::try_from((bits << (5 - count)) & 31).expect("small")],
            ));
        }
        out
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn a_secret_decodes_to_its_bytes(bytes in prop::collection::vec(any::<u8>(), 0..40)) {
            prop_assert_eq!(base32_decode(&encode(&bytes)), Some(bytes));
        }

        #[test]
        fn the_current_code_matches_its_step(bytes in prop::collection::vec(any::<u8>(), 10..32), now in 60u64..4_000_000_000) {
            let secret = encode(&bytes);
            let step = now / PERIOD;
            let given = code(&bytes, step);
            prop_assert_eq!(given.len(), 6);
            prop_assert!(given.bytes().all(|b| b.is_ascii_digit()));
            let matched = matched_step(&secret, &given, now);
            // The latest matching step wins; a neighbour can share the code.
            prop_assert!(matched == step || matched == step + 1 && code(&bytes, step + 1) == given);
        }

        #[test]
        fn any_secret_and_code_are_read_without_a_panic(secret in ".{0,40}|[A-Z2-7=]{0,40}", given in ".{0,8}|[0-9]{6}", now in any::<u64>()) {
            let _ = matched_step(&secret, &given, now);
        }
    }
}
