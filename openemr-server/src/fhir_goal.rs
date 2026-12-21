//! The FHIR `Goal` resource (`fhir:FH7.97`–`FH7.100`), as OpenEMR's
//! `FhirGoalService` builds it from the goal lines of a care plan form.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::records::{self, Table};
use openemr_db::{codes, fhir_care_plans};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_allergy::{a_coding, parsed};
use crate::fhir_encounter::{Asking, coding, given, instant, may_see};
use crate::fhir_search::{ByPatient, bundle, by_patient_changed, full_uuid, refused};

type Lines = Vec<Map<String, Value>>;

/// The encounter's uuid and the form's number in a goal's id (`FH7.97`).
pub(crate) fn parts(id: &str) -> Option<(Uuid, &str)> {
    let (encounter, form) = id.split_once('_').or_else(|| id.split_once("-SK-"))?;
    let digits = !form.is_empty() && form.bytes().all(|b| b.is_ascii_digit());
    let encounter = full_uuid(encounter)?;
    digits.then_some((encounter, form))
}

fn data_missing() -> Value {
    let url = "http://hl7.org/fhir/StructureDefinition/data-absent-reason";
    json!({ "extension": [{ "valueCode": "unknown", "url": url }] })
}

fn lifecycle(stored: &str) -> &'static str {
    match stored.trim().to_lowercase().as_str() {
        "completed" => "completed",
        "cancelled" | "canceled" | "revoked" => "cancelled",
        "on-hold" => "on-hold",
        "entered-in-error" => "entered-in-error",
        "draft" => "proposed",
        _ => "active",
    }
}

fn achievement(stored: &str) -> Option<Value> {
    let (code, display) = match stored.trim().to_lowercase().as_str() {
        "completed" => ("achieved", "Achieved"),
        "active" => ("in-progress", "In Progress"),
        "on-hold" => ("sustaining", "Sustaining"),
        "cancelled" | "canceled" => ("not-achieved", "Not Achieved"),
        _ => return None,
    };
    let system = "http://terminology.hl7.org/CodeSystem/goal-achievement";
    Some(json!({ "coding": [coding(system, code, Some(display))] }))
}

/// Whether a line speaks of social needs (`FhirGoalService::isSDOHGoal`).
fn social(lines: &Lines) -> bool {
    const WORDS: [&str; 9] = [
        "social",
        "housing",
        "food",
        "transportation",
        "education",
        "employment",
        "financial",
        "social support",
        "stress",
    ];
    lines.iter().any(|line| {
        let said = ["description", "codetext"]
            .into_iter()
            .filter_map(|key| given(line, key))
            .any(|text| {
                let text = text.to_lowercase();
                WORDS.iter().any(|word| text.contains(word))
            });
        let coded =
            given(line, "code").is_some_and(|code| code.contains("SDOH") || code.contains("96777"));
        said || coded
    })
}

/// A line's code with its description, when it has one.
async fn line_code(
    conn: &mut PgConnection,
    line: &Map<String, Value>,
) -> Result<Option<Value>, openemr_db::Error> {
    let Some((system, code, text)) = parsed(given(line, "code").unwrap_or_default())
        .first()
        .copied()
    else {
        return Ok(None);
    };
    let described = codes::lookup_description(conn, text).await?;
    let display = Some(described.replace('`', "'")).filter(|d| !d.is_empty());
    Ok(Some(a_coding(system, code, display.as_deref())))
}

/// A line's text, backticks as apostrophes.
fn said(line: &Map<String, Value>) -> String {
    let text = line
        .get("description")
        .and_then(Value::as_str)
        .or_else(|| line.get("codetext").and_then(Value::as_str));
    text.unwrap_or_default().replace('`', "'")
}

/// The description, and a target for each line.
async fn aims(
    conn: &mut PgConnection,
    lines: &Lines,
) -> Result<(Value, Vec<Value>), openemr_db::Error> {
    let end = lines.first().and_then(|line| given(line, "date_end"));
    let (mut codings, mut targets): (Vec<Value>, Vec<Value>) = (Vec::new(), Vec::new());
    for line in lines {
        let code = line_code(conn, line).await?;
        if let Some(code) = &code
            && !codings.iter().any(|c| c["code"] == code["code"])
        {
            codings.push(code.clone());
        }
        let mut target = json!({});
        if let Some(due) = end
            .or_else(|| given(line, "date"))
            .and_then(|d| d.get(..10))
        {
            target["dueDate"] = json!(due);
        }
        let detail = said(line).trim().to_owned();
        if given(line, "description").is_some() && !detail.is_empty() {
            target["detailString"] = json!(detail);
            target["measure"] = code.map_or_else(data_missing, |c| json!({ "coding": [c] }));
        }
        targets.push(target);
    }
    let text = lines.iter().map(said).collect::<Vec<_>>().join("\n");
    let mut description = json!({ "text": text.trim() });
    if !codings.is_empty() {
        description["coding"] = Value::Array(codings);
    }
    Ok((description, targets))
}

/// The resource of the form whose goal lines are `lines` (`FH7.98`).
async fn resource(
    conn: &mut PgConnection,
    lines: &Lines,
    offset: &str,
) -> Result<Value, openemr_db::Error> {
    let first = lines.first().cloned().unwrap_or_default();
    let part = |key| given(&first, key).unwrap_or_default();
    let (category, display) = if social(lines) {
        ("sdoh", "Social Determinants of Health")
    } else {
        ("physiological", "Physiological")
    };
    let system = "http://hl7.org/fhir/goal-category";
    let stored = part("plan_status");
    let (description, targets) = aims(conn, lines).await?;
    let mut out = json!({
        "resourceType": "Goal",
        "id": format!("{}{}{}", part("euuid"), part("separator"), part("form_id")),
        "meta": {
            "versionId": "1",
            "profile": ["http://hl7.org/fhir/us/core/StructureDefinition/us-core-goal"],
        },
        "lifecycleStatus": lifecycle(stored),
        "category": [{ "coding": [coding(system, category, Some(display))] }],
        "description": description,
        "target": targets,
    });
    if let Some(changed) = given(&first, "creation_date") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    if let Some(achieved) = achievement(stored) {
        out["achievementStatus"] = achieved;
    }
    for (key, member, to) in [
        ("puuid", "subject", "Patient"),
        ("provider_uuid", "expressedBy", "Practitioner"),
    ] {
        if let Some(id) = given(&first, key) {
            out[member] = json!({ "reference": format!("{to}/{id}"), "type": to });
        }
    }
    Ok(out)
}

/// The goals of the patients named, or the form `only`, that `asking` may see.
async fn found(
    conn: &mut PgConnection,
    mut search: ByPatient,
    only: Option<(Uuid, &str)>,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [Table::PatientData, Table::FormEncounter, Table::Users] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.patients.push(vec![patient]);
    }
    // An `_id` of this resource is no uuid, so any other search by it is one
    // that finds nothing.
    if !search.ids.is_empty() && only.is_none() {
        return Ok(Vec::new());
    }
    let lines = fhir_care_plans::lines(conn, "goal", only, &search.patients).await?;
    // OpenEMR compares each line's date, before the lines make a goal.
    let lines = search.changed(conn, lines, "date").await?;
    let mut goals = Vec::new();
    let same = |a: &Map<String, Value>, b: &Map<String, Value>| {
        a.get("form_id") == b.get("form_id") && a.get("euuid") == b.get("euuid")
    };
    for form in lines.chunk_by(same) {
        if let Asking::Staff(username) = asking
            && let Some(first) = form.first()
            && !may_see(conn, username, first).await?
        {
            continue;
        }
        goals.push(form.to_vec());
    }
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let mut resources = Vec::new();
    for form in search.page(goals) {
        resources.push(resource(conn, &form, &offset).await?);
    }
    Ok(resources)
}

/// `GET /fhir/Goal/:uuid` (`FH7.97`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn one(
    conn: &mut PgConnection,
    id: &str,
    asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    let resources = match parts(id) {
        Some(key) => found(conn, ByPatient::default(), Some(key), asking).await?,
        None => Vec::new(),
    };
    Ok(resources.into_iter().next().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/Goal` (`FH7.97`).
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
    let mut pairs: Vec<(String, String)> =
        form_urlencoded::parse(query.unwrap_or_default().as_bytes())
            .into_owned()
            .collect();
    let named = pairs
        .iter()
        .find(|(key, value)| key == "_id" && !value.is_empty())
        .map(|(_, value)| value.clone());
    pairs.retain(|(key, _)| key != "_id");
    if pairs
        .iter()
        .any(|(key, _)| ["lifecycle-status", "target-date", "description"].contains(&key.as_str()))
    {
        return Ok(refused(&crate::fhir_search::Refused::NotBuilt));
    }
    let search = match by_patient_changed(&pairs) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = match named.as_deref().map(parts) {
        Some(Some(key)) => found(conn, search, Some(key), asking).await?,
        Some(None) => Vec::new(),
        None => found(conn, search, None, asking).await?,
    };
    bundle(conn, site, "Goal", resources).await
}

#[cfg(test)]
mod tests {
    use super::{lifecycle, parts};

    #[test]
    fn a_revoked_goal_is_not_active() {
        assert_eq!(lifecycle("revoked"), "cancelled");
        assert_eq!(lifecycle("draft"), "proposed");
        assert_eq!(lifecycle(""), "active");
    }

    #[test]
    fn an_id_names_an_encounter_and_a_form() {
        let encounter = "9a0e0000-0000-4000-8000-0000000000c1";
        for id in [format!("{encounter}-SK-12"), format!("{encounter}_12")] {
            assert_eq!(parts(&id).map(|(_, form)| form), Some("12"), "{id}");
        }
        assert!(parts(encounter).is_none());
        assert!(parts(&format!("{encounter}-SK-x")).is_none());
    }
}
