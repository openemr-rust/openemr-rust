//! The database side of login (`AC4.37`–`AC4.40`): read the settings and
//! the facts `openemr_auth::login::decide` needs, and perform the actions it
//! returns that change the database.

use openemr_auth::login::{Action, Counter, Facts, Limits, Mode, Outcome, decide};
use openemr_auth::{Policy, hash, verify};
use sqlx::PgConnection;
use std::sync::{LazyLock, Mutex, PoisonError};
use tokio::sync::Semaphore;

use crate::Error;

/// How many passwords are hashed at once: one for each processor. Others
/// wait, and the rest of the server goes on (`AC4.189`).
static HASHING: LazyLock<Semaphore> = LazyLock::new(|| {
    Semaphore::new(std::thread::available_parallelism().map_or(2, std::num::NonZero::get))
});

/// The hash that `PreventTimingAttack` checks against, and the policy it was
/// made with.
static DUMMY: Mutex<Option<(Policy, String)>> = Mutex::new(None);

/// Do `work`, which hashes a password and takes as long as that takes, on a
/// thread that serves no request (`AC4.189`).
async fn hashing<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, Error> {
    let _turn = HASHING
        .acquire()
        .await
        .map_err(|_| Error::Transport("cannot hash a password"))?;
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| Error::Transport("cannot hash a password"))
}

/// Check a password no one has, so that an unknown username takes as long as
/// a wrong password (`AuthUtils::preventTimingAttack`). Its hash is made once
/// for a policy: making it each time would take twice as long, and tell.
fn dummy_check(policy: &Policy) {
    let mut dummy = DUMMY.lock().unwrap_or_else(PoisonError::into_inner);
    if dummy
        .as_ref()
        .is_none_or(|(made_with, _)| made_with != policy)
    {
        *dummy = hash(policy, "heyheyhey").ok().map(|made| (*policy, made));
    }
    let made = dummy.as_ref().map(|(_, made)| made.clone());
    drop(dummy);
    if let Some(made) = made {
        let _ = verify("heyheyhey-not", &made);
    }
}

/// The address OpenEMR records when none is known.
const BLANK_ADDRESS: &str = "blank";

/// A global as `OEGlobalsBag` gives it: the `globals` row with the lowest
/// `gl_index`, or OpenEMR's default when there is no row (`AC4.38`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn global(conn: &mut PgConnection, name: &str, default: &str) -> Result<String, Error> {
    let value = sqlx::query_scalar!(
        "SELECT gl_value FROM globals WHERE gl_name = $1 ORDER BY gl_index LIMIT 1",
        name
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(value.unwrap_or_else(|| default.to_owned()))
}

/// PHP's `(int)` cast of a string: leading whitespace, an optional sign,
/// then digits; anything else is 0 (`getInt`).
#[must_use]
pub fn php_int(value: &str) -> i64 {
    let trimmed = value.trim_start();
    let (sign, digits) = match trimmed.as_bytes().first() {
        Some(b'-') => (-1, &trimmed[1..]),
        Some(b'+') => (1, &trimmed[1..]),
        _ => (1, trimmed),
    };
    let end = digits.bytes().take_while(u8::is_ascii_digit).count();
    digits[..end].parse::<i64>().map_or(0, |n| sign * n)
}

/// A count OpenEMR uses only when `check_integer` passes (digits only);
/// anything else turns the check off.
fn digits_or_zero(value: &str) -> i64 {
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        value.parse().unwrap_or(0)
    } else {
        0
    }
}

/// PHP's truthiness of a global (`getBoolean`): not "", "0".
/// A PHP boolean global: `"1"` and other truthy strings are true.
#[must_use]
pub fn php_bool(value: &str) -> bool {
    !value.is_empty() && value != "0"
}

/// The login settings, from the globals (`AC4.38`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Failure limits.
    pub limits: Limits,
    /// `password_expiration_days`.
    pub expiration_days: i64,
    /// `password_grace_time`.
    pub grace_days: i64,
    /// `gbl_ldap_enabled`.
    pub ldap_enabled: bool,
    /// `gbl_ldap_exclusions`, comma-separated usernames.
    pub ldap_exclusions: Vec<String>,
    /// The hash policy (`AC4.22`).
    pub policy: Policy,
    /// `patient_reminder_sender_email`: the sender of block notices.
    pub notice_sender: String,
    /// `practice_return_email_path`: where block notices go (`AC4.50`).
    pub notice_recipient: String,
    /// The rules for a new password (`AC4.51`).
    pub rules: openemr_auth::rules::Rules,
}

/// The globals login reads, with OpenEMR 8.6.0's defaults from
/// `library/globals.inc.php`.
pub const DEFAULTS: [(&str, &str); 22] = [
    ("gbl_minimum_password_length", "9"),
    ("gbl_maximum_password_length", "72"),
    ("secure_password", "1"),
    ("password_history", "5"),
    ("patient_reminder_sender_email", ""),
    ("practice_return_email_path", ""),
    ("password_max_failed_logins", "20"),
    ("time_reset_password_max_failed_logins", "3600"),
    ("ip_max_failed_logins", "100"),
    ("ip_time_reset_password_max_failed_logins", "3600"),
    ("clear_ip_counter_on_auth_success", "1"),
    ("password_expiration_days", "180"),
    ("password_grace_time", "30"),
    ("gbl_ldap_enabled", "0"),
    ("gbl_ldap_exclusions", ""),
    ("gbl_auth_hash_algo", "DEFAULT"),
    ("gbl_auth_bcrypt_hash_cost", "DEFAULT"),
    ("gbl_auth_argon_hash_memory_cost", "DEFAULT"),
    ("gbl_auth_argon_hash_time_cost", "DEFAULT"),
    ("gbl_auth_argon_hash_thread_cost", "DEFAULT"),
    ("gbl_auth_sha512_rounds", "100000"),
    ("gbl_debug_hash_verify_execution_time", "0"),
];

/// Read [`Settings`] from the `globals` table.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn settings(conn: &mut PgConnection) -> Result<Settings, Error> {
    let mut values = std::collections::HashMap::new();
    for (name, default) in DEFAULTS {
        values.insert(name, global(conn, name, default).await?);
    }
    let get = |name: &str| values.get(name).map_or("", String::as_str);
    Ok(Settings {
        limits: Limits {
            user_max_failed: php_int(get("password_max_failed_logins")),
            user_reset_seconds: php_int(get("time_reset_password_max_failed_logins")),
            ip_max_failed: php_int(get("ip_max_failed_logins")),
            ip_reset_seconds: php_int(get("ip_time_reset_password_max_failed_logins")),
            clear_ip_on_success: php_bool(get("clear_ip_counter_on_auth_success")),
        },
        expiration_days: php_int(get("password_expiration_days")),
        grace_days: php_int(get("password_grace_time")),
        ldap_enabled: php_bool(get("gbl_ldap_enabled")),
        ldap_exclusions: get("gbl_ldap_exclusions")
            .split(',')
            .map(|s| s.trim().to_owned())
            .collect(),
        rules: openemr_auth::rules::Rules {
            min_length: digits_or_zero(get("gbl_minimum_password_length")),
            max_length: digits_or_zero(get("gbl_maximum_password_length")),
            strong: php_bool(get("secure_password")),
            history: digits_or_zero(get("password_history")),
        },
        notice_sender: get("patient_reminder_sender_email").to_owned(),
        notice_recipient: get("practice_return_email_path").to_owned(),
        policy: Policy::from_globals(|name| values.get(name).map(String::as_str)),
    })
}

pub(crate) fn address(ip: &str) -> &str {
    if ip.is_empty() { BLANK_ADDRESS } else { ip }
}

/// Where an attempt comes from (`collectIpAddresses`, `AC4.41`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Client {
    /// The peer address (`REMOTE_ADDR`): the key of the address counter.
    pub remote_addr: String,
    /// The `X-Forwarded-For` header, as sent. It is only ever logged:
    /// a client can write anything there.
    pub forwarded_for: Option<String>,
}

impl Client {
    /// The text the audit log names the client by (`ip_string`):
    /// `REMOTE_ADDR (X-Forwarded-For)`, or the address alone.
    #[must_use]
    pub fn display(&self) -> String {
        match self
            .forwarded_for
            .as_deref()
            .filter(|f| !f.is_empty() && *f != "0")
        {
            Some(forwarded) => format!("{} ({forwarded})", self.remote_addr),
            None => self.remote_addr.clone(),
        }
    }
}

async fn read_facts(
    conn: &mut PgConnection,
    username: &str,
    client: &Client,
    settings: &Settings,
) -> Result<Facts, Error> {
    let ip = client.remote_addr.as_str();
    let ip_row = sqlx::query!(
        r#"SELECT ip_login_fail_counter, ip_auto_block_emailed, ip_force_block, ip_no_prevent_timing_attack,
                  trunc(EXTRACT(EPOCH FROM (LOCALTIMESTAMP(0) - ip_last_login_fail)))::int8 AS seconds
           FROM ip_tracking WHERE ip_string = $1"#,
        address(ip)
    )
    .fetch_optional(&mut *conn)
    .await?;
    let ip_counter = ip_row.map_or_else(Counter::default, |row| Counter {
        failures: row.ip_login_fail_counter.unwrap_or(0),
        seconds_since_last: row.seconds,
        block_emailed: row.ip_auto_block_emailed.unwrap_or(0) != 0,
        force_block: row.ip_force_block == Some(1),
        no_timing_defence: row.ip_no_prevent_timing_attack == Some(1),
    });
    let user_active = sqlx::query_scalar!(
        "SELECT active FROM users WHERE username = $1 ORDER BY id LIMIT 1",
        username
    )
    .fetch_optional(&mut *conn)
    .await?
    .map(|active| active == 1);
    let auth_group = sqlx::query_scalar!(
        r#"SELECT name FROM groups WHERE "user" = $1 ORDER BY id LIMIT 1"#,
        username
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten();
    let acl_groups = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM gacl_groups_aro_map gm JOIN gacl_aro o ON o.id = gm.aro_id
           WHERE o.section_value = 'users' AND o.value = $1"#,
        username
    )
    .fetch_one(&mut *conn)
    .await?;
    let secure = sqlx::query!(
        r#"SELECT password, login_fail_counter, auto_block_emailed,
                  trunc(EXTRACT(EPOCH FROM (LOCALTIMESTAMP(0) - last_login_fail)))::int8 AS seconds,
                  (CURRENT_DATE - last_update_password::date) AS days
           FROM users_secure WHERE username = $1 ORDER BY id LIMIT 1"#,
        username
    )
    .fetch_optional(&mut *conn)
    .await?;
    let uses_ldap =
        settings.ldap_enabled && !settings.ldap_exclusions.iter().any(|ex| ex == username);
    Ok(Facts {
        ip: client.display(),
        ip_counter,
        user_active,
        auth_group,
        acl_groups: usize::try_from(acl_groups).unwrap_or(0),
        stored_hash: secure.as_ref().and_then(|s| s.password.clone()),
        user_counter: secure.as_ref().map_or_else(Counter::default, |s| Counter {
            failures: i64::from(s.login_fail_counter.unwrap_or(0)),
            seconds_since_last: s.seconds,
            block_emailed: s.auto_block_emailed.unwrap_or(0) != 0,
            ..Counter::default()
        }),
        days_since_password_change: secure.as_ref().and_then(|s| s.days).map(i64::from),
        expiration_days: settings.expiration_days,
        grace_days: settings.grace_days,
        uses_ldap,
    })
}

/// Try a login (`AC4.39`): record the address, read the facts, decide, and
/// perform the actions that change the database, all on `conn`; run it in
/// a transaction. The outcome's [`Action::Log`] and the notification
/// actions are left to the caller (`AC4.40`).
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails; nothing is granted then.
pub async fn attempt(
    conn: &mut PgConnection,
    mode: Mode,
    username: &str,
    password: &str,
    client: &Client,
    settings: &Settings,
) -> Result<Outcome, Error> {
    let ip = client.remote_addr.as_str();
    if mode != Mode::Other {
        sqlx::query!(
            "INSERT INTO ip_tracking (ip_string) VALUES ($1) ON CONFLICT (ip_string) DO NOTHING",
            address(ip)
        )
        .execute(&mut *conn)
        .await?;
    }
    let facts = read_facts(conn, username, client, settings).await?;
    let (name, typed) = (username.to_owned(), password.to_owned());
    let (limits, policy) = (settings.limits, settings.policy);
    let outcome = hashing(move || decide(mode, &name, &typed, &facts, &limits, &policy)).await?;
    for action in &outcome.actions {
        perform(conn, action, username, password, client, settings).await?;
    }
    Ok(outcome)
}

async fn perform(
    conn: &mut PgConnection,
    action: &Action,
    username: &str,
    password: &str,
    client: &Client,
    settings: &Settings,
) -> Result<(), Error> {
    let ip = address(&client.remote_addr);
    match action {
        Action::IncrementIpFailures => {
            let window = settings.limits.ip_reset_seconds;
            sqlx::query!(
                r#"UPDATE ip_tracking SET total_ip_login_fail_counter = total_ip_login_fail_counter + 1,
                     ip_login_fail_counter = CASE WHEN $2::int8 > 0 AND trunc(EXTRACT(EPOCH FROM (LOCALTIMESTAMP(0) - ip_last_login_fail)))::int8 > $2::int8
                                             THEN 1 ELSE ip_login_fail_counter + 1 END,
                     ip_auto_block_emailed = CASE WHEN $2::int8 > 0 AND trunc(EXTRACT(EPOCH FROM (LOCALTIMESTAMP(0) - ip_last_login_fail)))::int8 > $2::int8
                                             THEN 0 ELSE ip_auto_block_emailed END,
                     ip_last_login_fail = LOCALTIMESTAMP(0)
                   WHERE ip_string = $1"#,
                ip,
                window
            )
            .execute(&mut *conn)
            .await?;
        }
        Action::IncrementUserFailures => {
            let window = settings.limits.user_reset_seconds;
            sqlx::query!(
                r#"UPDATE users_secure SET total_login_fail_counter = total_login_fail_counter + 1,
                     login_fail_counter = CASE WHEN $2::int8 > 0 AND trunc(EXTRACT(EPOCH FROM (LOCALTIMESTAMP(0) - last_login_fail)))::int8 > $2::int8
                                          THEN 1 ELSE login_fail_counter + 1 END,
                     auto_block_emailed = CASE WHEN $2::int8 > 0 AND trunc(EXTRACT(EPOCH FROM (LOCALTIMESTAMP(0) - last_login_fail)))::int8 > $2::int8
                                          THEN 0 ELSE auto_block_emailed END,
                     last_login_fail = LOCALTIMESTAMP(0)
                   WHERE username = $1"#,
                username,
                window
            )
            .execute(&mut *conn)
            .await?;
        }
        Action::ResetUserFailures => {
            sqlx::query!(
                "UPDATE users_secure SET login_fail_counter = 0, last_login_fail = NULL, auto_block_emailed = 0 WHERE username = $1",
                username
            )
            .execute(&mut *conn)
            .await?;
        }
        Action::ResetIpFailures => {
            sqlx::query!(
                "UPDATE ip_tracking SET ip_login_fail_counter = 0, ip_last_login_fail = NULL, ip_auto_block_emailed = 0 WHERE ip_string = $1",
                ip
            )
            .execute(&mut *conn)
            .await?;
        }
        Action::NotifyUserBlock => notify_user(conn, username, settings).await?,
        Action::NotifyIpBlock => notify_ip(conn, client, settings).await?,
        Action::Rehash => {
            let (policy, typed) = (settings.policy, password.to_owned());
            let new_hash = hashing(move || hash(&policy, &typed))
                .await?
                .map_err(|_| Error::Transport("cannot hash a password"))?;
            sqlx::query!(
                "UPDATE users_secure SET password = $2 WHERE username = $1",
                username,
                new_hash
            )
            .execute(&mut *conn)
            .await?;
        }
        Action::PreventTimingAttack => {
            let policy = settings.policy;
            hashing(move || dummy_check(&policy)).await?;
        }
        Action::Log {
            event,
            group,
            success,
            comment,
        } => {
            crate::audit::new_event(conn, event, username, group, *success, comment).await?;
        }
    }
    Ok(())
}

async fn notify_user(
    conn: &mut PgConnection,
    username: &str,
    settings: &Settings,
) -> Result<(), Error> {
    sqlx::query!(
        "UPDATE users_secure SET auto_block_emailed = 1 WHERE username = $1",
        username
    )
    .execute(&mut *conn)
    .await?;
    let notice = block_notice("Username", username, settings.limits.user_reset_seconds);
    queue_notice(
        conn,
        settings,
        "Username Block Notification For OpenEMR Admin",
        &notice,
    )
    .await
}

async fn notify_ip(
    conn: &mut PgConnection,
    client: &Client,
    settings: &Settings,
) -> Result<(), Error> {
    sqlx::query!(
        "UPDATE ip_tracking SET ip_auto_block_emailed = 1 WHERE ip_string = $1",
        address(&client.remote_addr)
    )
    .execute(&mut *conn)
    .await?;
    let notice = block_notice(
        "IP address",
        &client.display(),
        settings.limits.ip_reset_seconds,
    );
    queue_notice(
        conn,
        settings,
        "IP Address Block Notification For OpenEMR Admin",
        &notice,
    )
    .await
}

/// PHP's `text()`: `htmlspecialchars` with `ENT_NOQUOTES`.
pub(crate) fn php_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The body of a block notice, as `notifyUserBlock` and `notifyIpBlock`
/// write it (`AC4.50`).
#[must_use]
pub fn block_notice(what: &str, who: &str, reset_seconds: i64) -> String {
    let how = if reset_seconds == 0 {
        "blocked"
    } else {
        "temporarily blocked"
    };
    format!("{what} '{}' has been {how}.", php_text(who))
}

/// Queue a notice to the administrator in `email_queue`, as
/// `MyMailer::emailServiceQueue` does, when both addresses are set
/// (`AC4.50`).
async fn queue_notice(
    conn: &mut PgConnection,
    settings: &Settings,
    subject: &str,
    body: &str,
) -> Result<(), Error> {
    if settings.notice_sender.is_empty() || settings.notice_recipient.is_empty() {
        return Ok(());
    }
    sqlx::query!(
        "INSERT INTO email_queue (sender, recipient, subject, body, datetime_queued) VALUES ($1, $2, $3, $4, LOCALTIMESTAMP(0))",
        settings.notice_sender,
        settings.notice_recipient,
        subject,
        body
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_password_is_hashed_on_another_thread() {
        let own = std::thread::current().id();
        let used = hashing(|| std::thread::current().id())
            .await
            .expect("hashed");
        assert_ne!(used, own);
    }

    #[test]
    fn block_notices_read_as_openemrs() {
        assert_eq!(
            block_notice("Username", "lena", 3600),
            "Username 'lena' has been temporarily blocked."
        );
        assert_eq!(
            block_notice("Username", "lena", 0),
            "Username 'lena' has been blocked."
        );
        assert_eq!(
            block_notice("IP address", "10.0.0.1 (<x>&\"y\")", 0),
            "IP address '10.0.0.1 (&lt;x&gt;&amp;\"y\")' has been blocked."
        );
    }
}
