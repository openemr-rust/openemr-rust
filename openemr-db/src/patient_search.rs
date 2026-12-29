//! The patients a SMART standalone launch chooses from (`AC4.171`,
//! `PatientContextSearchController`, `PatientService::getAll`).

use sqlx::PgConnection;
use sqlx::types::Uuid;

use crate::Error;

/// A patient as the selection lists one.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Listed {
    /// `uuid`.
    pub uuid: Option<Uuid>,
    /// `title`.
    pub title: Option<String>,
    /// `fname`.
    pub fname: Option<String>,
    /// `mname`.
    pub mname: Option<String>,
    /// `lname`.
    pub lname: Option<String>,
    /// `email`.
    pub email: Option<String>,
    /// `DOB`, `YYYY-MM-DD`.
    pub dob: Option<String>,
    /// `sex`.
    pub sex: Option<String>,
}

/// A `LIKE` pattern containing `text`, its wildcards escaped
/// (`SearchModifier::CONTAINS`).
#[must_use]
pub fn contains_pattern(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('%');
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

/// Patients whose first, middle and last names contain those given
/// (case-insensitive, as MySQL's collation compares), at most `limit`, in
/// the order they were added.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    fname: Option<&str>,
    mname: Option<&str>,
    lname: Option<&str>,
    limit: i64,
) -> Result<Vec<Listed>, Error> {
    Ok(sqlx::query_as::<_, Listed>(
        "SELECT uuid, title, fname, mname, lname, email, dob::text AS dob, sex FROM patient_data \
         WHERE ($1::text IS NULL OR fname COLLATE openemr_ci LIKE $1) \
         AND ($2::text IS NULL OR mname COLLATE openemr_ci LIKE $2) \
         AND ($3::text IS NULL OR lname COLLATE openemr_ci LIKE $3) ORDER BY id LIMIT $4",
    )
    .bind(fname.map(contains_pattern))
    .bind(mname.map(contains_pattern))
    .bind(lname.map(contains_pattern))
    .bind(limit)
    .fetch_all(&mut *conn)
    .await?)
}

/// Whether a patient has the UUID `uuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn exists(conn: &mut PgConnection, uuid: Uuid) -> Result<bool, Error> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM patient_data WHERE uuid = $1)")
            .bind(uuid)
            .fetch_one(&mut *conn)
            .await?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards_are_literal() {
        assert_eq!(contains_pattern("a%b_c\\"), "%a\\%b\\_c\\\\%");
    }
}
