//! What `CarePlanService` (8.6.0) does for the FHIR `Goal` and `CarePlan`
//! writes (`spec/fhir` `FH7.237`, `FH7.238`, `FH7.243`): a care plan form,
//! its id the encounter's uuid, `-SK-` and the form's id, and its rows.

use axum::response::Response;
use serde_json::json;
use sqlx::PgConnection;

use crate::fhir_generic_write::{Day, stored, uuid_text};
use crate::fhir_patient_write::invalid;

/// One `form_care_plan` row, its dates still to store.
#[derive(Default)]
pub(crate) struct Item {
    pub(crate) plan_status: Option<String>,
    pub(crate) code: Option<String>,
    pub(crate) codetext: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) date: Option<Day>,
    pub(crate) date_end: Option<Day>,
    pub(crate) proposed_date: Option<Day>,
}

/// `EncounterService::getActiveEncounterByUuid`: the number of an
/// encounter whose visit form is not deleted, and its patient.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn active_encounter(
    conn: &mut PgConnection,
    euuid: &str,
) -> Result<Option<(i64, i64)>, openemr_db::Error> {
    Ok(sqlx::query_as(
        "SELECT fe.encounter::bigint, fe.pid::bigint FROM form_encounter fe \
         WHERE fe.uuid = $1::uuid AND NOT EXISTS (SELECT 1 FROM forms f \
           WHERE f.encounter = fe.encounter AND f.pid = fe.pid \
             AND f.formdir = 'newpatient' AND f.deleted <> 0) \
         LIMIT 1",
    )
    .bind(euuid)
    .fetch_optional(&mut *conn)
    .await?)
}

/// The encounter's uuid and the form's id a care plan's id names:
/// `<uuid>-SK-<form>`, or the older `<uuid>_<form>`.
pub(crate) fn key_parts(id: &str) -> Option<(&str, i64)> {
    let separator = if id.contains('_') { "_" } else { "-SK-" };
    let mut parts = id.split(separator);
    let euuid = parts.next().unwrap_or_default();
    let form = parts.next().unwrap_or_default();
    let form: i64 = form.trim().parse().ok().filter(|f| *f > 0)?;
    uuid_text(euuid).then_some((euuid, form))
}

/// The caller's `authProvider`, the group their forms are filed under.
async fn group_of(conn: &mut PgConnection, user: &str) -> Result<String, openemr_db::Error> {
    Ok(openemr_db::encounters::group_of(conn, user)
        .await?
        .unwrap_or_default())
}

/// `insertFormCarePlanRow` of `item` in the form `form`, of `kind`.
async fn insert_row(
    conn: &mut PgConnection,
    (kind, form, pid, encounter): (&str, i64, i64, i64),
    (user, group): (&str, &str),
    item: Item,
) -> Result<(), openemr_db::Error> {
    let mut dates = Vec::new();
    for day in [item.date, item.date_end, item.proposed_date] {
        dates.push(match day {
            Some(day) => Some(stored(conn, day, true).await?),
            None => None,
        });
    }
    sqlx::query(
        "INSERT INTO form_care_plan (id, pid, groupname, \"user\", encounter, authorized, activity, \
           code, codetext, description, date, date_end, proposed_date, plan_status, care_plan_type, \
           note_related_to, reason_code, reason_status, reason_description, reason_date_low, \
           reason_date_high) \
         VALUES ($1, $2, $3, $4, $5::text, 0, 1, $6, $7, $8, $9::timestamp, $10::timestamp, \
           $11::timestamp, $12, $13, '', '', '', '', NULL, NULL)",
    )
    .bind(form)
    .bind(pid)
    .bind(group)
    .bind(user)
    .bind(encounter)
    .bind(item.code.unwrap_or_default())
    .bind(item.codetext.unwrap_or_default())
    .bind(item.description.unwrap_or_default())
    .bind(dates[0].clone())
    .bind(dates[1].clone())
    .bind(dates[2].clone())
    .bind(item.plan_status)
    .bind(kind)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

fn no_items() -> Response {
    invalid(&json!({ "activity": "At least one care plan item is required" }))
}

/// `CarePlanService::create`: a `Care Plan Form` of `kind` in the
/// encounter, its id the next of `sequences`, filed under the caller and
/// their group, with `items`; its id.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    (kind, user): (&str, &str),
    (pid, encounter, owner): (i64, i64, i64),
    items: Vec<Item>,
) -> Result<Result<i64, Response>, openemr_db::Error> {
    if items.is_empty() {
        return Ok(Err(no_items()));
    }
    if owner != pid {
        let text = "Encounter reference does not belong to this patient";
        return Ok(Err(invalid(&json!({ "encounter": text }))));
    }
    let group = group_of(conn, user).await?;
    let form = openemr_db::encounters::next_number(conn).await?;
    sqlx::query(
        "INSERT INTO forms (date, encounter, form_name, form_id, pid, \"user\", groupname, \
           authorized, formdir, therapy_group_id) \
         VALUES (LOCALTIMESTAMP(0), $1, 'Care Plan Form', $2, $3, $4, $5, 0, 'care_plan', NULL)",
    )
    .bind(encounter)
    .bind(form)
    .bind(pid)
    .bind(user)
    .bind(&group)
    .execute(&mut *conn)
    .await?;
    for item in items {
        insert_row(conn, (kind, form, pid, encounter), (user, &group), item).await?;
    }
    Ok(Ok(form))
}

/// `CarePlanService::replace`: the rows of the form `form` of `kind` in
/// the encounter, of the patient `pid`, replaced by `items`.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn replace(
    conn: &mut PgConnection,
    (kind, user): (&str, &str),
    (pid, encounter, form): (i64, i64, i64),
    items: Vec<Item>,
) -> Result<Result<(), Response>, openemr_db::Error> {
    let existing: Option<i64> = sqlx::query_scalar(
        "SELECT f.pid::bigint FROM forms f \
         JOIN form_care_plan fcp ON fcp.id = f.form_id AND fcp.encounter = f.encounter::text \
           AND fcp.pid = f.pid \
         WHERE f.encounter = $1 AND f.form_id = $2 AND f.formdir = 'care_plan' AND f.deleted = 0 \
           AND fcp.care_plan_type = $3 LIMIT 1",
    )
    .bind(encounter)
    .bind(form)
    .bind(kind)
    .fetch_optional(&mut *conn)
    .await?
    .flatten();
    let Some(owner) = existing else {
        let text = "Care plan form not found for given encounter and form id";
        return Ok(Err(invalid(&json!({ "uuid": text }))));
    };
    if items.is_empty() {
        return Ok(Err(no_items()));
    }
    if owner != pid {
        let text = "Care plan does not belong to the referenced patient";
        return Ok(Err(invalid(&json!({ "subject": text }))));
    }
    sqlx::query(
        "DELETE FROM form_care_plan WHERE id = $1 AND pid = $2 AND encounter = $3::text \
           AND care_plan_type = $4",
    )
    .bind(form)
    .bind(pid)
    .bind(encounter)
    .bind(kind)
    .execute(&mut *conn)
    .await?;
    let group = group_of(conn, user).await?;
    for item in items {
        insert_row(conn, (kind, form, pid, encounter), (user, &group), item).await?;
    }
    Ok(Ok(()))
}

#[cfg(test)]
mod tests {
    use super::key_parts;

    #[test]
    fn ids_name_an_encounter_and_a_form() {
        let euuid = "00000000-0000-4000-a000-000000009801";
        assert_eq!(key_parts(&format!("{euuid}-SK-9871")), Some((euuid, 9871)));
        assert_eq!(key_parts(&format!("{euuid}_9871")), Some((euuid, 9871)));
        assert_eq!(key_parts(&format!("{euuid}-SK-0")), None);
        assert_eq!(key_parts("nope-SK-1"), None);
    }
}
