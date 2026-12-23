//! `PasswordBasedCrypto` against OpenEMR 8.6.0's own class under PHP 8.6
//! (`AC4.68`); the values come from `fixtures/password-crypto-golden.php`.

use openemr_auth::cryptogen::CryptoError;
use openemr_auth::password_crypto::{decrypt, encrypt, encrypt_with};

const HASH: &str = "$2y$12$abcdefghijklmnopqrstuuJ8yS3QG0n8ZbXyzZ3m5bE0V3k1d2e3W";
/// OpenEMR's class: a TOTP secret under a password hash.
const SECRET: &str = "007ZaRTPFMhxrZ7YX441ouo5sImegTWMrZjCnYMU4RYsTmBD3LmfAhSF30c9K292EFrrSrzDgB6tTAJxOzPFBqsWxoiBmRJpl0YLcdxCPSGobKFlJaqq7BvxXDrwftwyIPw2q2xehTsJ33L3AYfm3Lz6ZpqE3khNaUF4NLulhzS3SU=";
/// OpenEMR's class: an empty string.
const EMPTY: &str = "007lPKJPq9evNpbl4QZsj1H+q8HgF5e/Moowc2aQCJpqgu1q16zFl1+vhy1HwiQTiEEvbira0om0CIg6YBwoCftG+okdsPIEGpWtwZadZm3tgNQu+1vdmoV16rsm4eO9r7jaR8e1wVRMpNRC8oswKdmWQ==";
/// Version 3, as `decryptV2V3` reads it.
const V3: &str =
    "00374l+t+uq5gy9uG0a2O2LjTwMoUXDaaHyF/mPKkRNbkgHBwcHBwcHBwcHBwcHBwcHI8Bqt65UJF6IXcq0ePwgyA==";
/// Salt 0x01 × 32 and IV 0x02 × 16, by `deriveKeys`' steps in PHP.
const FIXED: &str = "007AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQHPGXVu0W6TeE1HbJgqq2W52hiY+hthXD6JO0nezlJqVySSRAtYY4uW6bI23mfClH4CAgICAgICAgICAgICAgICRkMX0kOX4sxBQV5+jpJarNOkngwoEvpw34I3wxgz2l0=";

#[test]
fn values_openemr_made_decrypt() {
    assert_eq!(decrypt(SECRET, HASH).expect("secret"), b"JBSWY3DPEHPK3PXP");
    assert_eq!(decrypt(EMPTY, "pass-Word-1").expect("empty"), b"");
    assert_eq!(
        decrypt(V3, "pass-Word-1").expect("v3"),
        "caf\u{e9}".as_bytes()
    );
}

#[test]
fn encryption_is_byte_for_byte_openemrs() {
    assert_eq!(
        encrypt_with(b"JBSWY3DPEHPK3PXP", "pass-Word-1", [1; 32], [2; 16]),
        FIXED
    );
    let made = encrypt(b"JBSWY3DPEHPK3PXP", HASH).expect("encrypt");
    // For the reverse check: php fixtures/password-crypto-golden.php <src> <value> <hash>.
    eprintln!("made: {made}");
    assert!(
        made.starts_with("007") && made != SECRET,
        "a fresh salt and IV"
    );
    assert_eq!(
        decrypt(&made, HASH).expect("round trip"),
        b"JBSWY3DPEHPK3PXP"
    );
}

#[test]
fn wrong_passwords_changes_and_old_versions_are_refused() {
    assert_eq!(
        decrypt(SECRET, "not-the-hash"),
        Err(CryptoError::Authentication)
    );
    assert_eq!(
        decrypt(V3, "not-the-password"),
        Err(CryptoError::Authentication)
    );
    let mut changed = SECRET.to_owned();
    changed.replace_range(40..41, if &SECRET[40..41] == "A" { "B" } else { "A" });
    assert_eq!(decrypt(&changed, HASH), Err(CryptoError::Authentication));
    assert_eq!(decrypt("001AAAA", HASH), Err(CryptoError::Unsupported(1)));
    assert_eq!(decrypt("007AAAA", HASH), Err(CryptoError::Malformed));
    // 50 bytes are too few for version 3 (64), and 100 for version 7 (112).
    let v3 = format!("003{}AAA=", "A".repeat(64));
    assert_eq!(decrypt(&v3, HASH), Err(CryptoError::Malformed));
    let v7 = format!("007{}AA==", "A".repeat(132));
    assert_eq!(decrypt(&v7, HASH), Err(CryptoError::Malformed));
    assert_eq!(decrypt("plain", HASH), Err(CryptoError::NotStandard));
}
