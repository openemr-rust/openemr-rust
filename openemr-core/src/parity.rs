//! The OpenEMR release this project reproduces (`W0.9`).
//!
//! These values come from `version.php` in `openemr/openemr` at
//! `72d558ee`, measured 2026-12-05. A later OpenEMR release is adopted as a
//! named delta with its own requirements, never by editing these values
//! silently.

/// The OpenEMR release whose behavior is the parity target.
pub const OPENEMR_VERSION: &str = "8.6.0";

/// OpenEMR's `$v_database` for that release: the schema version an imported
/// MySQL database must carry.
pub const OPENEMR_DATABASE_VERSION: u32 = 589;

/// OpenEMR's `$v_acl` for that release.
pub const OPENEMR_ACL_VERSION: u32 = 15;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parity_target_is_openemr_8_6_0_schema_589_acl_15() {
        assert_eq!(OPENEMR_VERSION, "8.6.0");
        assert_eq!(OPENEMR_DATABASE_VERSION, 589);
        assert_eq!(OPENEMR_ACL_VERSION, 15);
    }
}
