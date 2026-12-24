//! The SMART scope grammar (`AC4.150`–`AC4.156`), as OpenEMR 8.6.0's
//! `ScopeEntity`, `ScopePermissionObject` and `ResourceScopeEntityList`
//! read scopes.
//!
//! ```
//! use openemr_core::scope::Scope;
//!
//! let granted = Scope::parse("patient/Observation.rs").unwrap();
//! assert_eq!(granted.context(), "patient");
//! assert_eq!(granted.resource(), Some("Observation"));
//! assert!(granted.permissions().read && granted.permissions().search);
//!
//! // Read and search cover read alone, but not a write.
//! assert!(granted.contains(&Scope::parse("patient/Observation.r").unwrap()));
//! assert!(!granted.contains(&Scope::parse("patient/Observation.c").unwrap()));
//!
//! assert!(Scope::parse("not a scope").is_err());
//! ```

use std::collections::BTreeMap;
use std::fmt;

/// Contexts that may be written with `:` (`api:oemr`).
const COLON_CONTEXTS: [&str; 2] = ["api", "site"];

/// Contexts whose scopes carry permissions on a resource.
const PERMISSION_CONTEXTS: [&str; 3] = ["patient", "user", "system"];

/// Why a scope is invalid; the messages are OpenEMR's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeError {
    /// The scope does not match the grammar.
    Format(String),
    /// A context other than `api` or `site` written with `:`.
    Colon {
        /// The scope.
        scope: String,
        /// Its context.
        context: String,
    },
    /// The permission is not `read`, `write` or ordered `cruds` letters.
    Permission(String),
}

impl fmt::Display for ScopeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Format(scope) => write!(f, "Invalid scope format: {scope}"),
            Self::Colon { scope, context } => write!(
                f,
                "Scope '{scope}' uses the colon delimiter for context '{context}'; use the slash form ('{context}/...') instead."
            ),
            Self::Permission(permission) => write!(f, "Invalid permission string: {permission}"),
        }
    }
}

impl std::error::Error for ScopeError {}

/// A constraint's value, as PHP's `parse_str` leaves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstraintValue {
    /// `name=value`.
    One(String),
    /// `name[]=a&name[]=b`.
    List(Vec<String>),
    /// Anything nested (`name[key]=…`), which never compares the same.
    Other,
}

/// A permission's constraints, by name (`AC4.153`).
pub type Constraints = BTreeMap<String, ConstraintValue>;

/// The permissions a scope holds (`AC4.152`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per SMART permission letter"
)]
pub struct Permissions {
    /// `c`.
    pub create: bool,
    /// `r`.
    pub read: bool,
    /// `u`.
    pub update: bool,
    /// `d`.
    pub delete: bool,
    /// `s`.
    pub search: bool,
    /// SMART 1 `read`.
    pub v1_read: bool,
    /// SMART 1 `write`.
    pub v1_write: bool,
}

impl Permissions {
    /// Whether any of create, read, update, delete or search is held.
    #[must_use]
    pub fn any(&self) -> bool {
        self.create || self.read || self.update || self.delete || self.search
    }
}

/// A parsed scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    identifier: String,
    context: String,
    resource: Option<String>,
    operation: Option<String>,
    permissions: Permissions,
    constraints: Constraints,
}

/// PHP's `empty()` on a string.
fn php_empty(s: &str) -> bool {
    s.is_empty() || s == "0"
}

fn is_context_char(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_resource_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '*' | '_' | '-')
}

impl Scope {
    /// Parse `scope` (`AC4.150`).
    ///
    /// # Errors
    ///
    /// A [`ScopeError`] with OpenEMR's message.
    pub fn parse(scope: &str) -> Result<Self, ScopeError> {
        let format = || ScopeError::Format(scope.to_owned());
        let context_len = scope.find(|c| !is_context_char(c)).unwrap_or(scope.len());
        if context_len == 0 {
            return Err(format());
        }
        let context = &scope[..context_len];
        let mut rest = &scope[context_len..];
        if let Some(after) = rest.strip_prefix(':')
            && after.starts_with(is_resource_char)
            && !COLON_CONTEXTS.contains(&context)
        {
            return Err(ScopeError::Colon {
                scope: scope.to_owned(),
                context: context.to_owned(),
            });
        }
        let mut resource = None;
        let mut part = "";
        if let Some(after) = rest.strip_prefix('/').or_else(|| rest.strip_prefix(':')) {
            let len = after.find(|c| !is_resource_char(c)).unwrap_or(after.len());
            if len == 0 {
                return Err(format());
            }
            resource = Some(after[..len].to_owned());
            rest = &after[len..];
            if let Some(after) = rest.strip_prefix('.') {
                let len = after.find('?').unwrap_or(after.len());
                if len == 0 {
                    return Err(format());
                }
                part = &after[..len];
                rest = &after[len..];
            }
        }
        let query = match rest.strip_prefix('?') {
            Some(query) => {
                // PHP's preg_match gives a group that did not match as ""
                // when a later group did: here, the query.
                resource.get_or_insert_with(String::new);
                query
            }
            None if rest.is_empty() => "",
            None => return Err(format()),
        };
        let mut parsed = Self {
            identifier: scope.to_owned(),
            context: context.to_owned(),
            resource,
            operation: None,
            permissions: Permissions::default(),
            constraints: Constraints::new(),
        };
        if part.contains('$') {
            parsed.operation = Some(part.to_owned());
        } else if !php_empty(part) {
            let query = if php_empty(query) { "" } else { query };
            (parsed.permissions, parsed.constraints) = permissions(part, query)?;
        }
        Ok(parsed)
    }

    /// The scope as written.
    #[must_use]
    pub fn identifier(&self) -> &str {
        &self.identifier
    }

    /// Its context.
    #[must_use]
    pub fn context(&self) -> &str {
        &self.context
    }

    /// Its resource.
    #[must_use]
    pub fn resource(&self) -> Option<&str> {
        self.resource.as_deref()
    }

    /// Its operation.
    #[must_use]
    pub fn operation(&self) -> Option<&str> {
        self.operation.as_deref()
    }

    /// Its permissions.
    #[must_use]
    pub fn permissions(&self) -> Permissions {
        self.permissions
    }

    /// Its constraints.
    #[must_use]
    pub fn constraints(&self) -> &Constraints {
        &self.constraints
    }

    /// The lookup key (`AC4.154`).
    #[must_use]
    pub fn lookup_key(&self) -> String {
        match self.resource.as_deref().filter(|r| !php_empty(r)) {
            Some(resource) if !php_empty(&self.context) => format!("{}/{resource}", self.context),
            _ if !php_empty(&self.context) => self.context.clone(),
            _ => self.identifier.clone(),
        }
    }

    /// Whether it is a resource permission scope (`AC4.154`).
    #[must_use]
    pub fn is_resource_permission(&self) -> bool {
        PERMISSION_CONTEXTS.contains(&self.context.as_str())
            && self.resource.as_deref().is_some_and(|r| !r.is_empty())
            && self.operation.as_deref().is_none_or(str::is_empty)
    }

    /// Whether this scope contains `other` (`AC4.155`).
    #[must_use]
    pub fn contains(&self, other: &Self) -> bool {
        if self.identifier == other.identifier {
            return true;
        }
        if self.context != other.context
            || self.resource != other.resource
            || self.operation != other.operation
        {
            return false;
        }
        let (mine, theirs) = (self.permissions, other.permissions);
        (!theirs.v1_read || mine.v1_read)
            && (!theirs.v1_write || mine.v1_write)
            && (!theirs.read || mine.read)
            && (!theirs.create || mine.create)
            && (!theirs.update || mine.update)
            && (!theirs.delete || mine.delete)
            && (!theirs.search || mine.search)
    }

    /// Whether the two have the same constraints (`AC4.153`).
    #[must_use]
    pub fn same_constraints(&self, other: &Self) -> bool {
        match (normalize(&self.constraints), normalize(&other.constraints)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }
}

fn normalize(constraints: &Constraints) -> Option<BTreeMap<&str, Vec<&str>>> {
    let mut out = BTreeMap::new();
    for (name, value) in constraints {
        let mut values: Vec<&str> = match value {
            ConstraintValue::One(one) => vec![one.as_str()],
            ConstraintValue::List(list) => list.iter().map(String::as_str).collect(),
            ConstraintValue::Other => return None,
        };
        values.sort_unstable();
        out.insert(name.as_str(), values);
    }
    Some(out)
}

/// `ScopePermissionObject::createFromString` (`AC4.152`).
fn permissions(permission: &str, query: &str) -> Result<(Permissions, Constraints), ScopeError> {
    let whole = || {
        if query.is_empty() {
            permission.to_owned()
        } else {
            format!("{permission}?{query}")
        }
    };
    if query.is_empty() && permission == "read" {
        return Ok((
            Permissions {
                read: true,
                search: true,
                v1_read: true,
                ..Permissions::default()
            },
            Constraints::new(),
        ));
    }
    if query.is_empty() && permission == "write" {
        return Ok((
            Permissions {
                create: true,
                update: true,
                delete: true,
                v1_write: true,
                ..Permissions::default()
            },
            Constraints::new(),
        ));
    }
    if !is_ordered_cruds(permission) {
        return Err(ScopeError::Permission(whole()));
    }
    let has = |c| permission.contains(c);
    let mut p = Permissions {
        create: has('c'),
        read: has('r'),
        update: has('u'),
        delete: has('d'),
        search: has('s'),
        ..Permissions::default()
    };
    p.v1_write = p.create && p.update && p.delete;
    p.v1_read = p.read && p.search;
    // OpenEMR splits at every `?` and reads the second part alone.
    let query = query.split('?').next().unwrap_or_default();
    let constraints = if php_empty(query) {
        Constraints::new()
    } else {
        parse_str(query)
    };
    Ok((p, constraints))
}

/// Letters of `cruds`, each at most once, in that order (empty passes, as
/// in OpenEMR; an empty permission never reaches here).
fn is_ordered_cruds(input: &str) -> bool {
    let mut last = None;
    for c in input.chars() {
        let Some(pos) = "cruds".find(c) else {
            return false;
        };
        if last.is_some_and(|l| pos <= l) {
            return false;
        }
        last = Some(pos);
    }
    true
}

/// PHP's `urldecode`: `+` is a space, `%XX` a byte.
fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = |b: u8| (b as char).to_digit(16);
                match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push(u8::try_from(h * 16 + l).unwrap_or(b'?'));
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// PHP's `parse_str` as far as constraints need it (`AC4.153`).
#[must_use]
pub fn parse_str(query: &str) -> Constraints {
    let mut out = Constraints::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let name = url_decode(name);
        let value = url_decode(value);
        let bracket = name.find('[');
        if name.is_empty() || bracket == Some(0) {
            continue;
        }
        // A `[` that is never closed is a character PHP replaces.
        let (base, brackets) = match bracket {
            Some(i) if name[i..].contains(']') => (name[..i].to_owned(), Some(&name[i..])),
            Some(_) => (name.replacen('[', "_", 1), None),
            None => (name.clone(), None),
        };
        let base: String = base
            .chars()
            .map(|c| if c == '.' || c == ' ' { '_' } else { c })
            .collect();
        match brackets {
            None => {
                out.insert(base, ConstraintValue::One(value));
            }
            Some("[]") => match out.get_mut(&base) {
                Some(ConstraintValue::List(list)) => list.push(value),
                Some(other @ ConstraintValue::One(_)) => {
                    *other = ConstraintValue::List(vec![value]);
                }
                Some(ConstraintValue::Other) => {}
                None => {
                    out.insert(base, ConstraintValue::List(vec![value]));
                }
            },
            Some(_) => {
                out.insert(base, ConstraintValue::Other);
            }
        }
    }
    out
}

/// `ScopeEntity::scopeListHasContext`: whether any whitespace-separated
/// scope of `list` parses with `context`.
#[must_use]
pub fn list_has_context(list: &str, context: &str) -> bool {
    list.split_whitespace()
        .filter_map(|s| Scope::parse(s).ok())
        .any(|s| s.context == context)
}

/// A group of scopes with one lookup key (`ResourceScopeEntityList`).
#[derive(Debug, Clone, Default)]
pub struct Group(Vec<Scope>);

impl Group {
    /// Whether one of the group contains `scope` (`AC4.155`).
    #[must_use]
    pub fn contains(&self, scope: &Scope) -> bool {
        self.0.iter().any(|s| s.contains(scope))
    }

    /// Whether the group grants `candidate` (`AC4.156`).
    #[must_use]
    pub fn grants(&self, candidate: &Scope) -> bool {
        if !candidate.is_resource_permission() {
            return self.contains(candidate);
        }
        let wanted = candidate.permissions;
        if !candidate.constraints.is_empty() && (wanted.create || wanted.update || wanted.delete) {
            return false;
        }
        let mut held = Permissions::default();
        for item in &self.0 {
            if !item.is_resource_permission()
                || item.context != candidate.context
                || item.resource != candidate.resource
                || (!item.constraints.is_empty() && !item.same_constraints(candidate))
            {
                continue;
            }
            held.create |= item.permissions.create;
            held.read |= item.permissions.read;
            held.update |= item.permissions.update;
            held.delete |= item.permissions.delete;
            held.search |= item.permissions.search;
        }
        wanted.any()
            && (!wanted.create || held.create)
            && (!wanted.read || held.read)
            && (!wanted.update || held.update)
            && (!wanted.delete || held.delete)
            && (!wanted.search || held.search)
    }
}

/// Scopes grouped by lookup key (`ScopeValidatorFactory::buildScopeValidatorArray`).
#[derive(Debug, Clone, Default)]
pub struct Groups(BTreeMap<String, Group>);

impl Groups {
    /// Group `scopes`; one that does not parse is left out.
    #[must_use]
    pub fn new<'a>(scopes: impl IntoIterator<Item = &'a str>) -> Self {
        let mut groups: BTreeMap<String, Group> = BTreeMap::new();
        for scope in scopes.into_iter().filter_map(|s| Scope::parse(s).ok()) {
            groups.entry(scope.lookup_key()).or_default().0.push(scope);
        }
        Self(groups)
    }

    /// Whether the group of `scope`'s lookup key contains it
    /// (`HttpRestRequest::requestHasScopeEntity`, `AC4.155`).
    #[must_use]
    pub fn contains(&self, scope: &Scope) -> bool {
        self.0
            .get(&scope.lookup_key())
            .is_some_and(|g| g.contains(scope))
    }

    /// Whether the group of `scope`'s lookup key grants it (`AC4.158`).
    #[must_use]
    pub fn grants(&self, scope: &Scope) -> bool {
        self.0
            .get(&scope.lookup_key())
            .is_some_and(|g| g.grants(scope))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(s: &str) -> Scope {
        Scope::parse(s).expect(s)
    }

    #[test]
    fn the_parts_are_read() {
        let s = scope("patient/Observation.rs?category=http://x|laboratory");
        assert_eq!(s.context(), "patient");
        assert_eq!(s.resource(), Some("Observation"));
        assert!(s.permissions().read && s.permissions().search && s.permissions().v1_read);
        assert_eq!(
            s.constraints().get("category"),
            Some(&ConstraintValue::One("http://x|laboratory".to_owned()))
        );
        assert_eq!(s.lookup_key(), "patient/Observation");
        assert!(s.is_resource_permission());

        let op = scope("system/*.$export");
        assert_eq!(op.operation(), Some("$export"));
        assert!(!op.is_resource_permission());
        assert_eq!(scope("api:oemr").lookup_key(), "api/oemr");
        assert_eq!(scope("openid").lookup_key(), "openid");
        assert_eq!(scope("launch/patient").lookup_key(), "launch/patient");
        let write = scope("user/Patient.write").permissions();
        assert!(write.create && write.update && write.delete && write.v1_write && !write.read);
    }

    #[test]
    fn bad_scopes_are_refused_with_openemrs_messages() {
        assert_eq!(
            Scope::parse("patient:Patient.read")
                .unwrap_err()
                .to_string(),
            "Scope 'patient:Patient.read' uses the colon delimiter for context 'patient'; use the slash form ('patient/...') instead."
        );
        assert_eq!(
            Scope::parse("patient/Patient.rc").unwrap_err().to_string(),
            "Invalid permission string: rc"
        );
        assert_eq!(
            Scope::parse("patient/Patient.rr").unwrap_err(),
            ScopeError::Permission("rr".to_owned())
        );
        assert_eq!(
            Scope::parse("read?x=1").map(|s| s.context().to_owned()),
            Ok("read".to_owned()),
            "a bare context with a query parses"
        );
        assert!(matches!(Scope::parse("9abc"), Err(ScopeError::Format(_))));
        assert!(matches!(
            Scope::parse("user/Patient!"),
            Err(ScopeError::Format(_))
        ));
        assert!(matches!(
            Scope::parse("user/Patient.read?x=1"),
            Err(ScopeError::Permission(_))
        ));
    }

    #[test]
    fn containment_ignores_constraints() {
        assert!(scope("user/Patient.cruds").contains(&scope("user/Patient.rs")));
        assert!(
            scope("user/Patient.rs").contains(&scope("user/Patient.read")),
            "rs is SMART 1 read"
        );
        assert!(!scope("user/Patient.r").contains(&scope("user/Patient.read")));
        assert!(scope("user/Patient.rs").contains(&scope("user/Patient.rs?category=a")));
    }

    #[test]
    fn groups_grant_by_adding_permissions_and_matching_constraints() {
        let groups = Groups::new(["patient/Observation.r", "patient/Observation.s"]);
        assert!(groups.grants(&scope("patient/Observation.rs")));
        assert!(!groups.grants(&scope("patient/Observation.c")));

        let constrained = Groups::new(["user/Condition.rs?category=a|b"]);
        assert!(constrained.grants(&scope("user/Condition.rs?category=a|b")));
        assert!(!constrained.grants(&scope("user/Condition.rs")));
        assert!(!constrained.grants(&scope("user/Condition.rs?category=a|c")));

        let open = Groups::new(["user/Condition.cruds"]);
        assert!(open.grants(&scope("user/Condition.rs?category=a|c")));
        assert!(
            !open.grants(&scope("user/Condition.c?category=a|c")),
            "constrained writes never"
        );

        let known = Groups::new(
            crate::oauth::server_scopes(false)
                .iter()
                .map(String::as_str),
        );
        assert!(known.grants(&scope("patient/Observation.r")));
        assert!(known.grants(&scope("openid")));
        assert!(known.grants(&scope("api:oemr")));
        assert!(!known.grants(&scope("system/Patient.read")));
        assert!(!known.grants(&scope("patient/Patient.cu")), "AC4.162");
    }

    /// `AC4.150` to `AC4.152`: which part is an operation, which a
    /// permission, and what a SMART 2 string counts as.
    #[test]
    fn operations_and_permissions_are_told_apart() {
        let op = scope("patient/DocumentReference.$docref");
        assert_eq!(op.operation(), Some("$docref"));
        assert_eq!(op.permissions(), Permissions::default());
        assert_eq!(scope("site:default").lookup_key(), "site/default");
        assert_eq!(
            Scope::parse("9abc").unwrap_err().to_string(),
            "Invalid scope format: 9abc"
        );
        let smart1 = |s: &str| {
            let p = scope(s).permissions();
            (p.v1_read, p.v1_write)
        };
        assert_eq!(smart1("user/Patient.cud"), (false, true));
        assert_eq!(smart1("user/Patient.rs"), (true, false));
        assert_eq!(smart1("user/Patient.cruds"), (true, true));
        assert_eq!(smart1("user/Patient.cu"), (false, false));
        assert_eq!(smart1("user/Patient.r"), (false, false));
        for bad in ["user/Patient.", "user/Patient.READ", "user/Patient.rw"] {
            assert!(Scope::parse(bad).is_err(), "{bad}");
        }
    }

    /// `AC4.153`: which constraints are the same, and what a query holds.
    #[test]
    fn constraints_are_compared_by_name_and_value() {
        let same = |a: &str, b: &str| {
            scope(&format!("user/Condition.rs?{a}"))
                .same_constraints(&scope(&format!("user/Condition.rs?{b}")))
        };
        assert!(same(
            "category[]=a&category[]=b",
            "category[]=b&category[]=a"
        ));
        assert!(same("a=1&b=2", "b=2&a=1"));
        assert!(!same("a=1", "a=1&b=2"));
        assert!(!same("a=1", "b=1"));
        assert!(!same("n[k]=v", "n[k]=v"), "nested is never the same");
        assert!(same("a=1?b=2", "a=1"), "a second ? ends the query");
        assert!(same("a[b=1", "a_b=1"), "an unclosed [ is _");
    }

    /// `AC4.155`, `AC4.156`: what a scope does not contain, and a group does
    /// not grant.
    #[test]
    fn nothing_is_granted_that_was_not_given() {
        let wide = scope("user/Patient.cruds");
        for other in [
            "patient/Patient.rs",
            "user/Condition.rs",
            "user/Patient.$export",
        ] {
            assert!(!wide.contains(&scope(other)), "{other}");
        }
        assert!(
            !scope("user/Patient.cud").contains(&scope("user/Patient.read")),
            "writing is not reading"
        );

        let groups = Groups::new([
            "system/*.$export",
            "user/Condition.r",
            "user/Condition.s?a=1",
        ]);
        assert!(groups.grants(&scope("system/*.$export")));
        assert!(!groups.grants(&scope("system/*.$import")));
        assert!(
            !groups.grants(&scope("user/Condition")),
            "it asks for nothing"
        );
        assert!(groups.grants(&scope("user/Condition.r")));
        assert!(
            !groups.grants(&scope("user/Condition.rs")),
            "searching is given only where a=1"
        );
        assert!(groups.grants(&scope("user/Condition.rs?a=1")));
        assert!(!groups.grants(&scope("user/Condition.rs?a=2")));
    }

    #[test]
    fn parse_str_reads_as_php_does() {
        let c = parse_str("a.b=1&a.b=2&l[]=x&l[]=y&n[k]=v&s=%41+b");
        assert_eq!(c.get("a_b"), Some(&ConstraintValue::One("2".to_owned())));
        assert_eq!(
            c.get("l"),
            Some(&ConstraintValue::List(vec!["x".to_owned(), "y".to_owned()]))
        );
        assert_eq!(c.get("n"), Some(&ConstraintValue::Other));
        assert_eq!(c.get("s"), Some(&ConstraintValue::One("A b".to_owned())));
        assert!(list_has_context("openid  system/*.$export", "system"));
        assert!(!list_has_context("openid patient/x.rs", "user"));
    }
}

/// Properties over random input (the `tasks.md` "Fuzzing" item): a scope
/// comes from any client's registration, authorization or token request.
#[cfg(test)]
mod properties {
    use super::{ConstraintValue, Scope, parse_str, url_decode};
    use proptest::prelude::*;
    use std::fmt::Write as _;

    /// A context, a resource, and an ordered, non-empty subset of `cruds`.
    fn v2_scope() -> impl Strategy<Value = (String, String, String)> {
        (
            prop::sample::select(vec!["patient", "user", "system"]),
            "[A-Z][A-Za-z]{0,15}",
            prop::sample::subsequence(vec!['c', 'r', 'u', 'd', 's'], 1..=5),
        )
            .prop_map(|(context, resource, letters)| {
                (context.to_owned(), resource, letters.into_iter().collect())
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn any_scope_parses_or_is_refused(scope in ".{0,40}|[a-z_]{1,8}[/:][A-Za-z*_-]{0,10}(\\.[a-z$]{0,8})?(\\?.{0,16})?") {
            if let Ok(parsed) = Scope::parse(&scope) {
                prop_assert_eq!(parsed.identifier(), scope.as_str());
                prop_assert!(!parsed.context().is_empty());
                prop_assert!(scope.starts_with(parsed.context()));
                prop_assert!(parsed.contains(&parsed));
                let _ = parsed.lookup_key();
            }
        }

        #[test]
        fn a_v2_scope_reads_as_written((context, resource, letters) in v2_scope()) {
            let scope = format!("{context}/{resource}.{letters}");
            let parsed = Scope::parse(&scope).expect("a well-formed scope");
            prop_assert_eq!(parsed.context(), context.as_str());
            prop_assert_eq!(parsed.resource(), Some(resource.as_str()));
            prop_assert!(parsed.is_resource_permission());
            prop_assert_eq!(parsed.lookup_key(), format!("{context}/{resource}"));
            let p = parsed.permissions();
            prop_assert_eq!(
                [p.create, p.read, p.update, p.delete, p.search],
                ['c', 'r', 'u', 'd', 's'].map(|c| letters.contains(c))
            );
            // Every permission granted is contained by all of them.
            let all = Scope::parse(&format!("{context}/{resource}.cruds")).expect("cruds");
            prop_assert!(all.contains(&parsed));
        }

        #[test]
        fn letters_out_of_order_are_refused((context, resource, letters) in v2_scope()) {
            prop_assume!(letters.len() > 1);
            let reversed: String = letters.chars().rev().collect();
            let scope = format!("{context}/{resource}.{reversed}");
            prop_assert!(Scope::parse(&scope).is_err());
        }

        #[test]
        fn any_query_is_read_without_a_panic(query in ".{0,48}|([a-z.\\[\\] %+0-9A-F]{0,6}=[a-z%+0-9A-F]{0,6}&?){0,4}") {
            for name in parse_str(&query).keys() {
                prop_assert!(!name.is_empty());
                prop_assert!(!name.contains(['.', ' ']));
            }
        }

        #[test]
        fn percent_encoding_is_undone(text in ".{0,24}") {
            let mut encoded = String::new();
            for byte in text.bytes() {
                write!(encoded, "%{byte:02X}").expect("a String takes any write");
            }
            prop_assert_eq!(url_decode(&encoded), text.clone());
            let constraints = parse_str(&format!("name={encoded}"));
            prop_assert_eq!(constraints.get("name"), Some(&ConstraintValue::One(text)));
        }
    }
}
