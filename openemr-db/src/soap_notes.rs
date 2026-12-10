//! SOAP notes as OpenEMR's `EncounterService` reads and writes them
//! (`src/Services/EncounterService.php`): `getSoapNotes`, `getSoapNote`,
//! `insertSoapNote`, `updateSoapNote`. Path values arrive as the numbers
//! MySQL reads from them.

use serde_json::{Map, Value};
use sqlx::PgConnection;

use crate::Error;
use crate::records::{Bind, Table, columns, objects};

/// The four note fields, in their order.
pub type Fields = [Option<String>; 4];

/// The notes of patient `pid` whose `forms` row (of any kind) names
/// encounter `eid` and the note's id, only note `sid` when given; one row
/// per such form.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn notes(
    conn: &mut PgConnection,
    pid: f64,
    eid: f64,
    sid: Option<f64>,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut select = format!(
        "SELECT {} FROM forms fo JOIN form_soap t ON t.id = fo.form_id \
          WHERE fo.formdir = 'soap' AND fo.encounter = $1::float8 AND t.pid = $2::float8",
        columns(conn, Table::FormSoap).await?.join(", ")
    );
    let mut binds = vec![Bind::Float(eid), Bind::Float(pid)];
    if let Some(sid) = sid {
        select.push_str(" AND t.id = $3::float8");
        binds.push(Bind::Float(sid));
    }
    select.push_str(" ORDER BY fo.id");
    objects(conn, select, binds).await
}

/// Insert a note of patient `pid` with `fields`, active, dated now, and
/// its `SOAP` form on encounter `eid`; the note's and the form's ids.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn insert(
    conn: &mut PgConnection,
    pid: i64,
    eid: i64,
    fields: Fields,
) -> Result<(i64, i64), Error> {
    let [subjective, objective, assessment, plan] = fields;
    let sid: i64 = sqlx::query_scalar(
        "INSERT INTO form_soap (date, activity, pid, subjective, objective, assessment, plan) \
         VALUES (LOCALTIMESTAMP(0), 1, $1, $2, $3, $4, $5) RETURNING id::bigint",
    )
    .bind(pid)
    .bind(subjective)
    .bind(objective)
    .bind(assessment)
    .bind(plan)
    .fetch_one(&mut *conn)
    .await?;
    let fid: i64 = sqlx::query_scalar(
        "INSERT INTO forms (date, encounter, form_name, authorized, form_id, pid, formdir) \
         VALUES (LOCALTIMESTAMP(0), $1, 'SOAP', 1, $2, $3, 'soap') RETURNING id::bigint",
    )
    .bind(eid)
    .bind(sid)
    .bind(pid)
    .fetch_one(&mut *conn)
    .await?;
    Ok((sid, fid))
}

/// Set `fields` on note `sid` of patient `pid` and encounter `eid` (by
/// its `soap` form), active and dated now; whether that note exists (by a
/// form of any kind, as `getSoapNote` finds it).
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn update(
    conn: &mut PgConnection,
    (pid, eid, sid): (f64, f64, f64),
    fields: Fields,
) -> Result<bool, Error> {
    if notes(conn, pid, eid, Some(sid)).await?.is_empty() {
        return Ok(false);
    }
    let [subjective, objective, assessment, plan] = fields;
    sqlx::query(
        "UPDATE form_soap fs SET date = LOCALTIMESTAMP(0), activity = 1, \
           subjective = $1, objective = $2, assessment = $3, plan = $4 \
         FROM forms fo WHERE fo.form_id = fs.id AND fo.formdir = 'soap' \
           AND fs.id = $5::float8 AND fo.encounter = $6::float8 AND fs.pid = $7::float8",
    )
    .bind(subjective)
    .bind(objective)
    .bind(assessment)
    .bind(plan)
    .bind(sid)
    .bind(eid)
    .bind(pid)
    .execute(&mut *conn)
    .await?;
    Ok(true)
}
