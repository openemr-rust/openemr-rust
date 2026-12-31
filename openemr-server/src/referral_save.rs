//! The FHIR Task a saved referral makes (`AP6.139`–`AP6.142`), as OpenEMR's
//! `ReferralTaskService::afterSave` and `ReferralNoticeService` do
//! (`src/Services`).

use openemr_db::records::{Table, fill_missing_uuids};
use serde_json::{Map, Value};
use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

use crate::api_validate::is_email;

type Referral = Map<String, Value>;

/// A task that is the referral's own: the same words in each query.
macro_rules! own {
    () => {
        "focus_type COLLATE openemr_ci = 'ServiceRequest' AND code COLLATE openemr_ci = 'fulfill' \
         AND part_of_uuid IS NULL AND focus_uuid = "
    };
}
macro_rules! open {
    () => {
        " AND status COLLATE openemr_ci NOT IN ('completed', 'cancelled', 'entered-in-error', 'failed', 'rejected')"
    };
}

/// Text that is not blank.
fn text<'a>(referral: &'a Referral, column: &str) -> Option<&'a str> {
    referral
        .get(column)
        .and_then(Value::as_str)
        .filter(|t| !t.trim().is_empty())
}

/// `<prefix>`'s uuid and, for a practitioner or organization, its type.
fn party(referral: &Referral, prefix: &str) -> (Option<Uuid>, Option<String>) {
    (
        text(referral, &format!("{prefix}_uuid")).and_then(|u| Uuid::try_parse(u).ok()),
        text(referral, &format!("{prefix}_kind")).map(str::to_owned),
    )
}

async fn is_on(conn: &mut PgConnection, name: &str) -> Result<bool, openemr_db::Error> {
    let value = openemr_db::login::global(conn, name, "0").await?;
    Ok(openemr_db::access::global_is_true(&value))
}

/// `afterSave`: bring the tasks of the referral with the transaction id `id`
/// into line with it, as the user `username`. The referral stands whatever
/// becomes of its task: a failure is logged.
///
/// # Errors
///
/// [`openemr_db::Error`] when the savepoint fails.
pub(crate) async fn after_save(
    conn: &mut PgConnection,
    id: i64,
    username: &str,
) -> Result<(), openemr_db::Error> {
    let mut tx = conn.begin().await?;
    let made = match track(&mut tx, id, username).await {
        Ok(made) => {
            tx.commit().await?;
            made
        }
        Err(error) => {
            tracing::error!(%error, transaction = id, "a referral was saved but its FHIR Task was not updated");
            tx.rollback().await?;
            None
        }
    };
    let Some(task) = made else {
        return Ok(());
    };
    let mut tx = conn.begin().await?;
    match notify(&mut tx, id, task, username).await {
        Ok(()) => tx.commit().await?,
        Err(error) => {
            tracing::error!(%error, transaction = id, "a referral's Task was made but its recipient's notice failed");
            tx.rollback().await?;
        }
    }
    Ok(())
}

/// `createTaskForReferral`: the uuid of the task made, if one was.
async fn track(
    conn: &mut PgConnection,
    id: i64,
    username: &str,
) -> Result<Option<Uuid>, openemr_db::Error> {
    let tracking = is_on(conn, "fhir_referral_tasks").await?;
    let has_open: Option<bool> = sqlx::query_scalar(concat!(
        "SELECT EXISTS (SELECT 1 FROM task WHERE ",
        own!(),
        "t.uuid",
        open!(),
        ") FROM transactions t WHERE t.id = $1 AND t.title COLLATE openemr_ci = 'LBTref'"
    ))
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    if !has_open.is_some_and(|open| open || tracking) {
        return Ok(None);
    }
    for table in [Table::Transactions, Table::PatientData, Table::Users] {
        fill_missing_uuids(conn, table).await?;
    }
    // Two saves of one referral take turns, so that it gets one task.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('referral task', $1))")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    let uuid: Option<Uuid> = sqlx::query_scalar("SELECT uuid FROM transactions WHERE id = $1")
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    let Some(uuid) = uuid else {
        return Ok(None);
    };
    let found = openemr_db::fhir_referrals::search(conn, &[vec![uuid]], &[], None).await?;
    let Some(referral) = found.into_iter().next() else {
        return Ok(None);
    };
    let by: Option<i64> =
        sqlx::query_scalar("SELECT id::bigint FROM users WHERE username = $1 ORDER BY id LIMIT 1")
            .bind(username)
            .fetch_optional(&mut *conn)
            .await?;
    let (recipient, kind) = party(&referral, "performer");
    cancel_open(conn, uuid, recipient, by).await?;
    // A recipient who has a task of this referral's keeps it.
    let settled =
        text(&referral, "reply_date").is_some() || text(&referral, "task_status").is_some();
    let (Some(recipient), Some(kind), Some(pid), true) = (
        recipient,
        kind,
        referral.get("pid").and_then(Value::as_i64),
        tracking && !settled,
    ) else {
        return Ok(None);
    };
    let requester = match party(&referral, "requester") {
        (Some(uuid), Some(kind)) => (Some(kind), Some(uuid)),
        _ => (None, None),
    };
    let task = openemr_db::password::comb_uuid();
    sqlx::query(
        "WITH made AS (
           INSERT INTO task (uuid, patient_id, created_by, updated_by, version, status, intent, code, code_system,
             focus_type, focus_uuid, owner_type, owner_uuid, requester_type, requester_uuid, authored_on)
           VALUES ($1, $2, $3, $3, 1, 'requested', 'order', 'fulfill', 'http://hl7.org/fhir/CodeSystem/task-code',
             'ServiceRequest', $4, $5, $6, $7, $8, LOCALTIMESTAMP(0)) RETURNING uuid)
         INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created)
         SELECT uuid, 'task', 'id', '', '', 0, 0, CURRENT_TIMESTAMP(0) FROM made",
    )
    .bind(task)
    .bind(pid)
    .bind(by)
    .bind(uuid)
    .bind(kind)
    .bind(recipient)
    .bind(requester.0)
    .bind(requester.1)
    .execute(&mut *conn)
    .await?;
    Ok(Some(task))
}

/// `cancelOpenTasks`: cancel the referral's open tasks but `keep`'s.
async fn cancel_open(
    conn: &mut PgConnection,
    referral: Uuid,
    keep: Option<Uuid>,
    by: Option<i64>,
) -> Result<(), openemr_db::Error> {
    let reason = if keep.is_some() {
        "The referral was sent to another recipient."
    } else {
        "The referral no longer names a recipient."
    };
    sqlx::query(concat!(
        "UPDATE task SET status = 'cancelled', status_reason = $3, updated_by = $4, version = version + 1, \
           last_modified = LOCALTIMESTAMP(0) WHERE ",
        own!(),
        "$1",
        open!(),
        " AND ($2::uuid IS NULL OR owner_uuid IS DISTINCT FROM $2)"
    ))
    .bind(referral)
    .bind(keep)
    .bind(reason)
    .bind(by)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The email's subject and body, which say nothing of the patient.
fn words(practice: &str, phone: &str) -> (String, String) {
    let name = if practice.is_empty() {
        "Your referring practice"
    } else {
        practice
    };
    let ask = if phone.is_empty() {
        "Please contact the practice to receive it.".to_owned()
    } else {
        format!("Please contact the practice to receive it at {phone}.")
    };
    (
        format!("Referral from {name}"),
        format!(
            "{name} has sent you a referral. This email does not include patient details. {ask}"
        ),
    )
}

/// `ReferralNoticeService::notify`: tell the recipient, and record how it
/// went in `referral_notice`.
async fn notify(
    conn: &mut PgConnection,
    id: i64,
    task: Uuid,
    username: &str,
) -> Result<(), openemr_db::Error> {
    if !is_on(conn, "fhir_referral_notify_recipient").await? {
        return Ok(());
    }
    let addresses: Option<(String, String)> = sqlx::query_as(
        "SELECT trim(coalesce(u.email_direct, '')), trim(coalesce(u.email, '')) FROM lbt_data d \
           JOIN users u ON u.id::text = d.field_value \
          WHERE d.form_id = $1 AND d.field_id COLLATE openemr_ci = 'refer_to'",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((direct, email)) = addresses else {
        return Ok(());
    };
    let (outcome, address, detail) = if !direct.is_empty() {
        ("direct_unavailable", Some(direct), None)
    } else if email.is_empty() {
        ("no_address", None, None)
    } else {
        match queue_email(conn, &email).await? {
            None => ("email_queued", Some(email), None),
            Some(why) => ("email_failed", Some(email), Some(why)),
        }
    };
    sqlx::query(
        "INSERT INTO referral_notice (transaction_id, task_uuid, outcome, address, detail, user_id, created_at) \
         VALUES ($1, $2, $3, $4, $5, (SELECT min(id) FROM users WHERE username = $6), LOCALTIMESTAMP(0))",
    )
    .bind(id)
    .bind(task)
    .bind(outcome)
    .bind(address)
    .bind(detail)
    .bind(username)
    .execute(&mut *conn)
    .await?;
    if outcome != "email_queued" {
        tracing::warn!(transaction = id, %task, outcome, "a referral's recipient was not told about their Task");
    }
    Ok(())
}

/// `byEmail`: queue the email, or why it cannot be sent.
async fn queue_email(
    conn: &mut PgConnection,
    address: &str,
) -> Result<Option<&'static str>, openemr_db::Error> {
    if !is_email(address) {
        return Ok(Some(
            "The email address in the address book entry is not valid.",
        ));
    }
    let sender = openemr_db::login::global(conn, "patient_reminder_sender_email", "").await?;
    let sender = sender.trim();
    if sender.is_empty() {
        return Ok(Some(
            "No sender email address is set for notifications (Notification Email Address).",
        ));
    }
    let practice: Option<(String, String)> = sqlx::query_as(
        "SELECT trim(coalesce(name, '')), trim(coalesce(phone, '')) FROM facility \
          WHERE primary_business_entity = 1 ORDER BY id DESC LIMIT 1",
    )
    .fetch_optional(&mut *conn)
    .await?;
    let (name, phone) = practice.unwrap_or_default();
    let (subject, body) = words(&name, &phone);
    sqlx::query(
        "INSERT INTO email_queue (sender, recipient, subject, body, datetime_queued) \
         VALUES ($1, $2, left($3, 255), $4, LOCALTIMESTAMP(0))",
    )
    .bind(sender)
    .bind(address)
    .bind(subject)
    .bind(body)
    .execute(&mut *conn)
    .await?;
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::words;

    /// `AP6.141`: OpenEMR's words.
    #[test]
    fn the_email_names_the_practice_alone() {
        assert_eq!(
            words("Test Practice", "555-0100"),
            (
                "Referral from Test Practice".to_owned(),
                "Test Practice has sent you a referral. This email does not include patient details. \
                 Please contact the practice to receive it at 555-0100."
                    .to_owned()
            )
        );
        assert_eq!(
            words("", "").1,
            "Your referring practice has sent you a referral. This email does not include patient details. \
             Please contact the practice to receive it."
        );
    }
}
