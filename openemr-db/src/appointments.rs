//! Appointments as OpenEMR's `AppointmentService` reads and writes them
//! (`src/Services/AppointmentService.php`): `getAppointmentsForPatient`,
//! `getAppointment`, `insert`, `deleteAppointmentRecord` (`AP6.73`–
//! `AP6.76`).

use serde_json::{Map, Value};
use sqlx::{AssertSqlSafe, PgConnection};

use crate::Error;
use crate::password::comb_uuid;
use crate::records::{Bind, objects};

/// The number MySQL reads from the text column `column` when it compares
/// it with a number: the number it begins with, `0` if none, null if null.
fn as_number(column: &str) -> String {
    format!(
        "CASE WHEN {column} IS NULL THEN NULL ELSE coalesce(substring({column} FROM \
         '^\\s*([+-]?(?:[0-9]+(?:\\.[0-9]*)?|\\.[0-9]+)(?:[eE][+-]?[0-9]{{1,2}})?)')::float8, 0) END"
    )
}

/// The select of appointments, with the fields only one appointment has
/// when `detail`.
fn select(detail: bool) -> String {
    let only = |field: &'static str| if detail { field } else { "" };
    format!(
        "SELECT pce.pc_eid, pce.uuid::text AS pc_uuid, pd.fname, pd.lname, \
           to_char(pd.dob, 'YYYY-MM-DD') AS \"DOB\", pd.pid, pd.uuid::text AS puuid, \
           providers.uuid::text AS pce_aid_uuid, providers.fname AS pce_aid_fname, \
           providers.lname AS pce_aid_lname, providers.npi AS pce_aid_npi, pce.pc_aid, \
           pce.pc_apptstatus, to_char(pce.pc_eventdate, 'YYYY-MM-DD') AS \"pc_eventDate\", \
           to_char(pce.pc_starttime, 'HH24:MI:SS') AS \"pc_startTime\", \
           to_char(pce.pc_endtime, 'HH24:MI:SS') AS \"pc_endTime\", \
           to_char(pce.pc_time, 'YYYY-MM-DD HH24:MI:SS') AS pc_time, {duration} \
           pce.pc_facility, pce.pc_billing_location, pce.pc_catid, {room} pce.pc_pid, {hometext} \
           pce.pc_title, pce.pc_website, pce.pc_informant, f1.name AS facility_name, \
           f1_map.uuid::text AS facility_uuid, f2.name AS billing_location_name, \
           f2_map.uuid::text AS billing_location_uuid \
         FROM openemr_postcalendar_events pce \
         LEFT JOIN facility f1 ON pce.pc_facility = f1.id \
         LEFT JOIN uuid_mapping f1_map ON f1_map.target_uuid = f1.uuid \
           AND f1_map.resource COLLATE openemr_ci = 'Location' \
         LEFT JOIN facility f2 ON pce.pc_billing_location = f2.id \
         LEFT JOIN uuid_mapping f2_map ON f2_map.target_uuid = f2.uuid \
           AND f2_map.resource COLLATE openemr_ci = 'Location' \
         LEFT JOIN patient_data pd ON pd.pid = {patient} \
         LEFT JOIN users providers ON providers.id = {provider}",
        duration = only("pce.pc_duration,"),
        room = only("pce.pc_room,"),
        hometext = only("pce.pc_hometext,"),
        patient = as_number("pce.pc_pid"),
        provider = as_number("pce.pc_aid"),
    )
}

/// Every appointment, or those of the patient whose `pc_pid` is exactly
/// `pid` and who exists, and of those only the ones on `date`
/// (`YYYY-MM-DD`, `AP6.130`) when one is given, in `pc_eid` order.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn list(
    conn: &mut PgConnection,
    pid: Option<&str>,
    date: Option<&str>,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut query = select(false);
    let mut binds = Vec::new();
    let mut clauses = Vec::new();
    if let Some(pid) = pid {
        binds.push(Bind::Text(pid.to_owned()));
        clauses.push(format!(
            "pce.pc_pid = ${} AND pd.pid IS NOT NULL",
            binds.len()
        ));
    }
    if let Some(date) = date {
        binds.push(Bind::Text(date.to_owned()));
        clauses.push(format!("pce.pc_eventdate = ${}::date", binds.len()));
    }
    if !clauses.is_empty() {
        query.push_str(" WHERE ");
        query.push_str(&clauses.join(" AND "));
    }
    query.push_str(" ORDER BY pce.pc_eid");
    objects(conn, query, binds).await
}

/// The appointment `eid`, with its detail fields.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn one(conn: &mut PgConnection, eid: f64) -> Result<Option<Map<String, Value>>, Error> {
    let query = format!("{} WHERE pce.pc_eid = $1::float8", select(true));
    Ok(objects(conn, query, vec![Bind::Float(eid)])
        .await?
        .into_iter()
        .next())
}

/// A new appointment's values, already read as MySQL would store them.
#[derive(Debug, Clone)]
pub struct New {
    /// The patient, as plain digits.
    pub pid: String,
    /// The category.
    pub catid: i32,
    /// The title.
    pub title: String,
    /// The length in seconds.
    pub duration: i64,
    /// The comments.
    pub hometext: String,
    /// The date, `YYYY-MM-DD`.
    pub date: String,
    /// The status.
    pub apptstatus: String,
    /// The start, `HH:MM:SS`.
    pub start: String,
    /// The end, `HH:MM:SS`.
    pub end: String,
    /// The facility.
    pub facility: i32,
    /// The billing location.
    pub billing_location: i16,
    /// The provider.
    pub aid: Option<String>,
    /// The web address.
    pub website: Option<String>,
}

/// Insert `new`, made by the user named `username`, with a new uuid and
/// its registry row; the `pc_eid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn insert(conn: &mut PgConnection, username: &str, new: &New) -> Result<i64, Error> {
    let uuid = comb_uuid();
    sqlx::query(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created) \
         VALUES ($1, '', 'id', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
    )
    .bind(uuid)
    .execute(&mut *conn)
    .await?;
    let eid = sqlx::query_scalar(AssertSqlSafe(
        "INSERT INTO openemr_postcalendar_events (uuid, pc_pid, pc_catid, pc_title, pc_time, \
           pc_duration, pc_hometext, pc_eventdate, pc_apptstatus, pc_starttime, pc_endtime, \
           pc_facility, pc_billing_location, pc_informant, pc_eventstatus, pc_sharing, pc_aid, \
           pc_website, pc_multiple) \
         VALUES ($1, $2, $3, $4, LOCALTIMESTAMP(0), $5, $6, $7::date, $8, $9::time, $10::time, \
           $11, $12, coalesce((SELECT id FROM users WHERE username = $13 ORDER BY id LIMIT 1), 1)::text, \
           1, 1, $14, $15, 0) \
         RETURNING pc_eid",
    ))
    .bind(uuid)
    .bind(&new.pid)
    .bind(new.catid)
    .bind(&new.title)
    .bind(new.duration)
    .bind(&new.hometext)
    .bind(&new.date)
    .bind(&new.apptstatus)
    .bind(&new.start)
    .bind(&new.end)
    .bind(new.facility)
    .bind(new.billing_location)
    .bind(username)
    .bind(&new.aid)
    .bind(&new.website)
    .fetch_one(&mut *conn)
    .await?;
    Ok(eid)
}

/// Delete appointment `eid` of patient `pid`; whether a row went.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn delete(conn: &mut PgConnection, eid: f64, pid: f64) -> Result<bool, Error> {
    // Safe: the statement is built from constants; values are bound.
    let done = sqlx::query(AssertSqlSafe(format!(
        "DELETE FROM openemr_postcalendar_events WHERE pc_eid = $1::float8 AND {} = $2::float8",
        as_number("pc_pid")
    )))
    .bind(eid)
    .bind(pid)
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Whether a user has the id `id`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn user_exists(conn: &mut PgConnection, id: f64) -> Result<bool, Error> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1::float8)")
            .bind(id)
            .fetch_one(&mut *conn)
            .await?,
    )
}

/// Whether a patient has the pid `pid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn patient_exists(conn: &mut PgConnection, pid: f64) -> Result<bool, Error> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM patient_data WHERE pid = $1::float8)")
            .bind(pid)
            .fetch_one(&mut *conn)
            .await?,
    )
}

/// The visit categories a new encounter may take for `username`
/// (`AP6.131`), as `C_EncounterVisitForm::getVisitCategoriesForTemplate`
/// (`interface/forms/newpatient/C_EncounterVisitForm.class.php`) offers
/// them: active, for patients (type 0) or groups (type 3, only when the
/// global `enable_group_therapy` is true), not "No Show", each allowed
/// by its `aco_spec` for `write` (`AC4.11`), in `pc_seq` order.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn visit_categories(
    conn: &mut PgConnection,
    username: &str,
) -> Result<Vec<Value>, Error> {
    let groups = crate::access::global_is_true(
        &crate::login::global(conn, "enable_group_therapy", "").await?,
    );
    let rows = sqlx::query!(
        r#"SELECT pc_catid AS "pc_catid!", pc_catname, pc_cattype AS "pc_cattype!", aco_spec
           FROM openemr_postcalendar_categories
           WHERE pc_active = 1 AND pc_cattype IN (0, 3) AND pc_constant_id COLLATE openemr_ci <> 'no_show'
           ORDER BY pc_seq, pc_catid"#
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut offered = Vec::new();
    for row in rows {
        if row.pc_cattype == 3 && !groups {
            continue;
        }
        if !crate::access::check_aco_spec(conn, username, &row.aco_spec, &["write"]).await? {
            continue;
        }
        offered.push(serde_json::json!({
            "pc_catid": row.pc_catid,
            "pc_catname": row.pc_catname,
            "pc_cattype": row.pc_cattype,
        }));
    }
    Ok(offered)
}
