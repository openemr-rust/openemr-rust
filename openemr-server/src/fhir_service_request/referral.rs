//! A referral as a `ServiceRequest` (`fhir:FH7.126`, `FH7.127`), as OpenEMR's
//! `FhirServiceRequestReferralService` builds it.

use openemr_db::codes;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use super::{PROFILE, SNOMED, reference};
use crate::fhir_allergy::{a_coding, parsed};
use crate::fhir_encounter::{coding, given, instant};

fn referral_concept() -> Value {
    json!({ "coding": [coding(SNOMED, "3457005", Some("Patient referral"))] })
}

/// What became of the referral.
fn status(record: &Map<String, Value>) -> &'static str {
    match given(record, "task_status") {
        _ if given(record, "reply_date").is_some() => "completed",
        Some("completed") => "completed",
        Some("cancelled" | "rejected" | "failed") => "revoked",
        Some("entered-in-error") => "entered-in-error",
        _ => "active",
    }
}

/// A stored referral date, when it is one.
pub(super) fn date(stored: &str) -> Option<&str> {
    let day = stored.get(..10)?;
    let shaped = day.bytes().enumerate().all(|(at, byte)| match at {
        4 | 7 => byte == b'-',
        _ => byte.is_ascii_digit(),
    });
    (shaped && day != "0000-00-00").then_some(day)
}

/// The codes of `list` whose type is known, each with its description, and the
/// entries that have none.
async fn coded<'a>(
    conn: &mut PgConnection,
    list: &'a str,
) -> Result<(Vec<Value>, Vec<&'a str>), openemr_db::Error> {
    let (mut codings, mut words) = (Vec::new(), Vec::new());
    for (system, code, full) in parsed(list) {
        match system.filter(|_| full.contains(':')) {
            Some(system) => {
                let described = codes::lookup_description(conn, full).await?;
                let display = Some(described.as_str()).filter(|d| !d.is_empty());
                codings.push(a_coding(Some(system), code, display));
            }
            None => words.push(full),
        }
    }
    Ok((codings, words))
}

/// The service asked for.
async fn requested(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
) -> Result<Value, openemr_db::Error> {
    let list = given(record, "refer_related_code").unwrap_or_default();
    let (codings, words) = coded(conn, list).await?;
    let mut out = if codings.is_empty() {
        referral_concept()
    } else {
        json!({ "coding": codings })
    };
    if codings.is_empty() && !words.is_empty() {
        out["text"] = json!(words.join("; "));
    }
    Ok(out)
}

/// Each coded diagnosis, then the others as words.
async fn reasons(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
) -> Result<Vec<Value>, openemr_db::Error> {
    let list = given(record, "refer_diag").unwrap_or_default();
    let (codings, words) = coded(conn, list).await?;
    let mut out: Vec<Value> = codings
        .into_iter()
        .map(|c| json!({ "coding": [c] }))
        .collect();
    if !words.is_empty() {
        out.push(json!({ "text": words.join("; ") }));
    }
    Ok(out)
}

/// Who referred, or to whom: a reference when they are a resource, else a name.
fn person(record: &Map<String, Value>, who: &str) -> Option<Value> {
    let at = |part| given(record, &format!("{who}_{part}")).map(str::to_owned);
    let name = at("name");
    if let (Some(id), Some(kind)) = (at("uuid"), at("kind")) {
        let mut out = reference(&kind, &id);
        if let Some(name) = name {
            out["display"] = json!(name);
        }
        return Some(out);
    }
    name.map(|name| json!({ "display": name }))
}

/// The resource of a referral (`FH7.126`).
pub(super) async fn resource(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
    offset: &str,
) -> Result<Value, openemr_db::Error> {
    let mut out = json!({
        "resourceType": "ServiceRequest",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1", "profile": [PROFILE] },
        "status": status(record),
        "intent": "order",
        "category": [referral_concept()],
        "code": requested(conn, record).await?,
    });
    if let Some(changed) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    if let Some(patient) = given(record, "puuid") {
        out["subject"] = reference("Patient", patient);
    }
    if let Some(referred) = given(record, "refer_date").and_then(date) {
        out["authoredOn"] = json!(referred);
    }
    if let Some(requester) = person(record, "requester") {
        out["requester"] = requester;
    }
    if let Some(performer) = person(record, "performer") {
        out["performer"] = json!([performer]);
    }
    let reasons = reasons(conn, record).await?;
    if !reasons.is_empty() {
        out["reasonCode"] = Value::Array(reasons);
    }
    if let Some(body) = given(record, "body") {
        out["note"] = json!([{ "text": body }]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::status;
    use serde_json::json;

    #[test]
    fn a_refused_referral_is_not_called_active() {
        let of = |record: serde_json::Value| status(record.as_object().expect("object"));
        for refused in ["rejected", "failed", "cancelled"] {
            assert_eq!(of(json!({ "task_status": refused })), "revoked");
        }
        assert_eq!(of(json!({"task_status": "accepted"})), "active");
        let replied = json!({"task_status": "rejected", "reply_date": "2025-01-09"});
        assert_eq!(of(replied), "completed");
    }
}
