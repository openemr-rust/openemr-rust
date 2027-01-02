//! The FHIR `Goal` resource (`fhir:FH7.97`–`FH7.100`, `FH7.352`), as OpenEMR's
//! `FhirGoalService` builds it from the goal lines of a care plan form.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::codes;
use openemr_db::fhir_care_plans::{self, Form};
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_allergy::{a_coding, parsed};
use crate::fhir_encounter::{Asking, coding, given, instant, may_see};
use crate::fhir_generic_write::openemr_code;
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, date_time, full_uuid, refused,
};
use crate::fhir_token::{Token, is_one, tokens};

type Lines = Vec<Map<String, Value>>;

/// The encounter's uuid and the form's number in a goal's id (`FH7.97`).
pub(crate) fn parts(id: &str) -> Option<(Uuid, &str)> {
    let (encounter, form) = id.split_once('_').or_else(|| id.split_once("-SK-"))?;
    let digits = !form.is_empty() && form.bytes().all(|b| b.is_ascii_digit());
    let encounter = full_uuid(encounter)?;
    digits.then_some((encounter, form))
}

/// The forms an `_id` parameter names, commas between them.
pub(crate) fn named(ids: &str) -> Vec<Form> {
    ids.split(',')
        .filter_map(parts)
        .map(|(encounter, form)| (encounter, form.to_owned()))
        .collect()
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
    let mut coded = Vec::with_capacity(lines.len());
    for line in lines {
        coded.push(line_code(conn, line).await?);
    }
    Ok(aimed(lines, coded))
}

/// [`aims`] of the lines, each with its code: a code is described once, and a
/// line is a target's detail only when it has a description of its own.
fn aimed(lines: &Lines, coded: Vec<Option<Value>>) -> (Value, Vec<Value>) {
    let end = lines.first().and_then(|line| given(line, "date_end"));
    let (mut codings, mut targets): (Vec<Value>, Vec<Value>) = (Vec::new(), Vec::new());
    for (line, code) in lines.iter().zip(coded) {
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
    (description, targets)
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

/// What a goal is searched by beyond the shared parameters.
#[derive(Default)]
struct Wanted {
    /// Each `description` given, the stored codes it names (`FH7.326`).
    codes: Vec<Vec<String>>,
    /// Each `lifecycle-status` given (`FH7.352`).
    statuses: Vec<Vec<Token>>,
}

impl Wanted {
    /// Whether a goal of `first`, its first line, has the status asked.
    fn status(&self, first: &Map<String, Value>) -> bool {
        let sent = lifecycle(given(first, "plan_status").unwrap_or_default());
        let system = "http://hl7.org/fhir/goal-status";
        self.statuses
            .iter()
            .all(|asked| is_one(Some(system), sent, asked))
    }
}

/// The search of `pairs`: the shared parameters, with `target-date` among
/// its periods, and what else is wanted.
fn goal_search(pairs: &[(String, String)]) -> Result<(ByPatient, Wanted), Refused> {
    let (mut rest, mut targets, mut want) = (Vec::new(), Vec::new(), Wanted::default());
    for (key, value) in pairs {
        match key.as_str() {
            "lifecycle-status" => {
                let asked = tokens(&value.split(',').collect::<Vec<_>>());
                if !asked.is_empty() {
                    want.statuses.push(asked);
                }
            }
            // A date: the time of day is not compared, and a day's period
            // read as a date-time's is the same (`FhirGoalService`).
            "target-date" => {
                let days: Vec<&str> = value
                    .split(',')
                    .map(|v| v.split_once('T').map_or(v, |(day, _)| day))
                    .collect();
                targets.extend(date_time("target-date", &days.join(","))?);
            }
            "description" => {
                let wanted: Vec<String> = value
                    .split(',')
                    .filter(|v| !v.is_empty())
                    .map(|v| {
                        v.split_once('|')
                            .map_or_else(
                                || v.to_owned(),
                                |(system, code)| openemr_code(system, &json!(code)),
                            )
                            .to_lowercase()
                    })
                    .collect();
                if !wanted.is_empty() {
                    want.codes.push(wanted);
                }
            }
            _ if ["lifecycle-status:", "target-date:", "description:"]
                .iter()
                .any(|name| key.starts_with(name)) =>
            {
                return Err(Refused::NotBuilt);
            }
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    let mut search = by_patient_changed(&rest)?;
    search.dated = targets;
    Ok((search, want))
}

/// The goals of `search`, of the forms in every set of `forms`, that
/// `asking` may see.
async fn found(
    conn: &mut PgConnection,
    (mut search, want): (ByPatient, &Wanted),
    forms: &[Vec<Form>],
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [Table::PatientData, Table::FormEncounter, Table::Users] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.patients.push(vec![patient]);
    }
    // A parameter OpenEMR does not know finds nothing.
    if !search.ids.is_empty() {
        return Ok(Vec::new());
    }
    let lines = fhir_care_plans::lines(conn, "goal", forms, &search.patients).await?;
    // OpenEMR compares each line's date, before the lines make a goal.
    let lines = search.changed(conn, lines, "date").await?;
    let mut lines = search.dated(conn, lines, "date_end").await?;
    lines.retain(|line| {
        let code = given(line, "code").map(str::to_lowercase);
        want.codes
            .iter()
            .all(|any| code.as_ref().is_some_and(|c| any.contains(c)))
    });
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
        // The status sent is the first line's (`resource`).
        if form.first().is_some_and(|first| want.status(first)) {
            goals.push(form.to_vec());
        }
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
    let forms = [parts(id)
        .map(|(e, form)| (e, form.to_owned()))
        .into_iter()
        .collect()];
    let resources = found(
        conn,
        (ByPatient::default(), &Wanted::default()),
        &forms,
        asking,
    )
    .await?;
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
    let forms: Vec<Vec<Form>> = pairs
        .iter()
        .filter(|(key, value)| key == "_id" && !value.is_empty())
        .map(|(_, value)| named(value))
        .collect();
    pairs.retain(|(key, _)| key != "_id");
    let (search, want) = match goal_search(&pairs) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, (search, &want), &forms, asking).await?;
    bundle(conn, site, "Goal", resources).await
}

#[cfg(test)]
mod tests {
    use super::{Refused, aimed};
    use super::{achievement, data_missing, goal_search, lifecycle, named, parts, said, social};
    use serde_json::json;

    #[test]
    fn a_target_is_a_day_and_a_description_a_stored_code() {
        let pairs = |key: &str, value: &str| [(key.to_owned(), value.to_owned())];
        let (search, want) =
            goal_search(&pairs("description", "http://snomed.info/sct|1,LOINC:2")).expect("built");
        assert_eq!(
            want.codes,
            [vec!["snomed-ct:1".to_owned(), "loinc:2".to_owned()]],
            "FH7.326"
        );
        assert_eq!(search.dated.len(), 0);
        let (timed, _) = goal_search(&pairs("target-date", "ge2026-01-01T05:00:00")).expect("day");
        let (day, _) = goal_search(&pairs("target-date", "ge2026-01-01")).expect("day");
        assert_eq!(timed.dated, day.dated);
        let (_, asked) =
            goal_search(&pairs("lifecycle-status", "completed,cancelled")).expect("built");
        let line = |stored| serde_json::from_value(json!({ "plan_status": stored })).expect("line");
        assert!(asked.status(&line("Completed")) && asked.status(&line("revoked")));
        assert!(!asked.status(&line("active")), "FH7.352");
        assert!(goal_search(&pairs("target-date", "nope")).is_err());
    }

    #[test]
    fn a_revoked_goal_is_not_active() {
        assert_eq!(lifecycle("revoked"), "cancelled");
        assert_eq!(lifecycle("draft"), "proposed");
        assert_eq!(lifecycle(""), "active");
    }

    #[test]
    fn a_stored_status_gives_the_lifecycle_and_the_achievement() {
        for (stored, status, achieved) in [
            ("completed", "completed", Some("achieved")),
            (" Active ", "active", Some("in-progress")),
            ("on-hold", "on-hold", Some("sustaining")),
            ("canceled", "cancelled", Some("not-achieved")),
            ("cancelled", "cancelled", Some("not-achieved")),
            ("entered-in-error", "entered-in-error", None),
            ("", "active", None),
        ] {
            assert_eq!(lifecycle(stored), status, "{stored}");
            let said = achievement(stored);
            let code = said.as_ref().and_then(|a| a["coding"][0]["code"].as_str());
            assert_eq!(code, achieved, "{stored}");
        }
    }

    #[test]
    fn a_line_of_social_needs_makes_the_goal_one() {
        let lines = |member: &str, text: &str| {
            vec![serde_json::from_value(json!({ member: text })).expect("line")]
        };
        for (member, text) in [
            ("description", "Find Housing"),
            ("codetext", "food bank"),
            ("code", "SDOH:1"),
            ("code", "LOINC:96777-8"),
        ] {
            assert!(social(&lines(member, text)), "{text}");
        }
        assert!(!social(&lines("description", "Walk daily")));
        assert!(!social(&lines("code", "SNOMED-CT:1")));
    }

    #[test]
    fn a_code_is_described_once_and_only_a_description_is_a_detail() {
        let lines: Vec<_> = [
            json!({ "description": "Walk", "date": "2026-01-02 00:00:00" }),
            json!({ "codetext": "Sleep" }),
            json!({ "description": "  " }),
        ]
        .into_iter()
        .map(|line| serde_json::from_value(line).expect("line"))
        .collect();
        let code = |code: &str| Some(json!({ "code": code }));
        let (description, targets) = aimed(&lines, vec![code("1"), code("1"), code("2")]);
        assert_eq!(
            description["coding"],
            json!([{ "code": "1" }, { "code": "2" }])
        );
        assert_eq!(description["text"], "Walk\nSleep");
        assert_eq!(targets[0]["dueDate"], "2026-01-02");
        assert_eq!(targets[0]["detailString"], "Walk");
        assert_eq!(targets[0]["measure"]["coding"][0]["code"], "1");
        assert_eq!(targets[1], json!({}), "its code text is no detail");
        assert_eq!(targets[2], json!({}), "nor are blanks");
        for name in ["lifecycle-status:not", "target-date:x", "description:exact"] {
            let pairs = [(name.to_owned(), "x".to_owned())];
            assert!(
                matches!(goal_search(&pairs), Err(Refused::NotBuilt)),
                "{name}"
            );
        }
        // Any other parameter is the patient search's to read.
        assert!(goal_search(&[("_count".to_owned(), "2".to_owned())]).is_ok());
    }

    #[test]
    fn a_line_is_said_by_its_description_then_its_code_text() {
        let line = |value| serde_json::from_value(value).expect("line");
        assert_eq!(
            said(&line(json!({ "description": "a`b", "codetext": "c" }))),
            "a'b"
        );
        assert_eq!(said(&line(json!({ "codetext": "c" }))), "c");
        assert_eq!(data_missing()["extension"][0]["valueCode"], "unknown");
    }

    #[test]
    fn an_id_names_an_encounter_and_a_form() {
        let encounter = "9a0e0000-0000-4000-8000-0000000000c1";
        for id in [format!("{encounter}-SK-12"), format!("{encounter}_12")] {
            assert_eq!(parts(&id).map(|(_, form)| form), Some("12"), "{id}");
        }
        assert!(parts(encounter).is_none());
        assert!(parts(&format!("{encounter}-SK-x")).is_none());
        let several = named(&format!("{encounter}-SK-12,nope,{encounter}_13"));
        let forms: Vec<&str> = several.iter().map(|(_, form)| form.as_str()).collect();
        assert_eq!(forms, ["12", "13"]);
    }
}
