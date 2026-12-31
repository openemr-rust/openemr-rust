//! Referrals as OpenEMR's `ReferralService::search` reads them
//! (`src/Services/ReferralService.php`): `transactions` of the form `LBTref`.

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::{Bind, objects};

/// One field of the referral.
macro_rules! field {
    ($name:literal) => {
        concat!(
            "(SELECT d.field_value FROM lbt_data d WHERE d.form_id = t.id AND d.field_id COLLATE openemr_ci = '",
            $name,
            "') AS ",
            $name
        )
    };
}

/// The recipient's own task for the referral: not one that OpenEMR set aside.
const TASK: &str = "(SELECT k.status FROM task k \
    JOIN lbt_data d ON d.form_id = t.id AND d.field_id COLLATE openemr_ci = 'refer_to' \
    JOIN users w ON w.id::text = d.field_value \
    WHERE k.focus_type COLLATE openemr_ci = 'ServiceRequest' AND k.focus_uuid = t.uuid AND k.owner_uuid = w.uuid \
      AND k.code COLLATE openemr_ci = 'fulfill' AND k.part_of_uuid IS NULL \
      AND NOT (k.status COLLATE openemr_ci IN ('cancelled', 'entered-in-error') AND coalesce(k.status_reason, '') IN \
        ('The referral was sent to another recipient.', \
         'The referral no longer names a recipient.', \
         'The referral was deleted.', \
         'The referral''s reply was cleared.')) \
    ORDER BY k.id DESC LIMIT 1) AS task_status";

const FIELDS: &str = concat!(
    field!("refer_date"),
    ", ",
    field!("refer_from"),
    ", ",
    field!("refer_to"),
    ", ",
    field!("body"),
    ", ",
    field!("refer_diag"),
    ", ",
    field!("refer_related_code"),
    ", ",
    field!("reply_date")
);

/// A user who is a practitioner.
macro_rules! practitioner {
    ($alias:literal) => {
        concat!(
            "coalesce(",
            $alias,
            ".npi, '') <> '' AND (coalesce(",
            $alias,
            ".username, '') <> '' OR ",
            $alias,
            ".abook_type COLLATE openemr_ci IN ('ord_lab', 'spe', 'external_provider'))"
        )
    };
}

/// The name of an address book organization.
const ORGANIZATION: &str = "coalesce(nullif(trim(f.organization), ''), \
    nullif(trim(concat_ws(' ', f.fname, f.lname)), ''))";

const PEOPLE: &str = concat!(
    "a.uuid::text AS requester_uuid, trim(concat_ws(' ', a.fname, a.lname)) AS requester_name, \
     CASE WHEN ",
    practitioner!("a"),
    " THEN 'Practitioner' END AS requester_kind, f.uuid::text AS performer_uuid, \
     CASE WHEN ",
    practitioner!("f"),
    " THEN 'Practitioner' WHEN f.abook_type COLLATE openemr_ci = 'external_org' AND coalesce(f.username, '') = '' \
     THEN 'Organization' END AS performer_kind"
);

/// The referrals whose uuid is in every set of `ids` and whose patient is in
/// every set of `patients`, by transaction id; with `recipient`, only those
/// sent to that user, with a task of theirs that was not set aside
/// (`$recipientOnly`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    ids: &[Vec<Uuid>],
    patients: &[Vec<Uuid>],
    recipient: Option<Uuid>,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut source = format!(
        "SELECT t.id, t.uuid, t.pid, p.uuid AS puuid, t.date, {FIELDS}, {TASK}, \
         (SELECT max(k.last_modified) FROM task k WHERE k.focus_type COLLATE openemr_ci = 'ServiceRequest' \
           AND k.focus_uuid = t.uuid AND k.code COLLATE openemr_ci = 'fulfill' AND k.part_of_uuid IS NULL) AS tasked \
         FROM transactions t JOIN patient_data p ON p.pid = t.pid \
         WHERE t.title COLLATE openemr_ci = 'LBTref' AND t.uuid IS NOT NULL"
    );
    for set in ids {
        within(&mut source, &mut binds, &["t.uuid"], set);
    }
    for set in patients {
        within(&mut source, &mut binds, &["p.uuid"], set);
    }
    let only = if let Some(recipient) = recipient {
        binds.push(Bind::Text(recipient.to_string()));
        format!(
            "WHERE f.uuid::text = ${} AND r.task_status IS NOT NULL",
            binds.len()
        )
    } else {
        String::new()
    };
    let query = format!(
        "SELECT r.uuid::text AS uuid, r.pid, r.puuid::text AS puuid, r.refer_date, r.refer_from, r.body, \
           r.refer_diag, r.refer_related_code, r.reply_date, r.task_status, \
           to_char(greatest(r.date, r.tasked), 'YYYY-MM-DD HH24:MI:SS') AS last_update, \
           {PEOPLE}, CASE WHEN f.abook_type COLLATE openemr_ci = 'external_org' AND coalesce(f.username, '') = '' \
             THEN {ORGANIZATION} ELSE coalesce(nullif(trim(concat_ws(' ', f.fname, f.lname)), ''), \
             f.organization) END AS performer_name \
         FROM ({source}) r \
         LEFT JOIN users a ON a.id::text = r.refer_from \
         LEFT JOIN users f ON f.id::text = r.refer_to \
         {only} ORDER BY r.id"
    );
    objects(conn, query, binds).await
}
