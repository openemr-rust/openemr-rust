//! The login decision of OpenEMR's `AuthUtils::confirmUserPassword`
//! (`AC4.30`–`AC4.36`), as a pure function: the caller reads the facts
//! from the database, and performs the returned actions in order.

use crate::{Policy, needs_rehash, verify};

/// Which kind of check this is; it decides counters and log text (`AC4.30`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The login screen: event `login`.
    Login,
    /// The API password grant: event `api`; success is logged by the caller.
    Api,
    /// Re-entering a password inside the application, such as to e-sign:
    /// event `auth`; no counters, no rehash.
    Other,
}

impl Mode {
    fn event(self) -> &'static str {
        match self {
            Mode::Login => "login",
            Mode::Api => "api",
            Mode::Other => "auth",
        }
    }

    fn failure(self) -> &'static str {
        match self {
            Mode::Login => "failure",
            Mode::Api => "API failure",
            Mode::Other => "Auth failure",
        }
    }

    /// Login and API checks count failures; others do not.
    fn counts(self) -> bool {
        self != Mode::Other
    }
}

/// The lockout globals (`AC4.33`). `0` turns a check off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Limits {
    /// `password_max_failed_logins`.
    pub user_max_failed: i64,
    /// `time_reset_password_max_failed_logins`, seconds.
    pub user_reset_seconds: i64,
    /// `ip_max_failed_logins`.
    pub ip_max_failed: i64,
    /// `ip_time_reset_password_max_failed_logins`, seconds.
    pub ip_reset_seconds: i64,
    /// `clear_ip_counter_on_auth_success`.
    pub clear_ip_on_success: bool,
}

/// A failure counter row: `users_secure` or `ip_tracking`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counter {
    /// `login_fail_counter` or `ip_login_fail_counter`.
    pub failures: i64,
    /// Seconds since the last failure; `None` when there was none.
    pub seconds_since_last: Option<i64>,
    /// `auto_block_emailed` or `ip_auto_block_emailed`.
    pub block_emailed: bool,
    /// `ip_force_block` (IP rows only).
    pub force_block: bool,
    /// `ip_no_prevent_timing_attack` (IP rows only).
    pub no_timing_defence: bool,
}

/// What the database holds about this attempt (`AC4.31`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// The client address as logged (`ip_string`).
    pub ip: String,
    /// The `ip_tracking` row for the address.
    pub ip_counter: Counter,
    /// `users.active` for the username, compared byte for byte; `None`
    /// when there is no such user.
    pub user_active: Option<bool>,
    /// The user's group in `groups` (`getAuthGroupForUser`).
    pub auth_group: Option<String>,
    /// How many phpGACL groups hold the user (`aclGetGroupTitles`).
    pub acl_groups: usize,
    /// `users_secure.password`; `None` when the row or the value is missing.
    pub stored_hash: Option<String>,
    /// The `users_secure` failure counter.
    pub user_counter: Counter,
    /// Days from `users_secure.last_update_password` to today; `None` when
    /// unknown.
    pub days_since_password_change: Option<i64>,
    /// `password_expiration_days`; `0` turns expiry off.
    pub expiration_days: i64,
    /// `password_grace_time`, days.
    pub grace_days: i64,
    /// The user authenticates against LDAP (`useActiveDirectory`).
    pub uses_ldap: bool,
}

/// Why a login failed. The log text is fixed by OpenEMR (`AC4.35`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The address is blocked by hand.
    IpForceBlocked,
    /// The address has too many failures.
    IpLocked,
    /// No username or no password.
    Empty,
    /// No such user.
    NoUser,
    /// `users.active` is not 1.
    Inactive,
    /// The user is in no `groups` row.
    NoGroup,
    /// The user is in no phpGACL group.
    NoAclGroup,
    /// No `users_secure` row or password.
    NoCredentials,
    /// The user has too many failures.
    UserLocked,
    /// LDAP is not implemented (`AC4.36`).
    LdapUnsupported,
    /// The stored hash is not one `AuthHash::hashValid` accepts.
    InvalidHash,
    /// The password is wrong.
    WrongPassword,
    /// The password is past expiry plus grace.
    Expired,
}

impl Failure {
    /// The text after `<failure>: <ip>. ` in the audit log.
    #[must_use]
    pub fn log_text(self) -> &'static str {
        match self {
            Failure::IpForceBlocked => "IP address has been manually blocked",
            Failure::IpLocked => "IP address exceeded maximum number of failed logins",
            Failure::Empty => "empty username or password",
            Failure::NoUser => "user not found",
            Failure::Inactive => "user not active",
            Failure::NoGroup => "user not found in a group",
            Failure::NoAclGroup => "user not in any phpGACL groups",
            Failure::NoCredentials => "user credentials not found",
            Failure::UserLocked => "user exceeded maximum number of failed logins",
            Failure::LdapUnsupported => "user failed ldap authentication",
            Failure::InvalidHash => "user stored password hash is invalid",
            Failure::WrongPassword => "user password incorrect",
            Failure::Expired => "user password is expired",
        }
    }
}

/// A side effect the caller performs, in order (`AC4.32`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// `incrementIpLoginFailedCounter`.
    IncrementIpFailures,
    /// `incrementLoginFailedCounter`.
    IncrementUserFailures,
    /// `resetLoginFailedCounter`.
    ResetUserFailures,
    /// `resetIpLoginFailedCounter`.
    ResetIpFailures,
    /// `notifyIpBlock`: email the administrator once.
    NotifyIpBlock,
    /// `notifyUserBlock`: email the administrator once.
    NotifyUserBlock,
    /// `preventTimingAttack`: verify a dummy hash so a refusal takes as
    /// long as a wrong password.
    PreventTimingAttack,
    /// Replace `users_secure.password` with a new hash of the password.
    Rehash,
    /// An `EventAuditLogger::newEvent` row.
    Log {
        /// `event`.
        event: &'static str,
        /// `groupname`, empty before the group is known.
        group: String,
        /// `success`.
        success: bool,
        /// `comments`.
        comment: String,
    },
}

/// The outcome: success, or the failure, and the actions to perform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// `None` on success.
    pub failure: Option<Failure>,
    /// The user's group on success.
    pub group: Option<String>,
    /// Side effects, in order.
    pub actions: Vec<Action>,
}

/// A counter check (`checkLoginFailedCounter`, `checkIpLoginFailedCounter`).
enum Check {
    Pass,
    /// Passed because the lockout window ran out; reset the counter.
    PassAfterReset,
    Blocked {
        email: bool,
    },
}

fn check(counter: &Counter, max: i64, reset_seconds: i64) -> Check {
    if max == 0 || counter.failures < max {
        return Check::Pass;
    }
    // PHP empty(): a zero or missing elapsed time never resets.
    if reset_seconds > 0
        && counter
            .seconds_since_last
            .is_some_and(|s| s != 0 && s > reset_seconds)
    {
        return Check::PassAfterReset;
    }
    Check::Blocked {
        email: !counter.block_emailed,
    }
}

/// `AuthHash::hashValid`: PHP's `password_get_info` knows the algorithm,
/// or it is a legacy `$2a$05$` or a `$6$rounds=` hash (`AC4.34`).
#[must_use]
pub fn hash_valid(hash: &str) -> bool {
    (hash.len() == 60 && hash.starts_with("$2y$"))
        || hash.starts_with("$argon2i$")
        || hash.starts_with("$argon2id$")
        || hash.starts_with("$2a$05$")
        || hash.starts_with("$6$rounds=")
}

/// Password expiry (`checkPasswordNotExpired`, `AC4.33`): expired when
/// today is after the change date plus expiry plus grace. LDAP users and an
/// unknown change date never expire.
fn expired(facts: &Facts) -> bool {
    if facts.expiration_days == 0
        || facts.uses_ldap
        || facts.expiration_days < 0
        || facts.grace_days < 0
    {
        return false;
    }
    facts
        .days_since_password_change
        .is_some_and(|days| days > facts.expiration_days + facts.grace_days)
}

struct Run {
    mode: Mode,
    ip: String,
    actions: Vec<Action>,
}

impl Run {
    fn fail(&mut self, failure: Failure, group: &str, timing: bool) -> Outcome {
        self.actions.push(Action::Log {
            event: self.mode.event(),
            group: group.to_owned(),
            success: false,
            comment: format!(
                "{}: {}. {}",
                self.mode.failure(),
                self.ip,
                failure.log_text()
            ),
        });
        if timing {
            self.actions.push(Action::PreventTimingAttack);
        }
        Outcome {
            failure: Some(failure),
            group: None,
            actions: std::mem::take(&mut self.actions),
        }
    }

    fn address(&mut self, facts: &Facts, limits: &Limits) -> Option<Outcome> {
        // A manual block applies whatever the count, but only while the IP
        // check is on.
        let ip_check = if limits.ip_max_failed != 0 && facts.ip_counter.force_block {
            Check::Blocked { email: false }
        } else {
            check(
                &facts.ip_counter,
                limits.ip_max_failed,
                limits.ip_reset_seconds,
            )
        };
        match ip_check {
            Check::Pass => {}
            Check::PassAfterReset => self.actions.push(Action::ResetIpFailures),
            Check::Blocked { email } => {
                self.actions.push(Action::IncrementIpFailures);
                if facts.ip_counter.force_block {
                    let timing = !facts.ip_counter.no_timing_defence;
                    return Some(self.fail(Failure::IpForceBlocked, "", timing));
                }
                if email {
                    // OpenEMR logs, then notifies, then delays.
                    let mut outcome = self.fail(Failure::IpLocked, "", false);
                    outcome.actions.push(Action::NotifyIpBlock);
                    outcome.actions.push(Action::PreventTimingAttack);
                    return Some(outcome);
                }
                return Some(self.fail(Failure::IpLocked, "", true));
            }
        }
        None
    }

    fn user_counter(&mut self, facts: &Facts, limits: &Limits, group: &str) -> Option<Outcome> {
        match check(
            &facts.user_counter,
            limits.user_max_failed,
            limits.user_reset_seconds,
        ) {
            Check::Pass => {}
            Check::PassAfterReset => self.actions.push(Action::ResetUserFailures),
            Check::Blocked { email } => {
                self.actions.push(Action::IncrementUserFailures);
                self.actions.push(Action::IncrementIpFailures);
                let mut outcome = self.fail(Failure::UserLocked, group, false);
                if email {
                    outcome.actions.push(Action::NotifyUserBlock);
                }
                outcome.actions.push(Action::PreventTimingAttack);
                return Some(outcome);
            }
        }
        None
    }

    fn succeed(mut self, limits: &Limits, group: &str) -> Outcome {
        if self.mode.counts() {
            self.actions.push(Action::ResetUserFailures);
            if limits.clear_ip_on_success {
                self.actions.push(Action::ResetIpFailures);
            }
        }
        match self.mode {
            Mode::Login => self.actions.push(Action::Log {
                event: "login",
                group: group.to_owned(),
                success: true,
                comment: format!("success: {}", self.ip),
            }),
            Mode::Other => self.actions.push(Action::Log {
                event: "auth",
                group: group.to_owned(),
                success: true,
                comment: format!("Auth success: {}", self.ip),
            }),
            Mode::Api => {}
        }
        Outcome {
            failure: None,
            group: Some(group.to_owned()),
            actions: self.actions,
        }
    }

    fn count_ip(&mut self) {
        if self.mode.counts() {
            self.actions.push(Action::IncrementIpFailures);
        }
    }
}

/// Decide a login as `AuthUtils::confirmUserPassword` does (`AC4.30`–`AC4.35`).
#[must_use]
pub fn decide(
    mode: Mode,
    username: &str,
    password: &str,
    facts: &Facts,
    limits: &Limits,
    policy: &Policy,
) -> Outcome {
    let mut run = Run {
        mode,
        ip: facts.ip.clone(),
        actions: Vec::new(),
    };
    // 1. The address (login and API only).
    if mode.counts()
        && let Some(outcome) = run.address(facts, limits)
    {
        return outcome;
    }
    // 2. Something to check. PHP empty(): "0" is empty.
    let empty = |s: &str| s.is_empty() || s == "0";
    if empty(username) || empty(password) {
        run.count_ip();
        return run.fail(Failure::Empty, "", true);
    }
    // 3. The user exists and is active.
    match facts.user_active {
        None => {
            run.count_ip();
            return run.fail(Failure::NoUser, "", true);
        }
        Some(false) => {
            run.count_ip();
            return run.fail(Failure::Inactive, "", true);
        }
        Some(true) => {}
    }
    // 4. A group, and 5. a phpGACL group.
    let Some(group) = facts.auth_group.as_deref().filter(|g| !empty(g)) else {
        run.count_ip();
        return run.fail(Failure::NoGroup, "", true);
    };
    if facts.acl_groups == 0 {
        run.count_ip();
        return run.fail(Failure::NoAclGroup, group, true);
    }
    // 6. Credentials.
    let Some(stored) = facts.stored_hash.as_deref().filter(|h| !empty(h)) else {
        run.count_ip();
        return run.fail(Failure::NoCredentials, group, true);
    };
    // 7. The user's failure counter (login and API only).
    if mode.counts()
        && let Some(outcome) = run.user_counter(facts, limits, group)
    {
        return outcome;
    }
    // 8. The password.
    if facts.uses_ldap {
        if mode.counts() {
            run.actions.push(Action::IncrementUserFailures);
            run.actions.push(Action::IncrementIpFailures);
        }
        return run.fail(Failure::LdapUnsupported, group, false);
    }
    if !hash_valid(stored) {
        run.count_ip();
        return run.fail(Failure::InvalidHash, group, true);
    }
    if !verify(password, stored) {
        if mode.counts() {
            run.actions.push(Action::IncrementUserFailures);
            run.actions.push(Action::IncrementIpFailures);
        }
        return run.fail(Failure::WrongPassword, group, false);
    }
    // 9. Rehash (login and API only).
    if mode.counts() && needs_rehash(policy, stored) {
        run.actions.push(Action::Rehash);
    }
    // 10. Expiry.
    if expired(facts) {
        run.count_ip();
        return run.fail(Failure::Expired, group, false);
    }
    // Passed.
    run.succeed(limits, group)
}
