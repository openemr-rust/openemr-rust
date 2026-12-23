//! OpenEMR's `CryptoGen` values (AC4.56), against output of OpenEMR's own
//! algorithm made with PHP 8 `openssl_encrypt` and `hash_hmac`: keys
//! 0x11 x 32 and 0x22 x 32, IV 0x33 x 16.

use openemr_auth::cryptogen::{
    CryptoError, KeyPair, decrypt, encrypt, encrypt_with_iv, is_standard, version_of,
};

fn keys() -> KeyPair {
    KeyPair {
        encryption: vec![0x11; 32],
        authentication: vec![0x22; 32],
    }
}

/// (plaintext, PHP's value)
const GOLDEN: [(&str, &str); 3] = [
    (
        "",
        "007+39apdFskjS8/VJ2XxzCacKYeM38c2W/vsUA2X0LDVfXqbTG8fceyNVcvzqYS8klMzMzMzMzMzMzMzMzMzMzM3YHuqrzBkdBqtcT66mRLcg=",
    ),
    (
        "JBSWY3DPEHPK3PXP",
        "0076SffzljSXH2RjrBjg7Q7iQYu+DquPbeEX12irLr2c28vjm3hZMuK5E6Jbh8UQZyWMzMzMzMzMzMzMzMzMzMzM6MFMPIqOBy/In65aMacuII95hgWSfqI9eP1SPWfMLq0",
    ),
    (
        "éééééééééééééééééééé",
        "007ElrqFyBP7zVnQez3k96UO4G9dY3ZsRaUx+XPkYJIKEEb7fisOiHqu4jLZuchhDNKMzMzMzMzMzMzMzMzMzMzM010qHT20UMv9aErsrOCzRkq4v/2HCgJBn70NcM6fprRB40jSWzhHo1eXE4bOhxrzw==",
    ),
];

const VERSION_3: &str =
    "003RA28Gut9gch9Wxj/NoZ1G3oyFUPeqMTLLnyga0sPzlUzMzMzMzMzMzMzMzMzMzMzXR/LYG1UGwBpolpvfZe3+w==";

#[test]
fn values_match_openemrs_byte_for_byte() {
    for (plain, php) in GOLDEN {
        assert_eq!(
            encrypt_with_iv(plain.as_bytes(), &keys(), [0x33; 16]).expect("encrypt"),
            php
        );
        assert_eq!(decrypt(php, &keys()).expect("decrypt"), plain.as_bytes());
    }
}

#[test]
fn version_three_values_still_read() {
    assert_eq!(
        decrypt(VERSION_3, &keys()).expect("decrypt"),
        b"legacy secret"
    );
}

#[test]
fn a_changed_value_or_wrong_key_is_refused() {
    let value = encrypt(b"JBSWY3DPEHPK3PXP", &keys()).expect("encrypt");
    assert!(value.starts_with("007"));
    assert_eq!(
        decrypt(&value, &keys()).expect("round trip"),
        b"JBSWY3DPEHPK3PXP"
    );
    let other = KeyPair {
        encryption: vec![0x11; 32],
        authentication: vec![0x23; 32],
    };
    assert_eq!(decrypt(&value, &other), Err(CryptoError::Authentication));
    let mut flipped = value.clone().into_bytes();
    let last = flipped.len() - 3;
    flipped[last] = if flipped[last] == b'A' { b'B' } else { b'A' };
    assert_eq!(
        decrypt(&String::from_utf8(flipped).expect("ascii"), &keys()),
        Err(CryptoError::Authentication)
    );
    assert_eq!(decrypt("007", &keys()), Err(CryptoError::Malformed));
    // 40 bytes hold no whole MAC (48) and IV (16); 64 hold just those.
    let short = format!("007{}AA==", "A".repeat(52));
    assert_eq!(decrypt(&short, &keys()), Err(CryptoError::Malformed));
    let bare = format!("007{}AA==", "A".repeat(84));
    assert_eq!(decrypt(&bare, &keys()), Err(CryptoError::Authentication));
    assert_eq!(decrypt("", &keys()), Ok(Vec::new()));
}

#[test]
fn prefixes_read_as_keyversion_does() {
    assert_eq!(version_of("007abc"), Ok(7));
    assert_eq!(version_of("001"), Ok(1));
    assert_eq!(
        decrypt("001AAAA", &keys()),
        Err(CryptoError::Unsupported(1))
    );
    assert!(is_standard("007abc"));
    for clear in [
        "",
        "07",
        "008xyz",
        "017abc",
        "107abc",
        "000x",
        "JBSWY3DPEHPK3PXP",
        "-07x",
    ] {
        assert!(!is_standard(clear), "{clear}");
    }
    assert_eq!(format!("{:?}", keys()), "KeyPair(..)");
}
