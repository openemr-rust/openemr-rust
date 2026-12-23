//! The access decision OpenEMR makes in `AclMain::aclCheckCore` (`AC4`).
//!
//! The database finds the access control lists (ACLs) that apply to a user
//! and a permission (`AC4.2`); this module decides from them (`AC4.3`).
//!
//! ```
//! use openemr_core::access::{Acl, Wanted, decide};
//!
//! let acl = |allow: bool, kind: &str| Acl { allow, return_value: Some(kind.to_owned()) };
//!
//! // One ACL allows, none denies: access.
//! assert!(decide(&[acl(true, "write")], Wanted::Any));
//! // A deny among the counted ACLs wins over any allow.
//! assert!(!decide(&[acl(true, "write"), acl(false, "write")], Wanted::Any));
//! // Only the kinds asked about count, and `write` does not imply `view`.
//! assert!(!decide(&[acl(true, "write")], Wanted::OneOf(&["view"])));
//! // No applicable ACL at all: no access.
//! assert!(!decide(&[], Wanted::Any));
//! ```

/// One ACL that applies to the user and the permission being checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Acl {
    /// `true` grants, `false` denies.
    pub allow: bool,
    /// The kind of access the ACL is about, such as `write` or `view`
    /// (`AC4.5`). OpenEMR allows it to be empty.
    pub return_value: Option<String>,
}

/// Which kinds of access the caller asks about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted<'a> {
    /// Any kind: every applicable ACL counts.
    Any,
    /// Only ACLs whose return value is one of these. An empty value, or
    /// `"0"`, counts as [`Wanted::Any`], as PHP's `empty()` does in
    /// OpenEMR (`AC4.3`).
    OneOf(&'a [&'a str]),
}

impl Wanted<'_> {
    fn counts(self, acl: &Acl) -> bool {
        match self {
            Wanted::Any => true,
            Wanted::OneOf(values) => values.iter().any(|value| {
                value.is_empty() || *value == "0" || acl.return_value.as_deref() == Some(*value)
            }),
        }
    }
}

/// Decide from the applicable ACLs (`AC4.3`): access needs at least one
/// counted ACL that allows and none that denies. No applicable ACL means no
/// access.
#[must_use]
pub fn decide(acls: &[Acl], wanted: Wanted<'_>) -> bool {
    let mut allowed = false;
    for acl in acls.iter().filter(|acl| wanted.counts(acl)) {
        if !acl.allow {
            return false;
        }
        allowed = true;
    }
    allowed
}

/// The section of the superuser permission (`AC4.4`).
pub const SUPERUSER_SECTION: &str = "admin";
/// The value of the superuser permission (`AC4.4`).
pub const SUPERUSER_VALUE: &str = "super";

/// The kinds of access OpenEMR's default ACLs use (`AC4.5`). They form no
/// hierarchy: `write` does not imply `view`.
pub const RETURN_VALUES: [&str; 4] = ["write", "wsome", "addonly", "view"];

#[cfg(test)]
mod tests {
    use super::{Acl, Wanted, decide};

    fn acl(allow: bool, return_value: &str) -> Acl {
        Acl {
            allow,
            return_value: Some(return_value.to_owned()),
        }
    }

    #[test]
    fn no_acl_means_no_access() {
        assert!(!decide(&[], Wanted::Any));
        assert!(!decide(&[], Wanted::OneOf(&["write"])));
    }

    #[test]
    fn an_allowing_acl_grants_any_kind() {
        assert!(decide(&[acl(true, "write")], Wanted::Any));
    }

    #[test]
    fn a_return_value_must_match_exactly() {
        let acls = [acl(true, "write")];
        assert!(decide(&acls, Wanted::OneOf(&["write"])));
        assert!(
            !decide(&acls, Wanted::OneOf(&["view"])),
            "write does not imply view"
        );
        assert!(decide(&acls, Wanted::OneOf(&["view", "write"])));
        assert!(!decide(&acls, Wanted::OneOf(&[])));
    }

    #[test]
    fn a_deny_wins_over_any_allow() {
        let acls = [acl(true, "write"), acl(false, "write"), acl(true, "view")];
        assert!(!decide(&acls, Wanted::Any));
        assert!(!decide(&acls, Wanted::OneOf(&["write"])));
        assert!(
            decide(&acls, Wanted::OneOf(&["view"])),
            "the deny is about write only"
        );
    }

    #[test]
    fn an_empty_wanted_value_counts_as_any_like_php_empty() {
        let acls = [acl(true, "view")];
        assert!(decide(&acls, Wanted::OneOf(&[""])));
        assert!(decide(&acls, Wanted::OneOf(&["0"])));
    }

    #[test]
    fn an_acl_without_a_return_value_counts_only_for_any() {
        let acls = [Acl {
            allow: true,
            return_value: None,
        }];
        assert!(decide(&acls, Wanted::Any));
        assert!(!decide(&acls, Wanted::OneOf(&["write"])));
    }
}
