//! Passwords as OpenEMR's `AuthHash` handles them (`AC4.20`–`AC4.24`):
//! verify a stored hash, decide whether to rehash it, and hash a new
//! password, so that hashes move between PHP OpenEMR and this crate in both
//! directions.
//!
//! ```
//! use openemr_auth::{Policy, hash, needs_rehash, verify};
//!
//! // OpenEMR's globals, as `AuthHash` reads them; a low cost keeps the
//! // example quick (OpenEMR's default is 12).
//! let policy = Policy::from_globals(|name| match name {
//!     "gbl_auth_hash_algo" => Some("BCRYPT"),
//!     "gbl_auth_bcrypt_hash_cost" => Some("4"),
//!     _ => None,
//! });
//! let stored = hash(&policy, "correct horse").unwrap();
//! assert!(stored.starts_with("$2y$04$"));
//! assert!(verify("correct horse", &stored));
//! assert!(!verify("wrong horse", &stored));
//! assert!(!needs_rehash(&policy, &stored));
//!
//! // A stronger policy asks for the hash to be replaced at the next sign-in.
//! let stronger = Policy::from_globals(|name| match name {
//!     "gbl_auth_hash_algo" => Some("BCRYPT"),
//!     "gbl_auth_bcrypt_hash_cost" => Some("13"),
//!     _ => None,
//! });
//! assert!(needs_rehash(&stronger, &stored));
//! ```

pub mod cryptogen;
pub mod login;
pub mod oauth_keys;
pub mod password_crypto;
pub mod rules;
pub mod totp;
pub mod u2f;

use argon2::{Argon2, PasswordHasher as _, PasswordVerifier as _};
use sha_crypt::{CustomizedPasswordHasher as _, ShaCrypt};

/// PHP's bcrypt cost when none is configured (PHP 8.4 onward).
pub const PHP_BCRYPT_COST: u32 = 12;
/// PHP's Argon2 memory cost in KiB when none is configured.
pub const PHP_ARGON2_MEMORY: u32 = 65_536;
/// PHP's Argon2 time cost when none is configured.
pub const PHP_ARGON2_TIME: u32 = 4;
/// PHP's Argon2 threads when none is configured.
pub const PHP_ARGON2_THREADS: u32 = 1;
/// OpenEMR's SHA-512 crypt rounds when the global is not an integer.
pub const OPENEMR_SHA512_ROUNDS: u32 = 100_000;

/// The algorithm for new hashes, from `gbl_auth_hash_algo` (`AC4.22`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    /// `$2y$` bcrypt; also what `DEFAULT` means on PHP 8.
    Bcrypt,
    /// `$argon2i$`.
    Argon2i,
    /// `$argon2id$`.
    Argon2id,
    /// `$6$rounds=…$` SHA-512 crypt (`SHA512HASH`).
    Sha512,
}

/// How new passwords are hashed, from OpenEMR's security globals
/// (`AC4.22`). `None` means PHP's default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// The algorithm.
    pub algorithm: Algorithm,
    /// `gbl_auth_bcrypt_hash_cost`.
    pub bcrypt_cost: Option<u32>,
    /// `gbl_auth_argon_hash_memory_cost`, in KiB.
    pub argon2_memory: Option<u32>,
    /// `gbl_auth_argon_hash_time_cost`.
    pub argon2_time: Option<u32>,
    /// `gbl_auth_argon_hash_thread_cost`.
    pub argon2_threads: Option<u32>,
    /// `gbl_auth_sha512_rounds`.
    pub sha512_rounds: u32,
}

/// Why a password could not be hashed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The configured parameters are out of the algorithm's range.
    #[error("password hash parameters out of range: {0}")]
    Parameters(String),
    /// The operating system's random source failed.
    #[error("no random salt: {0}")]
    Random(String),
}

/// An option global as `AuthHash` reads it: set when it is not `DEFAULT`
/// and holds only digits (`check_integer`). An empty value counts as unset.
fn option(value: Option<&str>) -> Option<u32> {
    let value = value?;
    if value == "DEFAULT" || value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

impl Policy {
    /// The policy OpenEMR's `AuthHash` builds from the globals that
    /// `lookup` returns by name (`AC4.22`).
    pub fn from_globals<'a>(lookup: impl Fn(&str) -> Option<&'a str>) -> Self {
        let setting = lookup("gbl_auth_hash_algo");
        let algorithm = match setting {
            Some("ARGON2I") => Algorithm::Argon2i,
            Some("ARGON2ID") => Algorithm::Argon2id,
            Some("SHA512HASH") => Algorithm::Sha512,
            // DEFAULT is bcrypt on PHP 8, and so is anything unrecognised.
            _ => Algorithm::Bcrypt,
        };
        // An unrecognised setting gets PHP's default with no options.
        let configured_bcrypt = matches!(setting, Some("DEFAULT" | "BCRYPT"));
        let is_argon2 = matches!(algorithm, Algorithm::Argon2i | Algorithm::Argon2id);
        Policy {
            algorithm,
            bcrypt_cost: configured_bcrypt
                .then(|| option(lookup("gbl_auth_bcrypt_hash_cost")))
                .flatten(),
            argon2_memory: is_argon2
                .then(|| option(lookup("gbl_auth_argon_hash_memory_cost")))
                .flatten(),
            argon2_time: is_argon2
                .then(|| option(lookup("gbl_auth_argon_hash_time_cost")))
                .flatten(),
            argon2_threads: is_argon2
                .then(|| option(lookup("gbl_auth_argon_hash_thread_cost")))
                .flatten(),
            sha512_rounds: lookup("gbl_auth_sha512_rounds")
                .filter(|v| v.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|v| v.parse().ok())
                .unwrap_or(OPENEMR_SHA512_ROUNDS),
        }
    }
}

/// Whether `password` matches `hash`, as `AuthHash::passwordVerify`
/// decides (`AC4.20`, `AC4.21`). Never panics; anything unrecognised is
/// `false`.
#[must_use]
pub fn verify(password: &str, hash: &str) -> bool {
    // PHP's empty(): "" and "0" are empty.
    if password.is_empty() || password == "0" || hash.is_empty() || hash == "0" {
        return false;
    }
    let bytes = password.as_bytes();
    if hash.starts_with("$6$") {
        ShaCrypt::SHA512.verify_password(bytes, hash).is_ok()
    } else if hash.starts_with("$2y$") || hash.starts_with("$2a$") || hash.starts_with("$2b$") {
        bcrypt::verify(bytes, hash).unwrap_or(false)
    } else if hash.starts_with("$argon2i$") || hash.starts_with("$argon2id$") {
        Argon2::default().verify_password(bytes, hash).is_ok()
    } else {
        false
    }
}

/// The Argon2 costs in a PHC hash: `m`, `t`, `p`.
fn argon2_costs(hash: &str) -> Option<(u32, u32, u32)> {
    let params = hash.split('$').nth(3)?;
    let mut m = None;
    let mut t = None;
    let mut p = None;
    for pair in params.split(',') {
        let (key, value) = pair.split_once('=')?;
        let value = value.parse().ok()?;
        match key {
            "m" => m = Some(value),
            "t" => t = Some(value),
            "p" => p = Some(value),
            _ => return None,
        }
    }
    Some((m?, t?, p?))
}

/// Whether a hash that just verified should be replaced by one made with
/// `policy`, as `AuthHash::passwordNeedsRehash` decides (`AC4.23`).
#[must_use]
pub fn needs_rehash(policy: &Policy, hash: &str) -> bool {
    let sha512_rounds = hash
        .strip_prefix("$6$rounds=")
        .and_then(|rest| rest.split('$').next());
    match policy.algorithm {
        Algorithm::Sha512 => {
            sha512_rounds.is_none_or(|rounds| rounds != policy.sha512_rounds.to_string())
        }
        _ if sha512_rounds.is_some() => true,
        Algorithm::Bcrypt => {
            // PHP recognises only $2y$ as bcrypt here.
            let Some(rest) = hash.strip_prefix("$2y$") else {
                return true;
            };
            let cost = rest.get(..2).and_then(|c| c.parse::<u32>().ok());
            cost != Some(policy.bcrypt_cost.unwrap_or(PHP_BCRYPT_COST))
        }
        Algorithm::Argon2i | Algorithm::Argon2id => {
            let prefix = if policy.algorithm == Algorithm::Argon2i {
                "$argon2i$"
            } else {
                "$argon2id$"
            };
            if !hash.starts_with(prefix) {
                return true;
            }
            argon2_costs(hash)
                != Some((
                    policy.argon2_memory.unwrap_or(PHP_ARGON2_MEMORY),
                    policy.argon2_time.unwrap_or(PHP_ARGON2_TIME),
                    policy.argon2_threads.unwrap_or(PHP_ARGON2_THREADS),
                ))
        }
    }
}

/// Hash a new password with `policy`, as `AuthHash::passwordHash` does
/// (`AC4.24`). bcrypt uses only the first 72 bytes, as in PHP.
///
/// # Errors
///
/// [`Error::Parameters`] when a configured cost is out of range;
/// [`Error::Random`] when no salt can be drawn.
pub fn hash(policy: &Policy, password: &str) -> Result<String, Error> {
    let bytes = password.as_bytes();
    match policy.algorithm {
        Algorithm::Bcrypt => {
            bcrypt::hash_with_result(bytes, policy.bcrypt_cost.unwrap_or(PHP_BCRYPT_COST))
                .map(|parts| parts.format_for_version(bcrypt::Version::TwoY))
                .map_err(|e| Error::Parameters(e.to_string()))
        }
        Algorithm::Argon2i | Algorithm::Argon2id => {
            let params = argon2::Params::new(
                policy.argon2_memory.unwrap_or(PHP_ARGON2_MEMORY),
                policy.argon2_time.unwrap_or(PHP_ARGON2_TIME),
                policy.argon2_threads.unwrap_or(PHP_ARGON2_THREADS),
                None,
            )
            .map_err(|e| Error::Parameters(e.to_string()))?;
            let algorithm = if policy.algorithm == Algorithm::Argon2i {
                argon2::Algorithm::Argon2i
            } else {
                argon2::Algorithm::Argon2id
            };
            let mut salt = [0u8; 16];
            getrandom::fill(&mut salt).map_err(|e| Error::Random(e.to_string()))?;
            Argon2::new(algorithm, argon2::Version::V0x13, params)
                .hash_password_with_salt(bytes, &salt)
                .map(|h| h.to_string())
                .map_err(|e| Error::Parameters(e.to_string()))
        }
        Algorithm::Sha512 => {
            let params = sha_crypt::Params::new(policy.sha512_rounds)
                .map_err(|e| Error::Parameters(e.to_string()))?;
            // 12 bytes are 16 salt characters, the length OpenEMR uses.
            let mut salt = [0u8; 12];
            getrandom::fill(&mut salt).map_err(|e| Error::Random(e.to_string()))?;
            let made = ShaCrypt::SHA512
                .hash_password_customized(bytes, &salt, None, None, params)
                .map_err(|e| Error::Parameters(e.to_string()))?
                .to_string();
            // Always write rounds=, as OpenEMR does (AC4.23 reads it).
            let fields: Vec<&str> = made.split('$').collect();
            let (salt, digest) = match fields.as_slice() {
                ["", "6", rounds, salt, digest] if rounds.starts_with("rounds=") => {
                    (*salt, *digest)
                }
                ["", "6", salt, digest] => (*salt, *digest),
                _ => {
                    return Err(Error::Parameters(format!(
                        "unexpected SHA-512 crypt output {made}"
                    )));
                }
            };
            Ok(format!(
                "$6$rounds={}${salt}${digest}",
                policy.sha512_rounds
            ))
        }
    }
}
