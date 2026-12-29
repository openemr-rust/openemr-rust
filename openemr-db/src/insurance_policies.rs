//! Patients' insurance policies (`insurance_data`), as OpenEMR's
//! `InsuranceService` and `CoverageValidator` read them
//! (`src/Services/InsuranceService.php`, `AP6.102`–`AP6.107`).

use serde_json::{Map, Value};
use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

use crate::Error;
use crate::periods::{Period, condition};
use crate::records::{Bind, Table, objects, stored};

/// A policy as its record shows it.
pub type Record = Map<String, Value>;

const COLUMNS: &str = "d.id, d.uuid::text AS uuid, d.type, d.provider, d.plan_name, \
     d.policy_number, d.group_number, d.subscriber_lname, d.subscriber_mname, \
     d.subscriber_fname, d.subscriber_relationship, d.subscriber_ss, \
     to_char(d.subscriber_dob, 'YYYY-MM-DD') AS \"subscriber_DOB\", d.subscriber_street, \
     d.subscriber_postal_code, d.subscriber_city, d.subscriber_state, d.subscriber_country, \
     d.subscriber_phone, d.subscriber_employer, d.subscriber_employer_street, \
     d.subscriber_employer_postal_code, d.subscriber_employer_state, \
     d.subscriber_employer_country, d.subscriber_employer_city, d.copay, \
     to_char(d.date, 'YYYY-MM-DD') AS date, d.pid, d.subscriber_sex, d.accept_assignment, \
     d.policy_type, d.subscriber_street_line_2, d.subscriber_employer_street_line_2, \
     to_char(d.date_end, 'YYYY-MM-DD') AS date_end";

/// One search parameter's values, any of which may match. A column MUST be
/// the caller's constant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Search {
    /// `uuid`.
    Uuids(Vec<Uuid>),
    /// A column equal to the text, whatever its case.
    Code(&'static str, Vec<String>),
    /// A column equal to the text, case and all.
    Exact(&'static str, Vec<String>),
    /// Part of the plan's name, whatever its case.
    PlanName(Vec<String>),
    /// A date column against periods, by day.
    Date(&'static str, Vec<Period>),
}

/// The conditions any one of which satisfies `search`.
fn alternatives(search: &Search, binds: &mut Vec<Bind>) -> Vec<String> {
    let mut one = |bind: Bind, condition: &dyn Fn(usize) -> String| {
        binds.push(bind);
        condition(binds.len())
    };
    match search {
        Search::Uuids(values) => values
            .iter()
            .map(|v| one(Bind::Uuid(*v), &|n| format!("d.uuid = ${n}")))
            .collect(),
        Search::Code(column, values) => values
            .iter()
            .map(|v| {
                one(Bind::Text(v.clone()), &|n| {
                    format!("d.{column} COLLATE openemr_ci = ${n}")
                })
            })
            .collect(),
        Search::Exact(column, values) => values
            .iter()
            .map(|v| {
                one(Bind::Text(v.clone()), &|n| {
                    format!("d.{column} COLLATE \"C\" = ${n}")
                })
            })
            .collect(),
        Search::PlanName(values) => values
            .iter()
            .map(|v| {
                one(Bind::Text(format!("%{v}%")), &|n| {
                    format!("d.plan_name COLLATE openemr_ci LIKE ${n}")
                })
            })
            .collect(),
        Search::Date(column, periods) => periods
            .iter()
            .map(|p| condition(&format!("d.{column}"), p, true, binds))
            .collect(),
    }
}

/// The policies of the patient `patient` that every one of `searches`
/// selects, in `InsuranceService::search`'s order.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    patient: Uuid,
    searches: &[Search],
) -> Result<Vec<Record>, Error> {
    let mut binds = vec![Bind::Uuid(patient)];
    let mut conditions = vec!["p.uuid = $1".to_owned()];
    for wanted in searches {
        conditions.push(format!(
            "({})",
            alternatives(wanted, &mut binds).join(" OR ")
        ));
    }
    let query = format!(
        "SELECT {COLUMNS}, p.uuid::text AS puuid, c.uuid::text AS insureruuid, \
           c.ins_type_code, c.cqm_sop \
         FROM insurance_data d \
         JOIN patient_data p ON p.pid = d.pid \
         LEFT JOIN insurance_companies c ON d.provider = c.id::text \
         WHERE {} \
         ORDER BY d.type, (d.date_end IS NULL OR d.date_end > CURRENT_DATE) DESC, \
           (d.date_end IS NOT NULL AND d.date_end > CURRENT_DATE) DESC, \
           d.date DESC NULLS LAST, d.date_end DESC NULLS LAST, \
           d.policy_number ASC NULLS FIRST, d.id",
        conditions.join(" AND ")
    );
    objects(conn, query, binds).await
}

/// Hold the policy `uuid` until the caller's transaction ends, so that what
/// is read of it now is still so when it is written.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn lock(conn: &mut PgConnection, uuid: Uuid) -> Result<(), Error> {
    sqlx::query("SELECT 1 FROM insurance_data WHERE uuid = $1 FOR UPDATE")
        .bind(uuid)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The record of the policy `uuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn record(conn: &mut PgConnection, uuid: Uuid) -> Result<Option<Record>, Error> {
    let query = format!("SELECT {COLUMNS} FROM insurance_data d WHERE d.uuid = $1");
    Ok(objects(conn, query, vec![Bind::Uuid(uuid)])
        .await?
        .into_iter()
        .next())
}

/// The uuid of the patient's latest policy of `kind`, one with a date
/// first.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn latest(
    conn: &mut PgConnection,
    pid: i64,
    kind: &str,
) -> Result<Option<(Option<Uuid>, Option<String>)>, Error> {
    Ok(sqlx::query_as(
        "SELECT uuid, to_char(date, 'YYYY-MM-DD') FROM insurance_data \
         WHERE pid = $1 AND type COLLATE openemr_ci = $2 ORDER BY date DESC NULLS LAST, id LIMIT 1",
    )
    .bind(pid)
    .bind(kind)
    .fetch_optional(&mut *conn)
    .await?)
}

/// Whether the patient has a policy of `kind` starting on `date`
/// (`YYYY-MM-DD`), other than `except`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn starts_on(
    conn: &mut PgConnection,
    pid: i64,
    kind: &str,
    date: &str,
    except: Option<Uuid>,
) -> Result<bool, Error> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM insurance_data WHERE pid = $1 \
           AND type = $2 COLLATE openemr_ci AND date = $3::text::date \
           AND ($4::uuid IS NULL OR uuid IS DISTINCT FROM $4))",
    )
    .bind(pid)
    .bind(kind)
    .bind(date)
    .bind(except)
    .fetch_one(&mut *conn)
    .await?)
}

/// Whether the list `list` has the option `option`; an option OpenEMR
/// reads as empty (`0`) asks only for a list with options.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn listed(conn: &mut PgConnection, list: &str, option: &str) -> Result<bool, Error> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM list_options WHERE list_id = $1 COLLATE openemr_ci \
           AND ($2 = '0' OR option_id = $2 COLLATE openemr_ci))",
    )
    .bind(list)
    .bind(option)
    .fetch_one(&mut *conn)
    .await?)
}

/// A patient's names and social security number, as a subscriber is
/// checked against them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Person {
    /// `ss`.
    pub ss: String,
    /// The current first and last name.
    pub name: (String, String),
    /// Each previous first and last name.
    pub previous: Vec<(String, String)>,
}

/// The patient `pid` as a [`Person`].
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn person(conn: &mut PgConnection, pid: i64) -> Result<Person, Error> {
    let current: Option<(String, String, String)> = sqlx::query_as(
        "SELECT coalesce(ss, ''), coalesce(fname, ''), coalesce(lname, '') \
         FROM patient_data WHERE pid = $1 LIMIT 1",
    )
    .bind(pid)
    .fetch_optional(&mut *conn)
    .await?;
    let previous = sqlx::query_as(
        "SELECT coalesce(previous_name_first, ''), coalesce(previous_name_last, '') \
         FROM patient_history WHERE pid = $1 AND history_type_key = 'name_history' ORDER BY id",
    )
    .bind(pid)
    .fetch_all(&mut *conn)
    .await?;
    let (ss, first, last) = current.unwrap_or_default();
    Ok(Person {
        ss,
        name: (first, last),
        previous,
    })
}

/// Replace `values` (each column a constant of the caller's) on the policy
/// `uuid`; `None` is null.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn replace(
    conn: &mut PgConnection,
    uuid: Uuid,
    values: &[(&'static str, Option<String>)],
) -> Result<(), Error> {
    let mut sets = Vec::new();
    for (index, (column, _)) in values.iter().enumerate() {
        let value = stored(conn, Table::InsuranceData, column, index + 1).await?;
        sets.push(format!("\"{column}\" = {value}"));
    }
    // Safe: the columns are constants; values are bound.
    let mut query = sqlx::query(AssertSqlSafe(format!(
        "UPDATE insurance_data SET {} WHERE uuid = ${}",
        sets.join(", "),
        values.len() + 1
    )));
    for (_, value) in values {
        query = query.bind(value.clone());
    }
    query.bind(uuid).execute(&mut *conn).await?;
    Ok(())
}
