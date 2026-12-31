//! Patient messages (`pnotes`) and transactions (`transactions` with
//! `lbt_data`), as OpenEMR's `MessageService` and
//! `PatientTransactionService` write them (`src/Services/`,
//! `AP6.113`–`AP6.117`).

use serde_json::{Map, Value};
use sqlx::{Connection as _, PgConnection};

use crate::Error;
use crate::records::{Bind, objects};

/// Whether a patient has the `pid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn patient_exists(conn: &mut PgConnection, pid: i64) -> Result<bool, Error> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM patient_data WHERE pid = $1)")
            .bind(pid)
            .fetch_one(&mut *conn)
            .await?,
    )
}

/// What a message write says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// The text added to the body.
    pub text: String,
    /// `from`.
    pub from: String,
    /// `to`.
    pub to: String,
    /// `groupname`.
    pub group: String,
    /// `title`.
    pub title: String,
    /// `message_status`.
    pub status: String,
}

/// The line a message's body gains (`getFormattedMessageBody`), `$1` from,
/// `$2` to, `$3` the text.
const LINE: &str = "E'\\n' || to_char(LOCALTIMESTAMP, 'YYYY-MM-DD HH24:MI') \
     || ' (' || $1::text || ' to ' || $2::text || ') ' || $3::text";

/// Store a message of the patient `pid`; its id.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn add(conn: &mut PgConnection, pid: i64, message: &Message) -> Result<i64, Error> {
    // Safe: `LINE` is a constant; values are bound.
    let sql = format!(
        "INSERT INTO pnotes (date, activity, authorized, body, pid, groupname, \"user\", \
           assigned_to, message_status, title) \
         VALUES (LOCALTIMESTAMP(0), 1, 1, {LINE}, $4, $5, $1, $2, $6, $7) RETURNING id"
    );
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(&message.from)
        .bind(&message.to)
        .bind(&message.text)
        .bind(pid)
        .bind(&message.group)
        .bind(&message.status)
        .bind(&message.title)
        .fetch_one(&mut *conn)
        .await?)
}

/// Store a notice to the user `to` about the patient `pid`, from `user`
/// (`addPnote`, `library/pnotes.inc.php`): unauthorized, active and new.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn notice(
    conn: &mut PgConnection,
    pid: i64,
    (user, to): (&str, &str),
    (title, text): (&str, &str),
) -> Result<(), Error> {
    let group = crate::encounters::group_of(conn, user).await?;
    sqlx::query(
        "INSERT INTO pnotes (date, body, pid, \"user\", groupname, authorized, activity, title, \
           assigned_to, message_status, update_by, update_date) \
         VALUES (LOCALTIMESTAMP(0), to_char(LOCALTIMESTAMP, 'YYYY-MM-DD HH24:MI') \
           || ' (' || $1::text || ' to ' || $2::text || ') ' || $3::text, $4, $1, $5, 0, 1, $6, $2, 'New', \
           (SELECT id FROM users WHERE username = $1 ORDER BY id LIMIT 1), LOCALTIMESTAMP(0))",
    )
    .bind(user)
    .bind(to)
    .bind(text)
    .bind(pid)
    .bind(group)
    .bind(title)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Add to the message `id` of the patient `pid` and replace its other
/// parts; nothing when the patient has none such.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn append(
    conn: &mut PgConnection,
    pid: i64,
    id: i64,
    message: &Message,
) -> Result<(), Error> {
    // Safe: `LINE` is a constant; values are bound.
    let sql = format!(
        "UPDATE pnotes SET body = coalesce(body, '') || {LINE}, groupname = $4, \"user\" = $1, \
           assigned_to = $2, message_status = $5, title = $6 \
         WHERE pid = $7 AND id = $8"
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(&message.from)
        .bind(&message.to)
        .bind(&message.text)
        .bind(&message.group)
        .bind(&message.status)
        .bind(&message.title)
        .bind(pid)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Mark the message `id` of the patient `pid` deleted.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn delete(conn: &mut PgConnection, pid: i64, id: i64) -> Result<(), Error> {
    sqlx::query("UPDATE pnotes SET deleted = 1 WHERE pid = $1 AND id = $2")
        .bind(pid)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Which transactions to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Of {
    /// A patient's.
    Patient(i64),
    /// The one with this id, if it has fields.
    Form(i64),
}

const ROWS: &str = "SELECT d.form_id, t.title, t.groupname, \
       (array_agg(t.authorized ORDER BY t.id))[1] AS authorized, \
       max(CASE WHEN d.field_id COLLATE openemr_ci = 'body' THEN d.field_value ELSE '' END) AS \"body\", \
       max(CASE WHEN d.field_id COLLATE openemr_ci = 'refer_date' THEN d.field_value ELSE '' END) AS \"refer_date\", \
       max(CASE WHEN d.field_id COLLATE openemr_ci = 'refer_diag' THEN d.field_value ELSE '' END) AS \"refer_diag\", \
       max(CASE WHEN d.field_id COLLATE openemr_ci = 'refer_from' THEN d.field_value ELSE '' END) AS \"refer_from\", \
       max(CASE WHEN d.field_id COLLATE openemr_ci = 'refer_to' THEN d.field_value ELSE '' END) AS \"refer_to\", \
       max(CASE WHEN d.field_id COLLATE openemr_ci = 'refer_risk_level' THEN d.field_value ELSE '' END) AS \"refer_risk_level\", \
       max(CASE WHEN d.field_id COLLATE openemr_ci = 'refer_vitals' THEN d.field_value ELSE '' END) AS \"refer_vitals\", \
       max(CASE WHEN d.field_id COLLATE openemr_ci = 'refer_authorization' THEN d.field_value ELSE '' END) AS \"refer_authorization\", \
       max(CASE WHEN d.field_id COLLATE openemr_ci = 'refer_visits' THEN d.field_value ELSE '' END) AS \"refer_visits\", \
       max(CASE WHEN d.field_id COLLATE openemr_ci = 'refer_validFrom' THEN d.field_value ELSE '' END) AS \"refer_validFrom\", \
       max(CASE WHEN d.field_id COLLATE openemr_ci = 'refer_validThrough' THEN d.field_value ELSE '' END) AS \"refer_validThrough\" \
     FROM transactions t LEFT JOIN lbt_data d ON d.form_id = t.id";

/// The rows of `wanted` (`AP6.115`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn transactions(
    conn: &mut PgConnection,
    wanted: Of,
) -> Result<Vec<Map<String, Value>>, Error> {
    let (column, id) = match wanted {
        Of::Patient(pid) => ("t.pid", pid),
        Of::Form(id) => ("d.form_id", id),
    };
    let query = format!(
        "{ROWS} WHERE {column} = $1 GROUP BY d.form_id, t.groupname, t.title \
         ORDER BY d.form_id NULLS LAST, t.title, t.groupname"
    );
    objects(conn, query, vec![Bind::Int(id)]).await
}

/// The id of a user whose `npi` is `npi`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn user_with_npi(conn: &mut PgConnection, npi: &str) -> Result<Option<i64>, Error> {
    Ok(sqlx::query_scalar(
        "SELECT id::bigint FROM users WHERE npi = $1 COLLATE openemr_ci ORDER BY id LIMIT 1",
    )
    .bind(npi)
    .fetch_optional(&mut *conn)
    .await?)
}

/// A new transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transaction<'a> {
    /// `pid`.
    pub pid: i64,
    /// `title`.
    pub title: &'a str,
    /// `groupname`.
    pub group: &'a str,
    /// `user`.
    pub user: &'a str,
}

/// Store `new` and its fields together; the transaction's id.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails; nothing is then stored.
pub async fn create(
    conn: &mut PgConnection,
    new: &Transaction<'_>,
    fields: &[(&str, Option<String>)],
) -> Result<i64, Error> {
    let mut tx = conn.begin().await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO transactions (date, title, pid, groupname, authorized, \"user\") \
         VALUES (LOCALTIMESTAMP(0), left($1, 255), $2, left($3, 255), 1, $4) RETURNING id",
    )
    .bind(new.title)
    .bind(new.pid)
    .bind(new.group)
    .bind(new.user)
    .fetch_one(&mut *tx)
    .await?;
    for (name, value) in fields {
        sqlx::query("INSERT INTO lbt_data (form_id, field_id, field_value) VALUES ($1, $2, $3)")
            .bind(id)
            .bind(name)
            .bind(value)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(id)
}

/// Date the transaction `id` now and replace the values of `fields` it has.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails; nothing is then changed.
pub async fn change(
    conn: &mut PgConnection,
    id: i64,
    fields: &[(&str, String)],
) -> Result<(), Error> {
    let mut tx = conn.begin().await?;
    sqlx::query("UPDATE transactions SET date = LOCALTIMESTAMP(0) WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for (name, value) in fields {
        sqlx::query(
            "UPDATE lbt_data SET field_value = $1 WHERE field_id COLLATE openemr_ci = $2 AND form_id = $3",
        )
            .bind(value)
            .bind(name)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}
