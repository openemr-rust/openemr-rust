//! The source's version (`MG3.2`).

use std::fmt;

/// The database schema version this importer reads (`W0.9`).
pub const DATABASE: i64 = 589;
/// The ACL version this importer reads (`W0.9`).
pub const ACL: i64 = 15;

/// A source at another version: which column, what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrongVersion {
    /// `v_database` or `v_acl`.
    pub column: &'static str,
    /// The value found.
    pub found: i64,
    /// The value this importer reads.
    pub expected: i64,
}

impl fmt::Display for WrongVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the source's {} is {}, but this importer reads {} (OpenEMR 8.6.0); run OpenEMR's own upgrade to 8.6.0 first",
            self.column, self.found, self.expected
        )
    }
}

impl std::error::Error for WrongVersion {}

/// `MG3.2`: the `version` row's `v_database` and `v_acl`.
///
/// # Errors
///
/// [`WrongVersion`] for the first that differs, `v_database` first.
pub fn check(v_database: i64, v_acl: i64) -> Result<(), WrongVersion> {
    for (column, found, expected) in [("v_database", v_database, DATABASE), ("v_acl", v_acl, ACL)] {
        if found != expected {
            return Err(WrongVersion {
                column,
                found,
                expected,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_589_and_15_are_read() {
        assert_eq!(check(589, 15), Ok(()));
        let older = check(588, 15).expect_err("older");
        assert_eq!(
            (older.column, older.found, older.expected),
            ("v_database", 588, 589)
        );
        assert!(older.to_string().contains("run OpenEMR's own upgrade"));
        assert_eq!(check(589, 14).expect_err("acl").column, "v_acl");
        assert_eq!(check(590, 16).expect_err("both").column, "v_database");
    }
}
