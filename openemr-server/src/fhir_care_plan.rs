//! The FHIR `CarePlan` resource (`fhir:FH7.101`–`FH7.104`), as OpenEMR's
//! `FhirCarePlanService` builds it from the plan lines of a care plan form.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_care_plans::{self, Form};
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use std::collections::BTreeSet;
use uuid::Uuid;

use crate::fhir_condition::system;
use crate::fhir_encounter::{Asking, coding, given, instant, may_see};
use crate::fhir_goal::{named, parts};
use crate::fhir_search::{ByPatient, Refused, bundle, by_patient_changed, full_uuid, refused};

type Lines = Vec<Map<String, Value>>;

fn same_form(a: &Map<String, Value>, b: &Map<String, Value>) -> bool {
    a.get("form_id") == b.get("form_id") && a.get("euuid") == b.get("euuid")
}

fn form_id(line: &Map<String, Value>) -> String {
    let part = |key| given(line, key).unwrap_or_default();
    format!("{}{}{}", part("euuid"), part("separator"), part("form_id"))
}

fn reference(kind: &str, id: &str) -> Value {
    json!({ "reference": format!("{kind}/{id}"), "type": kind })
}

/// The plan's status; none stored is `active`, a blank one `unknown`.
fn status(stored: Option<&str>) -> &'static str {
    match stored.map(str::to_lowercase).as_deref() {
        None | Some("active") => "active",
        Some("completed") => "completed",
        Some("on-hold") => "on-hold",
        Some("cancelled" | "revoked") => "revoked",
        Some("entered-in-error") => "entered-in-error",
        Some("draft") => "draft",
        Some(_) => "unknown",
    }
}

/// An activity's status: its mood's, overtaken by the plan's end
/// (`FH7.103`).
fn activity_status(mood: &str, plan: &str) -> &'static str {
    let own = match mood.to_lowercase().as_str() {
        "int" | "active" | "in-progress" => "in-progress",
        "rqo" | "prp" | "apt" | "arp" | "pln" | "planned" => "scheduled",
        "evt" | "completed" => "completed",
        "on-hold" => "on-hold",
        "cancelled" => "cancelled",
        "stopped" => "stopped",
        "entered-in-error" => "entered-in-error",
        _ => "not-started",
    };
    let pending = ["not-started", "scheduled", "in-progress", "on-hold"].contains(&own);
    match plan {
        "completed" if pending => "completed",
        "revoked" if pending => "cancelled",
        "entered-in-error" => "entered-in-error",
        _ => own,
    }
}

/// A stored code, `TYPE:code` or bare: its system when it has one, and the
/// code.
fn split(stored: &str) -> (Option<&'static str>, &str) {
    stored
        .split_once(':')
        .map_or((None, stored.trim()), |(kind, code)| {
            (system(&kind.to_uppercase()), code.trim())
        })
}

fn concept(stored: &str, text: Option<&str>) -> Option<Value> {
    let (system, code) = split(stored);
    if code.is_empty() {
        return None;
    }
    let mut out = coding(system.unwrap_or_default(), code, text);
    if system.is_none()
        && let Some(map) = out.as_object_mut()
    {
        map.shift_remove("system");
    }
    let mut concept = json!({ "coding": [out] });
    if let Some(text) = text {
        concept["text"] = json!(text);
    }
    Some(concept)
}

fn activity(line: &Map<String, Value>, plan: &str, offset: &str) -> Value {
    let mut detail = json!({
        "status": activity_status(given(line, "mood").unwrap_or_default(), plan),
    });
    if let Some(stored) = given(line, "code") {
        if let Some(code) = concept(stored, given(line, "codetext")) {
            detail["code"] = code;
        }
        let drug = split(stored).0.is_some_and(|s| s.contains("rxnorm"));
        detail["kind"] = json!(if drug {
            "MedicationRequest"
        } else {
            "ServiceRequest"
        });
    }
    if let Some(description) = given(line, "description") {
        detail["description"] = json!(description);
    }
    if let Some(date) = given(line, "date") {
        detail["scheduledPeriod"] = json!({ "start": instant(date, offset) });
    }
    if let Some(proposed) = given(line, "proposed_date")
        && Some(proposed) != given(line, "date")
    {
        detail["scheduledString"] = json!(proposed);
    }
    if let Some(id) = given(line, "author_uuid") {
        detail["performer"] = json!([reference("Practitioner", id)]);
    }
    json!({ "detail": detail })
}

/// The lines' text, each on one line.
fn texts(lines: &Lines) -> Vec<String> {
    lines
        .iter()
        .filter_map(|line| {
            // `description ?? codetext`: an empty description is kept.
            let text = match line.get("description") {
                Some(Value::String(description)) => description.as_str(),
                _ => line.get("codetext").and_then(Value::as_str)?,
            };
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            (!text.is_empty() && text != "0").then_some(text)
        })
        .collect()
}

fn narrative(texts: &[String]) -> Value {
    let mut paragraphs = String::new();
    for text in texts {
        let text = text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        paragraphs.push_str("<p>");
        paragraphs.push_str(&text);
        paragraphs.push_str("</p>");
    }
    let div = format!("<div xmlns=\"http://www.w3.org/1999/xhtml\">{paragraphs}</div>");
    json!({ "status": "generated", "div": div })
}

/// Each reason of the lines once.
fn reasons(lines: &Lines) -> Vec<Value> {
    let mut seen: Vec<&str> = Vec::new();
    lines
        .iter()
        .filter_map(|line| {
            let stored = given(line, "reason_code")?;
            if seen.contains(&stored) {
                return None;
            }
            seen.push(stored);
            concept(stored, given(line, "reason_description"))
        })
        .collect()
}

/// The resource of the form whose plan lines are `lines` (`FH7.102`), `goals`
/// the ids of the same encounter's goals.
fn resource(lines: &Lines, goals: &[String], offset: &str) -> Value {
    let first = lines.first().cloned().unwrap_or_default();
    let plan = status(first.get("plan_status").and_then(Value::as_str));
    let texts = texts(lines);
    let category = "http://hl7.org/fhir/us/core/CodeSystem/careplan-category";
    let mut out = json!({
        "resourceType": "CarePlan",
        "id": form_id(&first),
        "meta": {
            "versionId": "1",
            "profile": ["http://hl7.org/fhir/us/core/StructureDefinition/us-core-careplan"],
        },
        "text": narrative(&texts),
        "status": plan,
        "intent": "plan",
        "category": [{ "coding": [coding(category, "assess-plan", None)] }],
        "description": texts.join("\n"),
        "activity": lines
            .iter()
            .map(|line| activity(line, plan, offset))
            .collect::<Vec<_>>(),
    });
    if let Some(changed) = given(&first, "creation_date") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    let start = lines.iter().filter_map(|line| given(line, "date")).min();
    let mut period = Map::new();
    for (member, date) in [("start", start), ("end", given(&first, "date_end"))] {
        if let Some(date) = date {
            period.insert(member.to_owned(), json!(instant(date, offset)));
        }
    }
    if !period.is_empty() {
        out["period"] = Value::Object(period);
    }
    for (key, member, to) in [
        ("puuid", "subject", "Patient"),
        ("author_uuid", "author", "Practitioner"),
    ] {
        if let Some(id) = given(&first, key) {
            out[member] = reference(to, id);
        }
    }
    if !goals.is_empty() {
        out["goal"] = goals.iter().map(|id| reference("Goal", id)).collect();
    }
    let reasons = reasons(lines);
    if !reasons.is_empty() {
        out["reasonCode"] = Value::Array(reasons);
    }
    out
}

/// The plans of `search`, of the forms in every set of `forms`, that
/// `asking` may see.
async fn found(
    conn: &mut PgConnection,
    mut search: ByPatient,
    forms: &[Vec<Form>],
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [Table::PatientData, Table::FormEncounter, Table::Users] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.patients.push(vec![patient]);
    }
    let lines = fhir_care_plans::lines(conn, "plan_of_care", forms, &search.patients).await?;
    // OpenEMR compares each line's date, before the lines make a plan.
    let lines = search.changed(conn, lines, "date").await?;
    let mut plans = Vec::new();
    for form in lines.chunk_by(same_form) {
        if let Asking::Staff(username) = asking
            && let Some(first) = form.first()
            && !may_see(conn, username, first).await?
        {
            continue;
        }
        plans.push(form.to_vec());
    }
    let plans = search.page(plans);
    // Only the goals of the patients on this page are read.
    let patients: BTreeSet<Uuid> = plans
        .iter()
        .filter_map(|form| given(form.first()?, "puuid").and_then(full_uuid))
        .collect();
    let patients = [patients.into_iter().collect()];
    let goals = fhir_care_plans::lines(conn, "goal", &[], &patients).await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(plans
        .iter()
        .map(|form| {
            let encounter = form.first().and_then(|line| line.get("euuid"));
            let related: Vec<String> = goals
                .chunk_by(same_form)
                .filter_map(<[_]>::first)
                .filter(|goal| goal.get("euuid") == encounter)
                .map(form_id)
                .collect();
            resource(form, &related, &offset)
        })
        .collect())
}

/// `GET /fhir/CarePlan/:uuid` (`FH7.101`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn one(
    conn: &mut PgConnection,
    id: &str,
    asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    let forms = [parts(id)
        .map(|(e, form)| (e, form.to_owned()))
        .into_iter()
        .collect()];
    let resources = found(conn, ByPatient::default(), &forms, asking).await?;
    Ok(resources.into_iter().next().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/CarePlan` (`FH7.101`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn list(
    conn: &mut PgConnection,
    site: &str,
    query: Option<&str>,
    asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    let mut forms = Vec::new();
    let mut category = true;
    let mut rest = Vec::new();
    for (key, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()).into_owned() {
        match key.as_str() {
            "_id" if !value.is_empty() => forms.push(named(&value)),
            "category" if !value.is_empty() => {
                category &= value
                    .split(',')
                    .any(|v| v.rsplit('|').next() == Some("assess-plan"));
            }
            "status" => return Ok(refused(&Refused::NotBuilt)),
            _ => rest.push((key, value)),
        }
    }
    let search = match by_patient_changed(&rest) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    // A parameter OpenEMR does not know finds nothing.
    let nothing = !category || !search.ids.is_empty();
    let resources = if nothing {
        Vec::new()
    } else {
        found(conn, search, &forms, asking).await?
    };
    bundle(conn, site, "CarePlan", resources).await
}

#[cfg(test)]
mod tests {
    use super::{activity_status, concept, status};

    #[test]
    fn a_revoked_plans_activities_were_not_done() {
        assert_eq!(activity_status("INT", "revoked"), "cancelled");
        assert_eq!(activity_status("RQO", "completed"), "completed");
        assert_eq!(activity_status("evt", "revoked"), "completed");
        assert_eq!(activity_status("", "active"), "not-started");
        assert_eq!(status(None), "active");
        assert_eq!(status(Some("")), "unknown");
        let bare = concept("123", None).expect("code");
        assert!(bare["coding"][0].get("system").is_none());
    }
}
