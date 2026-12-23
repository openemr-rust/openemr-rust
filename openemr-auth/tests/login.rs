//! The login decision, step by step (`AC4.30`–`AC4.36`), against
//! `AuthUtils::confirmUserPassword` in OpenEMR 8.6.0.

use openemr_auth::login::{Action, Counter, Facts, Failure, Limits, Mode, decide, hash_valid};
use openemr_auth::{Algorithm, Policy, hash};

fn policy() -> Policy {
    Policy {
        algorithm: Algorithm::Bcrypt,
        bcrypt_cost: Some(4),
        argon2_memory: None,
        argon2_time: None,
        argon2_threads: None,
        sha512_rounds: 100_000,
    }
}

fn facts() -> Facts {
    Facts {
        ip: "192.0.2.1".to_owned(),
        ip_counter: Counter::default(),
        user_active: Some(true),
        auth_group: Some("Default".to_owned()),
        acl_groups: 1,
        stored_hash: Some(hash(&policy(), "s3cret!").expect("hash")),
        user_counter: Counter::default(),
        days_since_password_change: Some(10),
        expiration_days: 0,
        grace_days: 0,
        uses_ldap: false,
    }
}

fn limits() -> Limits {
    Limits {
        user_max_failed: 3,
        user_reset_seconds: 0,
        ip_max_failed: 10,
        ip_reset_seconds: 0,
        clear_ip_on_success: false,
    }
}

fn log(event: &'static str, group: &str, success: bool, comment: &str) -> Action {
    Action::Log {
        event,
        group: group.to_owned(),
        success,
        comment: comment.to_owned(),
    }
}

#[test]
fn a_good_login_resets_the_user_counter_and_logs_success() {
    let out = decide(
        Mode::Login,
        "alice",
        "s3cret!",
        &facts(),
        &limits(),
        &policy(),
    );
    assert_eq!(out.failure, None);
    assert_eq!(out.group.as_deref(), Some("Default"));
    assert_eq!(
        out.actions,
        vec![
            Action::ResetUserFailures,
            log("login", "Default", true, "success: 192.0.2.1")
        ]
    );
}

#[test]
fn a_wrong_password_counts_against_user_and_address_without_delay() {
    let out = decide(Mode::Login, "alice", "nope", &facts(), &limits(), &policy());
    assert_eq!(out.failure, Some(Failure::WrongPassword));
    assert_eq!(
        out.actions,
        vec![
            Action::IncrementUserFailures,
            Action::IncrementIpFailures,
            log(
                "login",
                "Default",
                false,
                "failure: 192.0.2.1. user password incorrect"
            ),
        ]
    );
}

#[test]
fn an_unknown_user_counts_the_address_and_delays() {
    let mut f = facts();
    f.user_active = None;
    let out = decide(Mode::Api, "mallory", "x", &f, &limits(), &policy());
    assert_eq!(out.failure, Some(Failure::NoUser));
    assert_eq!(
        out.actions,
        vec![
            Action::IncrementIpFailures,
            log("api", "", false, "API failure: 192.0.2.1. user not found"),
            Action::PreventTimingAttack,
        ]
    );
}

#[test]
fn the_password_zero_is_empty_as_in_php() {
    let out = decide(Mode::Login, "alice", "0", &facts(), &limits(), &policy());
    assert_eq!(out.failure, Some(Failure::Empty));
}

#[test]
fn a_locked_user_is_refused_even_with_the_right_password_and_notified_once() {
    let mut f = facts();
    f.user_counter = Counter {
        failures: 3,
        seconds_since_last: Some(5),
        ..Counter::default()
    };
    let out = decide(Mode::Login, "alice", "s3cret!", &f, &limits(), &policy());
    assert_eq!(out.failure, Some(Failure::UserLocked));
    assert_eq!(
        out.actions,
        vec![
            Action::IncrementUserFailures,
            Action::IncrementIpFailures,
            log(
                "login",
                "Default",
                false,
                "failure: 192.0.2.1. user exceeded maximum number of failed logins"
            ),
            Action::NotifyUserBlock,
            Action::PreventTimingAttack,
        ]
    );
    f.user_counter.block_emailed = true;
    let again = decide(Mode::Login, "alice", "s3cret!", &f, &limits(), &policy());
    assert!(
        !again.actions.contains(&Action::NotifyUserBlock),
        "notified once"
    );
}

#[test]
fn a_lockout_ends_after_the_reset_window() {
    let mut f = facts();
    f.user_counter = Counter {
        failures: 3,
        seconds_since_last: Some(601),
        ..Counter::default()
    };
    let l = Limits {
        user_reset_seconds: 600,
        ..limits()
    };
    let out = decide(Mode::Login, "alice", "s3cret!", &f, &l, &policy());
    assert_eq!(out.failure, None);
    assert_eq!(
        out.actions[0],
        Action::ResetUserFailures,
        "the window reset comes first"
    );
    f.user_counter.seconds_since_last = Some(600);
    assert_eq!(
        decide(Mode::Login, "alice", "s3cret!", &f, &l, &policy()).failure,
        Some(Failure::UserLocked),
        "strictly after"
    );
}

#[test]
fn a_manual_ip_block_applies_whatever_the_count_unless_ip_checks_are_off() {
    let mut f = facts();
    f.ip_counter = Counter {
        force_block: true,
        no_timing_defence: true,
        ..Counter::default()
    };
    let out = decide(Mode::Login, "alice", "s3cret!", &f, &limits(), &policy());
    assert_eq!(out.failure, Some(Failure::IpForceBlocked));
    assert_eq!(
        out.actions,
        vec![
            Action::IncrementIpFailures,
            log(
                "login",
                "",
                false,
                "failure: 192.0.2.1. IP address has been manually blocked"
            ),
        ],
        "no timing defence for this address"
    );
    let off = Limits {
        ip_max_failed: 0,
        ..limits()
    };
    assert_eq!(
        decide(Mode::Login, "alice", "s3cret!", &f, &off, &policy()).failure,
        None
    );
}

#[test]
fn an_address_over_the_limit_is_notified_then_delayed() {
    let mut f = facts();
    f.ip_counter = Counter {
        failures: 10,
        seconds_since_last: Some(1),
        ..Counter::default()
    };
    let out = decide(Mode::Login, "alice", "s3cret!", &f, &limits(), &policy());
    assert_eq!(out.failure, Some(Failure::IpLocked));
    assert_eq!(
        out.actions,
        vec![
            Action::IncrementIpFailures,
            log(
                "login",
                "",
                false,
                "failure: 192.0.2.1. IP address exceeded maximum number of failed logins"
            ),
            Action::NotifyIpBlock,
            Action::PreventTimingAttack,
        ]
    );
}

#[test]
fn other_checks_neither_count_nor_rehash() {
    let mut f = facts();
    f.user_counter.failures = 99;
    f.ip_counter.failures = 99;
    f.stored_hash = Some(
        hash(
            &Policy {
                bcrypt_cost: Some(5),
                ..policy()
            },
            "s3cret!",
        )
        .expect("hash"),
    );
    let out = decide(Mode::Other, "alice", "s3cret!", &f, &limits(), &policy());
    assert_eq!(out.failure, None);
    assert_eq!(
        out.actions,
        vec![log("auth", "Default", true, "Auth success: 192.0.2.1")]
    );
    let wrong = decide(Mode::Other, "alice", "nope", &f, &limits(), &policy());
    assert_eq!(
        wrong.actions,
        vec![log(
            "auth",
            "Default",
            false,
            "Auth failure: 192.0.2.1. user password incorrect"
        )]
    );
}

#[test]
fn an_outdated_hash_is_rehashed_even_if_the_password_then_turns_out_expired() {
    let mut f = facts();
    f.stored_hash = Some(
        hash(
            &Policy {
                bcrypt_cost: Some(5),
                ..policy()
            },
            "s3cret!",
        )
        .expect("hash"),
    );
    f.expiration_days = 90;
    f.grace_days = 5;
    f.days_since_password_change = Some(96);
    let out = decide(Mode::Login, "alice", "s3cret!", &f, &limits(), &policy());
    assert_eq!(out.failure, Some(Failure::Expired));
    assert_eq!(
        out.actions,
        vec![
            Action::Rehash,
            Action::IncrementIpFailures,
            log(
                "login",
                "Default",
                false,
                "failure: 192.0.2.1. user password is expired"
            ),
        ]
    );
    f.days_since_password_change = Some(95);
    assert_eq!(
        decide(Mode::Login, "alice", "s3cret!", &f, &limits(), &policy()).failure,
        None,
        "the last grace day still works"
    );
}

#[test]
fn a_hash_php_does_not_recognise_is_refused_before_verifying() {
    // PHP's password_get_info knows $2y$ bcrypt, not $2b$.
    let mut f = facts();
    let good = f.stored_hash.clone().expect("hash");
    f.stored_hash = Some(format!("{}{}", "$2b$", &good[4..]));
    assert!(!hash_valid(f.stored_hash.as_deref().expect("hash")));
    let out = decide(Mode::Login, "alice", "s3cret!", &f, &limits(), &policy());
    assert_eq!(out.failure, Some(Failure::InvalidHash));
}

/// A change to the facts.
type Change = fn(&mut Facts);

#[test]
fn every_early_refusal_has_its_log_text() {
    let cases: [(Change, Failure, &str); 5] = [
        (
            |f| f.user_active = Some(false),
            Failure::Inactive,
            "user not active",
        ),
        (
            |f| f.auth_group = None,
            Failure::NoGroup,
            "user not found in a group",
        ),
        (
            |f| f.acl_groups = 0,
            Failure::NoAclGroup,
            "user not in any phpGACL groups",
        ),
        (
            |f| f.stored_hash = None,
            Failure::NoCredentials,
            "user credentials not found",
        ),
        (
            |f| f.uses_ldap = true,
            Failure::LdapUnsupported,
            "user failed ldap authentication",
        ),
    ];
    for (change, failure, text) in cases {
        let mut f = facts();
        change(&mut f);
        let out = decide(Mode::Login, "alice", "s3cret!", &f, &limits(), &policy());
        assert_eq!(out.failure, Some(failure));
        assert!(
            out.actions
                .iter()
                .any(|a| matches!(a, Action::Log { comment, .. } if comment.ends_with(text))),
            "{text}"
        );
    }
}

/// Expiry counts from the day after the last allowed one; a setting that is
/// off or negative, an LDAP user and an unknown date never expire
/// (`AC4.33`, `checkPasswordNotExpired`).
#[test]
fn a_password_expires_after_its_days_and_grace() {
    let expired = |days: i64, grace: i64, since: Option<i64>, ldap: bool| {
        let facts = Facts {
            expiration_days: days,
            grace_days: grace,
            days_since_password_change: since,
            uses_ldap: ldap,
            ..facts()
        };
        let out = decide(
            Mode::Login,
            "alice",
            "s3cret!",
            &facts,
            &limits(),
            &policy(),
        );
        out.failure == Some(Failure::Expired)
    };
    assert!(!expired(90, 30, Some(120), false), "the last day of grace");
    assert!(expired(90, 30, Some(121), false), "the day after");
    assert!(!expired(90, 0, Some(90), false), "no grace, the last day");
    assert!(expired(90, 0, Some(91), false), "no grace, the day after");
    assert!(expired(1, 0, Some(2), false));
    assert!(!expired(0, 30, Some(9_999), false), "expiry is off");
    assert!(!expired(-1, 30, Some(9_999), false), "not a number of days");
    assert!(!expired(90, -1, Some(9_999), false), "not a number of days");
    assert!(
        !expired(90, 30, Some(9_999), true),
        "LDAP keeps the password"
    );
    assert!(!expired(90, 30, None, false), "no date of change");
}

/// `AC4.34`: what `password_get_info` knows, and the two older forms.
#[test]
fn each_kind_of_hash_openemr_knows_is_valid() {
    let bcrypt = format!("$2y$12${}", "a".repeat(53));
    for hash in [
        bcrypt.as_str(),
        "$argon2i$v=19$m=65536,t=4,p=1$c2FsdA$aGFzaA",
        "$argon2id$v=19$m=65536,t=4,p=1$c2FsdA$aGFzaA",
        "$2a$05$abc",
        "$6$rounds=100000$salt$hash",
    ] {
        assert!(hash_valid(hash), "{hash}");
    }
    for hash in [
        &bcrypt[..59],
        &"a".repeat(60),
        "$2a$12$abc",
        "$6$salt$hash",
        "$1$salt$hash",
        "",
    ] {
        assert!(!hash_valid(hash), "{hash}");
    }
}
