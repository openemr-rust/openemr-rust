//! OpenEMR's rules for a new password (`AC4.51`): `testMinimumPasswordLength`,
//! `testMaximumPasswordLength`, `testPasswordStrength`, and the reuse check
//! of `AuthUtils::updatePassword`.
//!
//! ```
//! use openemr_auth::rules::{Rejection, Rules, check_form};
//!
//! let rules = Rules::default(); // 9 to 72 bytes, all four kinds of character
//! assert_eq!(check_form(&rules, "Short1!"), Err(Rejection::TooShort));
//! assert_eq!(check_form(&rules, "longbutweak"), Err(Rejection::Weak));
//! assert_eq!(check_form(&rules, "Long-enough-1"), Ok(()));
//! assert_eq!(Rejection::Weak.message(), "Password not strong enough");
//! ```

use crate::verify;

/// The password globals. `0` turns a length or history check off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    /// `gbl_minimum_password_length` (default 9).
    pub min_length: i64,
    /// `gbl_maximum_password_length` (default 72).
    pub max_length: i64,
    /// `secure_password` (default on).
    pub strong: bool,
    /// `password_history`: how many earlier passwords may not be reused,
    /// counting the current one (default 5, at most 5).
    pub history: i64,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            min_length: 9,
            max_length: 72,
            strong: true,
            history: 5,
        }
    }
}

/// Why a new password is refused, with OpenEMR's message and log text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    /// Empty (PHP `empty()`, so `"0"` too).
    Empty,
    /// Fewer bytes than the minimum.
    TooShort,
    /// More bytes than the maximum.
    TooLong,
    /// Not all four of lower case, upper case, digit, other.
    Weak,
    /// The current password or one of the remembered ones.
    Reused,
}

impl Rejection {
    /// The message OpenEMR shows.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Rejection::Empty => "Empty Password Not Allowed",
            Rejection::TooShort => "Password not long enough",
            Rejection::TooLong => "Password too long",
            Rejection::Weak => "Password not strong enough",
            Rejection::Reused => "Reuse of previous passwords not allowed!",
        }
    }

    /// The text after the log's `Password change Failure for self: <ip>`.
    #[must_use]
    pub fn log_text(self) -> &'static str {
        match self {
            Rejection::Empty => "Empty password",
            Rejection::TooShort => "Password not long enough",
            Rejection::TooLong => "Password too long",
            Rejection::Weak => "Password not strong enough",
            Rejection::Reused => "Reuse of previous passwords not allowed",
        }
    }
}

/// Check a new password's form, in OpenEMR's order: empty, too short, too
/// long, weak. Lengths are in bytes, as PHP's `strlen` counts.
///
/// # Errors
///
/// The first [`Rejection`] that applies.
pub fn check_form(rules: &Rules, password: &str) -> Result<(), Rejection> {
    if password.is_empty() || password == "0" {
        return Err(Rejection::Empty);
    }
    let length = i64::try_from(password.len()).unwrap_or(i64::MAX);
    if rules.min_length > 0 && length < rules.min_length {
        return Err(Rejection::TooShort);
    }
    if rules.max_length > 0 && length > rules.max_length {
        return Err(Rejection::TooLong);
    }
    if rules.strong {
        let bytes = password.as_bytes();
        // PCRE without /u: \d is ASCII digits, and [\W_] is any byte that
        // is not an ASCII letter or digit, so any non-ASCII character counts.
        let classes = [
            bytes.iter().any(u8::is_ascii_lowercase),
            bytes.iter().any(u8::is_ascii_uppercase),
            bytes.iter().any(u8::is_ascii_digit),
            bytes.iter().any(|b| !b.is_ascii_alphanumeric()),
        ];
        if !classes.iter().all(|&c| c) {
            return Err(Rejection::Weak);
        }
    }
    Ok(())
}

/// Whether `password` is the current one or one of the remembered ones the
/// rules forbid: the current hash when `history` > 0, then
/// `password_history1`..`4` while `history` > 1..4.
#[must_use]
pub fn reused(rules: &Rules, password: &str, current: &str, remembered: [Option<&str>; 4]) -> bool {
    if rules.history <= 0 {
        return false;
    }
    let hashes = std::iter::once(Some(current)).chain(remembered);
    hashes
        .take(usize::try_from(rules.history).unwrap_or(0).min(5))
        .flatten()
        .any(|hash| !hash.is_empty() && verify(password, hash))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_checks_run_in_openemrs_order() {
        let rules = Rules::default();
        assert_eq!(check_form(&rules, ""), Err(Rejection::Empty));
        assert_eq!(check_form(&rules, "0"), Err(Rejection::Empty));
        assert_eq!(check_form(&rules, "aB3!"), Err(Rejection::TooShort));
        assert_eq!(
            check_form(&rules, &format!("aB3!{}", "x".repeat(69))),
            Err(Rejection::TooLong)
        );
        assert_eq!(check_form(&rules, "abcdefgh1!"), Err(Rejection::Weak));
        assert_eq!(check_form(&rules, "Abcdefgh12"), Err(Rejection::Weak));
        assert_eq!(check_form(&rules, "Abcdefgh1!"), Ok(()));
        let longest = format!("aB3!{}", "x".repeat(68));
        assert_eq!(check_form(&rules, &longest), Ok(()), "72 bytes");
        assert_eq!(
            check_form(&rules, "Abcdefgh1\u{e9}"),
            Ok(()),
            "a non-ASCII character is special"
        );
        let off = Rules {
            min_length: 0,
            max_length: 0,
            strong: false,
            history: 0,
        };
        assert_eq!(check_form(&off, "a"), Ok(()));
    }

    /// The current password and as many earlier ones as `password_history`
    /// says, five at most (`AuthUtils::updatePassword`).
    #[test]
    fn earlier_passwords_are_refused_as_far_back_as_the_rules_say() {
        let policy = crate::Policy::from_globals(|name| match name {
            "gbl_auth_hash_algo" => Some("BCRYPT"),
            "gbl_auth_bcrypt_hash_cost" => Some("4"),
            _ => None,
        });
        let [now, one, two, four] = ["now", "one", "two", "four"]
            .map(|password| crate::hash(&policy, password).expect("hash"));
        let remembered = [Some(one.as_str()), Some(two.as_str()), None, Some(&four)];
        let refused = |history: i64| {
            let rules = Rules {
                history,
                ..Rules::default()
            };
            ["now", "one", "two", "four", "new"]
                .map(|password| reused(&rules, password, &now, remembered))
        };
        assert_eq!(refused(-1), [false; 5]);
        assert_eq!(refused(0), [false; 5], "the check is off");
        assert_eq!(refused(1), [true, false, false, false, false]);
        assert_eq!(refused(2), [true, true, false, false, false]);
        assert_eq!(refused(4), [true, true, true, false, false]);
        assert_eq!(refused(5), [true, true, true, true, false]);
        assert_eq!(refused(9), [true, true, true, true, false]);
        assert!(!reused(
            &Rules::default(),
            "now",
            "",
            [Some(""), None, None, None]
        ));
    }

    #[test]
    fn each_refusal_has_openemrs_log_text() {
        assert_eq!(
            [
                Rejection::Empty,
                Rejection::TooShort,
                Rejection::TooLong,
                Rejection::Weak,
                Rejection::Reused,
            ]
            .map(Rejection::log_text),
            [
                "Empty password",
                "Password not long enough",
                "Password too long",
                "Password not strong enough",
                "Reuse of previous passwords not allowed",
            ]
        );
    }

    #[test]
    fn lengths_count_bytes_as_php_does() {
        let rules = Rules {
            min_length: 9,
            max_length: 72,
            strong: false,
            history: 0,
        };
        assert_eq!(
            check_form(&rules, "\u{e9}\u{e9}\u{e9}\u{e9}a"),
            Ok(()),
            "9 bytes"
        );
        assert_eq!(
            check_form(&rules, &"\u{e9}".repeat(37)),
            Err(Rejection::TooLong),
            "74 bytes"
        );
    }
}
