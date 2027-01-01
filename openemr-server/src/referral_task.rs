//! A referral's own FHIR Task (`FH7.342`, `FH7.343`): what an update may not
//! change, and the notice its referrer gets, as OpenEMR's
//! `ReferralTaskService` and `ReferralTaskNotice` do (`src/Services`).

use serde_json::{Map, Value, json};
use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

/// What makes a task a referral's own, as stored.
#[derive(Debug, Default, Clone)]
pub(crate) struct Stored {
    pub(crate) code: Option<String>,
    pub(crate) part_of: Option<Uuid>,
    pub(crate) focus: (Option<String>, Option<Uuid>),
    pub(crate) owner: (Option<String>, Option<Uuid>),
}

impl Stored {
    /// The referral, when this is its own task (`isReferralTask`).
    fn referral(&self) -> Option<Uuid> {
        (self.code.as_deref() == Some("fulfill")
            && self.part_of.is_none()
            && self.focus.0.as_deref() == Some("ServiceRequest"))
        .then_some(self.focus.1)
        .flatten()
    }

    /// Whether `fields` name the owner the task has, with its type.
    pub(crate) fn keeps_owner(&self, fields: &Map<String, Value>) -> bool {
        let named = text(fields, "owner_uuid").and_then(|u| Uuid::try_parse(u).ok());
        named == self.owner.1 && text(fields, "owner_type") == self.owner.0.as_deref()
    }

    /// `lockedChanges`: what `fields` may not change.
    fn locked(&self, fields: &Map<String, Value>) -> Map<String, Value> {
        let same = |column: &str, before: Option<&str>| {
            let now = fields.get(column).and_then(Value::as_str);
            before
                .unwrap_or_default()
                .eq_ignore_ascii_case(now.unwrap_or_default())
        };
        let uuid = |uuid: Option<Uuid>| uuid.map(|u| u.to_string());
        let pair = |element: &str, (kind, id): &(Option<String>, Option<Uuid>)| {
            same(&format!("{element}_type"), kind.as_deref())
                && same(&format!("{element}_uuid"), uuid(*id).as_deref())
        };
        let mut problems = Map::new();
        if !same("code", self.code.as_deref()) {
            problems.insert(
                "code".into(),
                json!("Task.code can't change on a referral's Task"),
            );
        }
        if !pair("focus", &self.focus) {
            problems.insert(
                "focus".into(),
                json!("Task.focus can't change on a referral's Task"),
            );
        }
        if self.owner.1.is_some() && !pair("owner", &self.owner) {
            problems.insert(
                "owner".into(),
                json!(
                    "Task.owner can't change on a referral's Task: send the referral elsewhere from its Refer To"
                ),
            );
        }
        if fields.get("part_of_uuid").is_some_and(|p| !p.is_null()) {
            problems.insert(
                "partOf".into(),
                json!("Task.partOf can't be set on a referral's Task"),
            );
        }
        problems
    }
}

/// The referral `uuid` (`getReferralByUuid`).
async fn referral(
    conn: &mut PgConnection,
    uuid: Uuid,
) -> Result<Option<Map<String, Value>>, openemr_db::Error> {
    let found = openemr_db::fhir_referrals::search(conn, &[vec![uuid]], &[], None).await?;
    Ok(found.into_iter().next())
}

/// `writeProblems` (`FH7.342`): why `fields` may not replace the task.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn problems(
    conn: &mut PgConnection,
    stored: &Stored,
    fields: &Map<String, Value>,
) -> Result<Map<String, Value>, openemr_db::Error> {
    let Some(focus) = stored.referral() else {
        return Ok(Map::new());
    };
    let problems = stored.locked(fields);
    if problems.is_empty() || referral(conn, focus).await?.is_none() {
        return Ok(Map::new());
    }
    Ok(problems)
}

/// The notice's words (`ReferralTaskNotice::text`), for a status that has
/// one.
fn notice(status: &str, recipient: &str, date: Option<&str>, reason: &str) -> Option<String> {
    if !["accepted", "rejected", "completed", "failed", "cancelled"].contains(&status) {
        return None;
    }
    let made = date.map_or_else(String::new, |date| format!(" made on {date}"));
    let end = if reason.is_empty() || matches!(status, "accepted" | "completed") {
        ".".to_owned()
    } else {
        format!(": {reason}")
    };
    Some(format!(
        "The Task for the referral to {recipient}{made} was marked {status}{end}"
    ))
}

/// Text that is not blank.
fn text<'a>(record: &'a Map<String, Value>, column: &str) -> Option<&'a str> {
    record
        .get(column)
        .and_then(Value::as_str)
        .filter(|t| !t.trim().is_empty())
}

/// `notifyReferrer`: a note to the user who referred the patient.
async fn notify(
    conn: &mut PgConnection,
    user: &str,
    (focus, owner): (Uuid, Option<Uuid>),
    fields: &Map<String, Value>,
) -> Result<(), openemr_db::Error> {
    let Some(referral) = referral(conn, focus).await? else {
        return Ok(());
    };
    let recipient = text(&referral, "performer_uuid").and_then(|u| Uuid::try_parse(u).ok());
    let from = text(&referral, "refer_from").and_then(|f| f.trim().parse::<i64>().ok());
    let pid = referral.get("pid").and_then(Value::as_i64);
    let (Some(from), Some(pid), true) = (from, pid, recipient.is_some() && recipient == owner)
    else {
        return Ok(());
    };
    let status = text(fields, "status").unwrap_or_default();
    let reason = text(fields, "status_reason").unwrap_or_default();
    let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = text(&referral, "performer_name").unwrap_or("the recipient");
    let Some(words) = notice(status, name, text(&referral, "refer_date"), &reason) else {
        return Ok(());
    };
    let to: Option<String> = sqlx::query_scalar(
        "SELECT username FROM users WHERE id = $1 AND active = 1 AND username <> ''",
    )
    .bind(from)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(to) = to else {
        tracing::warn!(
            status,
            "a referral's Task changed status but its referrer is not an active user, so no one was told"
        );
        return Ok(());
    };
    openemr_db::notes::notice(conn, pid, (user, &to), ("Referral", &words)).await
}

/// `taskStatusChanged` (`FH7.343`): tell the referrer that `user` moved the
/// referral's task on from the status `from`. A notice that fails is logged,
/// and the update stands.
///
/// # Errors
///
/// [`openemr_db::Error`] when the setting cannot be read.
pub(crate) async fn changed(
    conn: &mut PgConnection,
    user: &str,
    from: &str,
    fields: &Map<String, Value>,
) -> Result<(), openemr_db::Error> {
    let to = text(fields, "status").unwrap_or_default();
    let named = |column: &str| text(fields, column).and_then(|u| Uuid::try_parse(u).ok());
    // As written: a task whose referral is gone may name another now.
    let now = Stored {
        code: text(fields, "code").map(str::to_owned),
        part_of: named("part_of_uuid"),
        focus: (
            text(fields, "focus_type").map(str::to_owned),
            named("focus_uuid"),
        ),
        owner: (None, named("owner_uuid")),
    };
    let Some(focus) = now.referral().filter(|_| from != to) else {
        return Ok(());
    };
    let on = openemr_db::login::global(conn, "fhir_referral_tasks", "0").await?;
    if !openemr_db::access::global_is_true(&on) {
        return Ok(());
    }
    let mut tx = conn.begin().await?;
    match notify(&mut tx, user, (focus, now.owner.1), fields).await {
        Ok(()) => tx.commit().await?,
        Err(error) => {
            tracing::error!(%error, status = to, "a referral's Task changed status but the referrer was not told");
            tx.rollback().await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Stored, notice};
    use serde_json::{Value, json};
    use uuid::Uuid;

    /// `FH7.342`: OpenEMR's four locked elements, compared without case.
    #[test]
    fn a_referrals_task_keeps_its_code_focus_owner_and_place() {
        let (focus, owner) = (Uuid::from_u128(0xab), Uuid::from_u128(0xcd));
        let mut stored = Stored {
            code: Some("fulfill".into()),
            part_of: None,
            focus: (Some("ServiceRequest".into()), Some(focus)),
            owner: (Some("Practitioner".into()), Some(owner)),
        };
        let same = json!({
            "code": "fulfill", "part_of_uuid": null,
            "focus_type": "ServiceRequest", "focus_uuid": focus.to_string().to_uppercase(),
            "owner_type": "Practitioner", "owner_uuid": owner.to_string(),
        });
        let locked = |stored: &Stored, fields: &Value| -> Vec<String> {
            let problems = stored.locked(fields.as_object().expect("fields"));
            problems.keys().cloned().collect()
        };
        assert_eq!(locked(&stored, &same), Vec::<String>::new());
        assert_eq!(stored.referral(), Some(focus));
        let other = json!({ "part_of_uuid": owner.to_string() });
        assert_eq!(
            locked(&stored, &other),
            ["code", "focus", "owner", "partOf"]
        );
        // One with no owner yet may be given one.
        stored.owner = (None, None);
        assert_eq!(locked(&stored, &same), Vec::<String>::new());
        stored.part_of = Some(owner);
        assert_eq!(stored.referral(), None, "a part of another task");
    }

    /// `FH7.342`: the owner and focus are each an id of a type.
    #[test]
    fn an_id_of_another_type_is_another_owner_or_focus() {
        let (focus, owner) = (Uuid::from_u128(0xab), Uuid::from_u128(0xcd));
        let stored = Stored {
            code: Some("fulfill".into()),
            part_of: None,
            focus: (Some("ServiceRequest".into()), Some(focus)),
            owner: (Some("Practitioner".into()), Some(owner)),
        };
        let sent = |focus_type: &str, owner_type: &str, named: Uuid| {
            let fields = json!({
                "code": "fulfill",
                "focus_type": focus_type, "focus_uuid": focus.to_string(),
                "owner_type": owner_type, "owner_uuid": named.to_string(),
            });
            let fields = fields.as_object().expect("fields").clone();
            let locked: Vec<String> = stored.locked(&fields).keys().cloned().collect();
            (stored.keeps_owner(&fields), locked)
        };
        let kept = sent("ServiceRequest", "Practitioner", owner);
        assert_eq!(kept, (true, Vec::new()));
        let typed = sent("ServiceRequest", "Organization", owner);
        assert_eq!(typed, (false, vec!["owner".to_owned()]));
        let other = sent("ServiceRequest", "Practitioner", focus);
        assert_eq!(other, (false, vec!["owner".to_owned()]));
        let moved = sent("Condition", "Practitioner", owner);
        assert_eq!(moved, (true, vec!["focus".to_owned()]));
    }

    /// `FH7.343`: OpenEMR's words.
    #[test]
    fn a_notice_says_what_became_of_the_referral() {
        let day = Some("2026-01-02");
        assert_eq!(
            notice("accepted", "Dr. Test", day, "ignored").as_deref(),
            Some("The Task for the referral to Dr. Test made on 2026-01-02 was marked accepted.")
        );
        assert_eq!(
            notice("rejected", "Dr. Test", None, "No room").as_deref(),
            Some("The Task for the referral to Dr. Test was marked rejected: No room")
        );
        assert_eq!(
            notice("failed", "Dr. Test", None, "").as_deref(),
            Some("The Task for the referral to Dr. Test was marked failed.")
        );
        assert_eq!(notice("in-progress", "Dr. Test", day, ""), None);
    }
}
