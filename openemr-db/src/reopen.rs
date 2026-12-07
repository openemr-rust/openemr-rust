//! Reopening the charges of encounters for a policy they were not billed to,
//! as OpenEMR's `PolicyReopenService` and `EffectiveInsuranceRule` do
//! (`src/Billing/Reopen/`, `src/Services/Insurance/`,
//! `AP6.109`–`AP6.112`).

use serde::Serialize;
use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

use crate::Error;

const TYPES: [&str; 3] = ["primary", "secondary", "tertiary"];

/// A policy as the choice of the one in force reads it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Policy {
    /// `id`.
    pub id: i64,
    /// `uuid`.
    pub uuid: Option<Uuid>,
    /// `type`.
    pub kind: Option<String>,
    /// `provider`.
    pub provider: Option<String>,
    /// `date`, `YYYY-MM-DD`.
    pub start: Option<String>,
    /// `date_end`, `YYYY-MM-DD`.
    pub end: Option<String>,
}

/// The positive whole number `text` writes in digits
/// (`EffectiveInsuranceRule::storedId`).
#[must_use]
pub fn stored_id(text: &str) -> Option<i64> {
    let text = text.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0b']);
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    digits
        .then(|| text.parse().ok())
        .flatten()
        .filter(|n| *n > 0)
}

/// The ids of the policies in force on `day`, in type order, the types with
/// none left out (`AP6.109`).
#[must_use]
pub fn in_force(policies: &[Policy], day: &str) -> Vec<i64> {
    TYPES
        .iter()
        .filter_map(|kind| {
            policies
                .iter()
                .filter(|p| p.kind.as_deref() == Some(kind))
                .filter(|p| p.start.as_deref().unwrap_or("") <= day)
                .filter(|p| p.end.as_deref().is_none_or(|end| end >= day))
                .max_by_key(|p| (p.start.as_deref().unwrap_or(""), p.id))
        })
        .filter(|p| p.provider.as_deref().and_then(stored_id).is_some())
        .map(|p| p.id)
        .collect()
}

/// An encounter whose charges may be reopened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    /// The encounter number.
    pub encounter: i64,
    /// Its date of service.
    pub date: String,
    /// The insurer it was last billed to.
    pub last_billed_to: Option<String>,
    /// What is still owed, with two decimals.
    pub balance: String,
}

#[derive(sqlx::FromRow)]
struct Billed {
    encounter: i64,
    date: String,
    closed: i64,
    balance: String,
    owed: bool,
    last_billed_to: Option<String>,
}

const BILLED: &str = "WITH billed AS ( \
   SELECT f.encounter::bigint AS encounter, f.date AS at, \
     to_char(f.date, 'YYYY-MM-DD') AS date, f.last_level_closed::bigint AS closed, \
     ( coalesce((SELECT sum(b.fee) FROM billing b WHERE b.pid = f.pid \
           AND b.encounter = f.encounter AND b.activity = 1 \
           AND b.code_type COLLATE openemr_ci <> 'COPAY'), 0) \
       + coalesce((SELECT sum(s.fee) FROM drug_sales s WHERE s.pid = f.pid \
           AND s.encounter = f.encounter), 0) \
       - coalesce((SELECT sum(a.pay_amount + a.adj_amount) FROM ar_activity a \
           WHERE a.pid = f.pid AND a.encounter = f.encounter AND a.deleted IS NULL), 0) \
     )::numeric(14, 2) AS balance, \
     (SELECT i.name FROM claims c \
        LEFT JOIN insurance_companies i ON i.id = c.payer_id AND c.payer_id > 0 \
        WHERE c.patient_id = f.pid AND c.encounter_id = f.encounter AND c.status > 1 \
        ORDER BY c.version DESC LIMIT 1) AS last_billed_to \
   FROM form_encounter f \
   WHERE f.pid = $1 AND f.date IS NOT NULL AND f.encounter > 0 \
     AND EXISTS (SELECT 1 FROM billing b WHERE b.pid = f.pid AND b.encounter = f.encounter \
       AND b.activity = 1 AND b.billed = 1 AND b.code_type COLLATE openemr_ci <> 'COPAY') \
     AND NOT EXISTS (SELECT 1 FROM claims c WHERE c.patient_id = f.pid \
       AND c.encounter_id = f.encounter AND c.payer_id = $2 AND c.status > 1) \
     AND ($3::bigint IS NULL OR f.encounter = $3) ) \
 SELECT encounter, date, closed, balance::text AS balance, balance > 0 AS owed, \
   last_billed_to::text AS last_billed_to \
 FROM billed ORDER BY at DESC, encounter DESC";

/// The policy's level and the candidates for it, only `encounter` when
/// given (`AP6.110`); `None` when `policy` is none of the patient's that
/// can be billed.
async fn find(
    conn: &mut PgConnection,
    pid: i64,
    policy: Uuid,
    encounter: Option<i64>,
) -> Result<Option<(i64, Vec<Candidate>)>, Error> {
    let policies: Vec<Policy> = sqlx::query_as(
        "SELECT id::bigint AS id, uuid, type AS kind, provider, \
           to_char(date, 'YYYY-MM-DD') AS start, to_char(date_end, 'YYYY-MM-DD') AS \"end\" \
         FROM insurance_data WHERE pid = $1",
    )
    .bind(pid)
    .fetch_all(&mut *conn)
    .await?;
    let Some(wanted) = policies.iter().find(|p| p.uuid == Some(policy)) else {
        return Ok(None);
    };
    let level = TYPES
        .iter()
        .position(|kind| wanted.kind.as_deref() == Some(kind));
    let (Some(at), Some(insurer)) = (level, wanted.provider.as_deref().and_then(stored_id)) else {
        return Ok(None);
    };
    let billed: Vec<Billed> = sqlx::query_as(BILLED)
        .bind(pid)
        .bind(insurer)
        .bind(encounter)
        .fetch_all(&mut *conn)
        .await?;
    let level = i64::try_from(at).unwrap_or_default() + 1;
    let candidates = billed
        .into_iter()
        .filter(|e| e.owed && e.closed >= level - 1)
        .filter(|e| in_force(&policies, &e.date).get(at) == Some(&wanted.id))
        .map(|e| Candidate {
            encounter: e.encounter,
            date: e.date,
            last_billed_to: e.last_billed_to.filter(|name| !name.is_empty()),
            balance: e.balance,
        })
        .collect();
    Ok(Some((level, candidates)))
}

/// The encounters of patient `pid` that could be reopened for `policy`
/// (`AP6.111`).
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn candidates(
    conn: &mut PgConnection,
    pid: i64,
    policy: Uuid,
) -> Result<Vec<Candidate>, Error> {
    Ok(match find(conn, pid, policy, None).await? {
        Some((_, candidates)) => candidates,
        None => Vec::new(),
    })
}

/// Reopen `encounter` for `policy` if it is a candidate, in a transaction
/// with the encounter locked (`AP6.112`); whether it was.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails; nothing is then changed.
pub async fn reopen(
    conn: &mut PgConnection,
    pid: i64,
    policy: Uuid,
    encounter: i64,
) -> Result<bool, Error> {
    let mut tx = conn.begin().await?;
    sqlx::query("SELECT 1 FROM form_encounter WHERE pid = $1 AND encounter = $2 FOR UPDATE")
        .bind(pid)
        .bind(encounter)
        .fetch_all(&mut *tx)
        .await?;
    let found = find(&mut tx, pid, policy, Some(encounter)).await?;
    let Some((level, _)) = found.filter(|(_, candidates)| !candidates.is_empty()) else {
        return Ok(false);
    };
    sqlx::query(
        "UPDATE billing SET billed = 0, bill_date = NULL \
         WHERE pid = $1 AND encounter = $2 AND activity = 1",
    )
    .bind(pid)
    .bind(encounter)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE form_encounter SET last_level_billed = $1, last_level_closed = $1, \
         stmt_count = 0, last_stmt_date = NULL WHERE pid = $2 AND encounter = $3",
    )
    .bind(i32::try_from(level - 1).unwrap_or_default())
    .bind(pid)
    .bind(encounter)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(id: i64, kind: &str, start: Option<&str>, end: Option<&str>) -> Policy {
        Policy {
            id,
            uuid: None,
            kind: Some(kind.to_owned()),
            provider: Some("7".to_owned()),
            start: start.map(str::to_owned),
            end: end.map(str::to_owned),
        }
    }

    #[test]
    fn the_latest_start_then_the_highest_id_is_in_force() {
        let held = [
            policy(1, "primary", None, None),
            policy(2, "primary", Some("2020-01-01"), Some("2020-12-31")),
            policy(3, "primary", Some("2020-01-01"), Some("2020-06-30")),
            policy(4, "secondary", Some("2021-01-01"), None),
        ];
        assert_eq!(in_force(&held, "2020-06-30"), [3]);
        assert_eq!(in_force(&held, "2020-07-01"), [2]);
        assert_eq!(in_force(&held, "2021-01-01"), [1, 4]);
    }

    #[test]
    fn a_type_with_none_gives_its_number_to_the_next() {
        let mut held = vec![policy(4, "secondary", None, None)];
        assert_eq!(in_force(&held, "2020-01-01"), [4]);
        // A winner with no insurer leaves its type with none, whatever
        // else the type holds.
        held.push(policy(5, "primary", None, None));
        held.push(Policy {
            provider: Some("none".to_owned()),
            ..policy(6, "primary", None, None)
        });
        assert_eq!(in_force(&held, "2020-01-01"), [4]);
    }

    #[test]
    fn ids_are_positive_digits() {
        assert_eq!(stored_id(" 007 "), Some(7));
        for no in ["", "0", "-1", "1.5", "x", "99999999999999999999"] {
            assert_eq!(stored_id(no), None, "{no}");
        }
    }
}
