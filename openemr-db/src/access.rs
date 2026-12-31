//! The ACLs that apply to a user and a permission (`AC4.2`), read from the
//! phpGACL tables, and the full check (`AC4.4`).

use openemr_core::access::{Acl, SUPERUSER_SECTION, SUPERUSER_VALUE, Wanted, decide};
use sqlx::PgConnection;

use crate::Error;

/// The ARO section OpenEMR puts every user in; the ARO value is the
/// username (`AC4.1`).
pub const USER_SECTION: &str = "users";

/// Every enabled ACL for the permission `section`/`value` that names
/// `username` directly or names a group containing one of the user's
/// groups, leaving out ACLs that name an AXO (`AC4.2`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn applicable_acls(
    conn: &mut PgConnection,
    username: &str,
    section: &str,
    value: &str,
) -> Result<Vec<Acl>, Error> {
    let rows = sqlx::query!(
        r#"
        SELECT a.allow AS "allow!", a.return_value
        FROM gacl_acl a
        WHERE a.enabled = 1
          AND EXISTS (SELECT 1 FROM gacl_aco_map ac
                      WHERE ac.acl_id = a.id AND ac.section_value = $2 AND ac.value = $3)
          AND NOT EXISTS (SELECT 1 FROM gacl_axo_map ax WHERE ax.acl_id = a.id)
          AND NOT EXISTS (SELECT 1 FROM gacl_axo_groups_map axg WHERE axg.acl_id = a.id)
          AND (
            EXISTS (SELECT 1 FROM gacl_aro_map ar
                    WHERE ar.acl_id = a.id AND ar.section_value = $4 AND ar.value = $1)
            OR EXISTS (
              SELECT 1
              FROM gacl_aro_groups_map arg
              JOIN gacl_aro_groups g2 ON g2.id = arg.group_id
              JOIN gacl_aro_groups g1 ON g2.lft <= g1.lft AND g2.rgt >= g1.rgt
              JOIN gacl_groups_aro_map gm ON gm.group_id = g1.id
              JOIN gacl_aro o ON o.id = gm.aro_id
              WHERE arg.acl_id = a.id AND o.section_value = $4 AND o.value = $1
            )
          )
        "#,
        username,
        section,
        value,
        USER_SECTION,
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Acl {
            allow: row.allow == 1,
            return_value: row.return_value,
        })
        .collect())
}

/// Whether `username` has the permission `section`/`value` for the kinds of
/// access in `wanted`, as OpenEMR's `AclMain::aclCheckCore` decides it: a
/// superuser has every permission (`AC4.4`); otherwise [`decide`] over
/// [`applicable_acls`] (`AC4.3`).
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails. A failure never grants access.
pub async fn check(
    conn: &mut PgConnection,
    username: &str,
    section: &str,
    value: &str,
    wanted: Wanted<'_>,
) -> Result<bool, Error> {
    let asks_for_superuser = section == SUPERUSER_SECTION && value == SUPERUSER_VALUE;
    if !asks_for_superuser {
        let superuser = applicable_acls(conn, username, SUPERUSER_SECTION, SUPERUSER_VALUE).await?;
        if decide(&superuser, Wanted::Any) {
            return Ok(true);
        }
    }
    let acls = applicable_acls(conn, username, section, value).await?;
    Ok(decide(&acls, wanted))
}

/// `AclMain::aclCheckAcoSpec` (AC4.11): `spec` is `section|value`; an
/// empty spec grants. Each of `return_values` is checked on its own, and
/// any one granting is enough; none at all checks for any kind of access.
/// This differs from [`check`] given several values at once, which
/// decides over all of them together, so that one denial refuses all.
/// A spec without `|` names no value: only a superuser is granted, as in
/// OpenEMR, where the missing part is `null`.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails. A failure never grants access.
pub async fn check_aco_spec(
    conn: &mut PgConnection,
    username: &str,
    spec: &str,
    return_values: &[&str],
) -> Result<bool, Error> {
    if spec.is_empty() {
        return Ok(true);
    }
    let mut parts = spec.split('|');
    let section = parts.next().unwrap_or_default();
    let value = parts.next().unwrap_or_default();
    let each: &[&str] = if return_values.is_empty() {
        &[""]
    } else {
        return_values
    };
    for wanted in each {
        if check(conn, username, section, value, Wanted::OneOf(&[wanted])).await? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `aclCheckForm` (`AC4.71`): the form's `registry` row, found by
/// `directory` (the lowest `id` when there are several), decides through its
/// `aco_spec` (`AC4.11`). A form with no row, or a row with no spec, is
/// allowed, as in OpenEMR, where the missing value reads as empty.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn check_form(
    conn: &mut PgConnection,
    username: &str,
    directory: &str,
    return_values: &[&str],
) -> Result<bool, Error> {
    let spec = sqlx::query_scalar!(
        "SELECT aco_spec FROM registry WHERE directory = $1 ORDER BY id LIMIT 1",
        directory
    )
    .fetch_optional(&mut *conn)
    .await?
    .unwrap_or_default();
    check_aco_spec(conn, username, &spec, return_values).await
}

/// Symfony's `getBoolean` on a global (`FILTER_VALIDATE_BOOL`): `1`,
/// `true`, `on`, and `yes`, in any case, are true; anything else false.
#[must_use]
pub fn global_is_true(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "on" | "yes"
    )
}

/// `aclCheckIssue` (`AC4.72`): the active `issue_types` row of `issue_type` in
/// the current category (`ippf_specific` when that global is true, else
/// `default`), the last in `ordering` when there are several, decides through
/// its `aco_spec`. A type with no row, or a row with no spec, is allowed.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn check_issue(
    conn: &mut PgConnection,
    username: &str,
    issue_type: &str,
    return_values: &[&str],
) -> Result<bool, Error> {
    let ippf = global_is_true(&crate::login::global(conn, "ippf_specific", "").await?);
    let category = if ippf { "ippf_specific" } else { "default" };
    let spec = sqlx::query_scalar!(
        "SELECT aco_spec FROM issue_types WHERE active = 1 AND category = $1 AND type = $2
         ORDER BY ordering DESC LIMIT 1",
        category,
        issue_type
    )
    .fetch_optional(&mut *conn)
    .await?
    .unwrap_or_default();
    check_aco_spec(conn, username, &spec, return_values).await
}

/// `fetchPostCalendarCategoryACO` (`AC4.73`): the `aco_spec` of a calendar
/// category, `None` when there is no such category.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn calendar_category_aco_spec(
    conn: &mut PgConnection,
    category_id: i64,
) -> Result<Option<String>, Error> {
    Ok(sqlx::query_scalar!(
        "SELECT aco_spec FROM openemr_postcalendar_categories WHERE pc_catid = $1 LIMIT 1",
        category_id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

#[cfg(test)]
mod global_tests {
    use super::global_is_true;

    #[test]
    fn globals_are_read_as_symfony_reads_booleans() {
        for yes in ["1", "true", "On", " yes "] {
            assert!(global_is_true(yes), "{yes}");
        }
        for no in ["", "0", "false", "off", "no", "2", "y"] {
            assert!(!global_is_true(no), "{no}");
        }
    }
}
