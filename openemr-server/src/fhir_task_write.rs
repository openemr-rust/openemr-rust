//! `POST /fhir/Task` and `PUT /fhir/Task/:uuid` (`spec/fhir` `FH7.301`–`FH7.306`):
//! `FhirTaskRestController` and `FhirGenericRestController` (8.6.0),
//! `FhirTaskWriteRules` (`src/Services/FHIR/FhirTaskWriteRules.php`),
//! `FhirTaskService` and `TaskService` (`src/Services/TaskService.php`):
//! a `task` row, its inputs and outputs, and its version.

use axum::body::to_bytes;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};
use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

use crate::fhir_encounter::Asking;
use crate::fhir_generic_write::{
    checked, codings, db_date, fhir_address, member, reference_uuid, stored, string, uuid_text,
};
use crate::fhir_patient_write::invalid;
use crate::fhir_write::outcome;
use crate::{
    fhir_document, fhir_observation, fhir_organization, fhir_procedure, fhir_questionnaire,
    fhir_questionnaire_response, fhir_related_person, fhir_role, fhir_service_request, fhir_task,
    referral_task,
};

/// The members `FHIRTask` has, with those of `FHIRDomainResource` and
/// `FHIRResource` (`FH7.301`).
const MEMBERS: [&str; 39] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "instantiatesCanonical",
    "instantiatesUri",
    "basedOn",
    "groupIdentifier",
    "partOf",
    "status",
    "statusReason",
    "businessStatus",
    "intent",
    "priority",
    "code",
    "description",
    "focus",
    "for",
    "encounter",
    "executionPeriod",
    "authoredOn",
    "lastModified",
    "requester",
    "performerType",
    "owner",
    "location",
    "reasonCode",
    "reasonReference",
    "insurance",
    "note",
    "relevantHistory",
    "restriction",
    "input",
    "output",
];

/// The members whose constructor takes only a list (`FH7.301`).
const LISTS: [&str; 12] = [
    "identifier",
    "basedOn",
    "partOf",
    "performerType",
    "insurance",
    "note",
    "relevantHistory",
    "input",
    "output",
    "contained",
    "extension",
    "modifierExtension",
];

const STATUSES: [&str; 12] = [
    "draft",
    "requested",
    "received",
    "accepted",
    "rejected",
    "ready",
    "cancelled",
    "in-progress",
    "on-hold",
    "failed",
    "completed",
    "entered-in-error",
];
const FINAL: [&str; 5] = [
    "rejected",
    "cancelled",
    "failed",
    "completed",
    "entered-in-error",
];
const INTENTS: [&str; 9] = [
    "unknown",
    "proposal",
    "plan",
    "order",
    "original-order",
    "reflex-order",
    "filler-order",
    "instance-order",
    "option",
];
const PRIORITIES: [&str; 4] = ["routine", "urgent", "asap", "stat"];
const CODES: [(&str, &[&str]); 3] = [
    (
        "http://hl7.org/fhir/CodeSystem/task-code",
        &[
            "approve", "fulfill", "abort", "replace", "change", "suspend", "resume",
        ],
    ),
    (
        "http://hl7.org/fhir/uv/sdc/CodeSystem/temp",
        &["complete-questionnaire"],
    ),
    (
        "http://hl7.org/fhir/us/sdoh-clinicalcare/CodeSystem/SDOHCC-CodeSystemTemporaryCodes",
        &["make-contact", "review-material", "general-information"],
    ),
];
const FOCUS: [&str; 2] = ["ServiceRequest", "Questionnaire"];
const OWNERS: [&str; 5] = [
    "Organization",
    "Practitioner",
    "PractitionerRole",
    "Patient",
    "RelatedPerson",
];
const REQUESTERS: [&str; 4] = [
    "Practitioner",
    "PractitionerRole",
    "Organization",
    "Patient",
];
const INPUT_TYPES: [&str; 5] = [
    "Questionnaire",
    "DocumentReference",
    "Organization",
    "Practitioner",
    "PractitionerRole",
];
const INPUT_VALUES: [&str; 6] = [
    "valueReference",
    "valueCanonical",
    "valueUrl",
    "valueString",
    "valueMarkdown",
    "valueCodeableConcept",
];
const OUTPUT_TYPES: [&str; 4] = [
    "QuestionnaireResponse",
    "Observation",
    "Procedure",
    "DocumentReference",
];
const OUTPUT_VALUES: [&str; 4] = [
    "valueReference",
    "valueString",
    "valueMarkdown",
    "valueCodeableConcept",
];
const MAX_PARAMETERS: usize = 50;
const MAX_TEXT: usize = 10_000;
const MAX_SYSTEM: usize = 255;
const MAX_CODE: usize = 63;
/// The kinds a reference is looked for among the patient's records.
const RECORD_TYPES: [&str; 6] = [
    "ServiceRequest",
    "RelatedPerson",
    "QuestionnaireResponse",
    "Observation",
    "Procedure",
    "DocumentReference",
];
/// The kinds a reference is looked for on the server.
const SERVER_TYPES: [&str; 4] = [
    "Questionnaire",
    "Organization",
    "Practitioner",
    "PractitionerRole",
];

/// The task's columns, in `TaskService::columns`' order.
const COLUMNS: [&str; 16] = [
    "status",
    "status_reason",
    "business_status",
    "intent",
    "priority",
    "code",
    "code_system",
    "description",
    "focus_type",
    "focus_uuid",
    "owner_type",
    "owner_uuid",
    "requester_type",
    "requester_uuid",
    "part_of_uuid",
    "authored_on",
];

/// An input or output row, as `task_input` and `task_output` hold it.
type Row = [(&'static str, Option<String>); 11];

/// What `FhirTaskWriteRules::read` makes of a body (`FH7.302`).
struct Read {
    fields: Map<String, Value>,
    inputs: Vec<(usize, Row)>,
    outputs: Vec<(usize, Row)>,
    puuid: Option<String>,
    errors: Map<String, Value>,
}

/// Text that is not blank.
fn filled(value: Option<&str>) -> Option<&str> {
    value.filter(|v| !v.trim().is_empty())
}

/// `mb_strlen`.
fn chars(text: &str) -> usize {
    text.chars().count()
}

/// `FhirTaskWriteRules::reference`: a local reference of one of `kinds`
/// with a uuid.
fn reference(value: Option<&Value>, kinds: &[&str], fhir: &str) -> Option<(String, String)> {
    let literal = string(value, "reference")?;
    kinds.iter().find_map(|kind| {
        reference_uuid(literal, kind, fhir)
            .filter(|u| uuid_text(u))
            .map(|uuid| ((*kind).to_owned(), uuid))
    })
}

/// The first coding's member `key`, filled.
fn first<'a>(concept: Option<&'a Value>, key: &str) -> Option<&'a str> {
    filled(codings(concept).first().and_then(|c| string(Some(c), key)))
}

/// `conceptText`: the text, else the first display, else the first code.
fn concept_text(concept: Option<&Value>) -> Option<String> {
    filled(string(concept, "text"))
        .or_else(|| first(concept, "display"))
        .or_else(|| first(concept, "code"))
        .map(str::to_owned)
}

/// `fits`.
fn fits(system: &str, code: &str) -> bool {
    chars(system) <= MAX_SYSTEM && chars(code) <= MAX_CODE
}

/// `FhirTaskWriteRules::parameter` (`FH7.302`): the row, or what is wrong.
fn parameter(entry: &Value, values: &[&str], kinds: &[&str], fhir: &str) -> Result<Row, String> {
    if !entry.is_object() {
        return Err("must be an object with a type and a value".to_owned());
    }
    let kind = member(Some(entry), "type");
    let text = filled(string(kind, "text"));
    let system = first(kind, "system").unwrap_or_default();
    let code = first(kind, "code").unwrap_or_default();
    let display = first(kind, "display").unwrap_or_default();
    let count = codings(kind).len();
    if count > 1 {
        return Err("type takes one coding: a row keeps one system and code".to_owned());
    }
    if count > 0 && (system.is_empty() || code.is_empty()) {
        return Err("type.coding needs a system and a code".to_owned());
    }
    if text.is_none() && system.is_empty() {
        return Err("needs a type: a coding with a system and a code, or text".to_owned());
    }
    if text.is_some_and(|t| chars(t) > MAX_SYSTEM)
        || chars(display) > MAX_SYSTEM
        || (!system.is_empty() && !code.is_empty() && !fits(system, code))
    {
        return Err(format!(
            "type is too long: its text, coding system and display take at most {MAX_SYSTEM} characters, its code {MAX_CODE}"
        ));
    }
    let given: Vec<&String> = entry.as_object().map_or_else(Vec::new, |o| {
        o.keys().filter(|k| k.starts_with("value")).collect()
    });
    if given.len() != 1 {
        return Err(format!("needs one value, one of {}", values.join(", ")));
    }
    let element = given[0].as_str();
    if !values.contains(&element) {
        return Err(format!(
            "can't be a {element}; it takes {}",
            values.join(", ")
        ));
    }
    let coded = !system.is_empty() && !code.is_empty();
    let mut row: Row = [
        ("type_system", coded.then(|| system.to_owned())),
        ("type_code", coded.then(|| code.to_owned())),
        (
            "type_display",
            (coded && !display.is_empty()).then(|| display.to_owned()),
        ),
        ("type_text", text.map(str::to_owned)),
        ("value_element", Some(element.to_owned())),
        ("value_type", None),
        ("value_uuid", None),
        ("value_system", None),
        ("value_code", None),
        ("value_display", None),
        ("value_text", None),
    ];
    let value = &entry[element];
    match element {
        "valueReference" => {
            let Some((kind, uuid)) = reference(Some(value), kinds, fhir) else {
                return Err(format!(
                    "must reference one of {} on this server ({{type}}/{{uuid}})",
                    kinds.join(", ")
                ));
            };
            let shown = filled(string(Some(value), "display"));
            if shown.is_some_and(|d| chars(d) > MAX_SYSTEM) {
                return Err(format!(
                    "valueReference.display is longer than {MAX_SYSTEM} characters"
                ));
            }
            row[5].1 = Some(kind);
            row[6].1 = Some(uuid);
            row[9].1 = shown.map(str::to_owned);
        }
        "valueCodeableConcept" => concept_row(value, &mut row)?,
        _ => {
            let Some(text) = value.as_str().filter(|t| !t.trim().is_empty()) else {
                return Err(format!("{element} must be a string with something in it"));
            };
            if chars(text) > MAX_TEXT {
                return Err(format!("{element} is longer than {MAX_TEXT} characters"));
            }
            if element == "valueUrl" && !absolute_url(text) {
                return Err("valueUrl must be an absolute url".to_owned());
            }
            if element == "valueCanonical" && !canonical(text) {
                return Err("valueCanonical must be a url, with |version or without".to_owned());
            }
            row[10].1 = Some(text.to_owned());
        }
    }
    Ok(row)
}

/// A `valueCodeableConcept`'s columns.
fn concept_row(value: &Value, row: &mut Row) -> Result<(), String> {
    let concept = Some(value);
    let text = filled(string(concept, "text"));
    let system = first(concept, "system").unwrap_or_default();
    let code = first(concept, "code").unwrap_or_default();
    let display = first(concept, "display").unwrap_or_default();
    let count = codings(concept).len();
    if count > 1 {
        return Err(
            "valueCodeableConcept takes one coding: a row keeps one system and code".to_owned(),
        );
    }
    if count > 0 && (system.is_empty() || code.is_empty()) {
        return Err("valueCodeableConcept.coding needs a system and a code".to_owned());
    }
    if text.is_none() && system.is_empty() {
        return Err("needs a coding with a system and a code, or text".to_owned());
    }
    if (!system.is_empty() && !code.is_empty() && !fits(system, code))
        || chars(display) > MAX_SYSTEM
        || text.is_some_and(|t| chars(t) > MAX_TEXT)
    {
        return Err(format!(
            "valueCodeableConcept is too long: its coding system and display take at most {MAX_SYSTEM} characters, its code {MAX_CODE}, its text {MAX_TEXT}"
        ));
    }
    if !system.is_empty() && !code.is_empty() {
        row[7].1 = Some(system.to_owned());
        row[8].1 = Some(code.to_owned());
        row[9].1 = (!display.is_empty()).then(|| display.to_owned());
    }
    row[10].1 = text.map(str::to_owned);
    Ok(())
}

/// PHP's `filter_var(…, FILTER_VALIDATE_URL)`, closely enough: a scheme, a
/// host, and no spaces.
fn absolute_url(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once("://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !scheme.is_empty()
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        && !host.is_empty()
        && !text.chars().any(char::is_whitespace)
}

/// `^[^\s|]+(\|[^\s|]+)?$`.
fn canonical(text: &str) -> bool {
    let mut parts = text.split('|');
    let ok =
        |p: Option<&str>| p.is_some_and(|p| !p.is_empty() && !p.chars().any(char::is_whitespace));
    let (url, version, rest) = (parts.next(), parts.next(), parts.next());
    ok(url) && rest.is_none() && (version.is_none() || ok(version))
}

/// `FhirTaskWriteRules::parameters`.
fn parameters(
    body: &Value,
    element: &str,
    (values, kinds): (&[&str], &[&str]),
    fhir: &str,
    errors: &mut Map<String, Value>,
) -> Vec<(usize, Row)> {
    let list = match member(Some(body), element) {
        None | Some(Value::Null) => return Vec::new(),
        Some(Value::Array(list)) => list.iter().collect::<Vec<_>>(),
        Some(Value::Object(spread)) => spread.values().collect(),
        Some(_) => {
            errors.insert(
                element.to_owned(),
                json!(format!("Task.{element} must be a list")),
            );
            return Vec::new();
        }
    };
    if list.len() > MAX_PARAMETERS {
        errors.insert(
            element.to_owned(),
            json!(format!("Task.{element} takes at most {MAX_PARAMETERS}")),
        );
        return Vec::new();
    }
    let mut rows = Vec::new();
    for (i, entry) in list.into_iter().enumerate() {
        match parameter(entry, values, kinds, fhir) {
            Ok(row) => rows.push((i, row)),
            Err(why) => {
                errors.insert(
                    format!("{element}[{i}]"),
                    json!(format!("Task.{element}[{i}] {why}")),
                );
            }
        }
    }
    rows
}

/// The code's system and code, when it is one of [`CODES`].
fn known_code(concept: Option<&Value>) -> Option<(String, String)> {
    let coding = codings(concept).first().copied();
    let (system, code) = (string(coding, "system")?, string(coding, "code")?);
    CODES
        .iter()
        .any(|(s, codes)| *s == system && codes.contains(&code))
        .then(|| (system.to_owned(), code.to_owned()))
}

/// The status, intent, priority and code (`FH7.302`).
fn coded(body: &Value, fields: &mut Map<String, Value>, errors: &mut Map<String, Value>) {
    let mut one_of = |key: &str, allowed: &[&str], required: bool| {
        let value = member(Some(body), key);
        match value
            .and_then(Value::as_str)
            .filter(|v| allowed.contains(v))
        {
            Some(v) => {
                fields.insert(key.to_owned(), json!(v));
            }
            None if !required && value.is_none_or(Value::is_null) => {
                fields.insert(key.to_owned(), Value::Null);
            }
            None => {
                errors.insert(
                    key.to_owned(),
                    json!(format!("Task.{key} must be one of {}", allowed.join(", "))),
                );
            }
        }
    };
    one_of("status", &STATUSES, true);
    one_of("intent", &INTENTS, true);
    one_of("priority", &PRIORITIES, false);
    fields.insert("code".into(), Value::Null);
    fields.insert("code_system".into(), Value::Null);
    if let Some(concept) = member(Some(body), "code").filter(|c| !c.is_null()) {
        if codings(Some(concept)).len() > 1 {
            errors.insert(
                "code".into(),
                json!("Task.code takes one coding: the task keeps one system and code"),
            );
        } else if let Some((system, code)) = known_code(Some(concept)) {
            fields.insert("code_system".into(), json!(system));
            fields.insert("code".into(), json!(code));
        } else {
            let named: Vec<String> = CODES
                .iter()
                .map(|(s, codes)| format!("{s} ({})", codes.join(", ")))
                .collect();
            errors.insert(
                "code".into(),
                json!(format!(
                    "Task.code must be a coding from {}",
                    named.join(" or ")
                )),
            );
        }
    }
}

/// `for`, `focus`, `owner` and `requester` (`FH7.302`): the patient's uuid.
fn references(
    body: &Value,
    fhir: &str,
    fields: &mut Map<String, Value>,
    errors: &mut Map<String, Value>,
) -> Option<String> {
    let at = |key: &str| member(Some(body), key);
    let puuid = reference(at("for"), &["Patient"], fhir).map(|(_, uuid)| uuid);
    if puuid.is_none() {
        errors.insert(
            "for".into(),
            json!("Task.for must reference a Patient on this server (Patient/{uuid})"),
        );
    }
    for (element, kinds) in [
        ("focus", &FOCUS[..]),
        ("owner", &OWNERS[..]),
        ("requester", &REQUESTERS[..]),
    ] {
        fields.insert(format!("{element}_type"), Value::Null);
        fields.insert(format!("{element}_uuid"), Value::Null);
        if at(element).is_none_or(Value::is_null) {
            continue;
        }
        let Some((kind, uuid)) = reference(at(element), kinds, fhir) else {
            errors.insert(
                element.into(),
                json!(format!(
                    "Task.{element} must reference one of {} on this server ({{type}}/{{uuid}})",
                    kinds.join(", ")
                )),
            );
            continue;
        };
        fields.insert(format!("{element}_type"), json!(kind));
        fields.insert(format!("{element}_uuid"), json!(uuid));
    }
    for element in ["owner", "requester"] {
        let is_patient = fields[&format!("{element}_type")] == "Patient";
        let named = fields[&format!("{element}_uuid")]
            .as_str()
            .unwrap_or_default()
            .to_lowercase();
        if is_patient && puuid.as_ref().is_some_and(|p| p.to_lowercase() != named) {
            errors.insert(
                element.into(),
                json!(format!(
                    "A Patient {element} must be the patient the task is for"
                )),
            );
        }
    }
    puuid
}

/// `partOf` (`FH7.302`).
fn part_of(
    body: &Value,
    fhir: &str,
    fields: &mut Map<String, Value>,
    errors: &mut Map<String, Value>,
) {
    let at = |key: &str| member(Some(body), key);
    fields.insert("part_of_uuid".into(), Value::Null);
    match at("partOf") {
        None | Some(Value::Null) => {}
        Some(Value::Array(parents)) if parents.len() <= 1 => {
            if let Some(parent) = parents.first() {
                match reference(Some(parent), &["Task"], fhir) {
                    Some((_, uuid)) => {
                        fields.insert("part_of_uuid".into(), json!(uuid));
                    }
                    None => {
                        errors.insert(
                            "partOf".into(),
                            json!("Task.partOf must reference a Task on this server (Task/{uuid})"),
                        );
                    }
                }
            }
        }
        Some(_) => {
            errors.insert("partOf".into(), json!("Task.partOf takes one parent task"));
        }
    }
}

/// `FhirTaskWriteRules::read` (`FH7.302`).
async fn read_body(
    conn: &mut PgConnection,
    body: &Value,
    fhir: &str,
) -> Result<Read, openemr_db::Error> {
    let at = |key: &str| member(Some(body), key);
    let (mut fields, mut errors) = (Map::new(), Map::new());
    coded(body, &mut fields, &mut errors);
    let description = at("description")
        .and_then(Value::as_str)
        .filter(|d| !d.trim().is_empty());
    fields.insert("description".into(), json!(description));
    for (element, column) in [
        ("statusReason", "status_reason"),
        ("businessStatus", "business_status"),
    ] {
        let text = concept_text(at(element));
        if text.as_deref().is_some_and(|t| chars(t) > MAX_SYSTEM) {
            errors.insert(
                element.into(),
                json!(format!(
                    "Task.{element} is longer than {MAX_SYSTEM} characters"
                )),
            );
        }
        fields.insert(column.into(), json!(text));
    }
    if description.is_some_and(|d| chars(d) > MAX_TEXT) {
        errors.insert(
            "description".into(),
            json!(format!(
                "Task.description is longer than {MAX_TEXT} characters"
            )),
        );
    }
    let puuid = references(body, fhir, &mut fields, &mut errors);
    part_of(body, fhir, &mut fields, &mut errors);
    match db_date(at("authoredOn"), "Task.authoredOn") {
        Ok(Some(day)) => {
            fields.insert("authored_on".into(), json!(stored(conn, day, true).await?));
        }
        Ok(None) => {
            fields.insert("authored_on".into(), Value::Null);
        }
        Err(_) => {
            fields.insert("authored_on".into(), Value::Null);
            errors.insert("authoredOn".into(), json!("Task.authoredOn must be a FHIR dateTime with a time zone, such as 2026-10-18T09:30:00-05:00"));
        }
    }
    let inputs = parameters(
        body,
        "input",
        (&INPUT_VALUES, &INPUT_TYPES),
        fhir,
        &mut errors,
    );
    let outputs = parameters(
        body,
        "output",
        (&OUTPUT_VALUES, &OUTPUT_TYPES),
        fhir,
        &mut errors,
    );
    Ok(Read {
        fields,
        inputs,
        outputs,
        puuid,
        errors,
    })
}

/// `TaskService::getForWrite`: a task's id, patient, status, version, and
/// what makes it a referral's own.
struct Stored {
    id: i64,
    patient: Option<i64>,
    status: String,
    version: i32,
    own: referral_task::Stored,
}

/// A `task` row as [`stored_task`] selects it.
type StoredRow = (
    i64,
    Option<i64>,
    Option<String>,
    Option<Uuid>,
    Option<i32>,
    Option<String>,
    Option<String>,
    Option<Uuid>,
    Option<String>,
    Option<Uuid>,
);

async fn stored_task(
    conn: &mut PgConnection,
    uuid: &str,
) -> Result<Option<Stored>, openemr_db::Error> {
    if !uuid_text(uuid) {
        return Ok(None);
    }
    let row: Option<StoredRow> = sqlx::query_as(
        "SELECT id, patient_id, status, part_of_uuid, version, code, focus_type, focus_uuid, owner_type, owner_uuid FROM task WHERE uuid = $1::uuid",
    )
    .bind(uuid)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.map(
        |(id, patient, status, part_of, version, code, focus_type, focus, owner_type, owner)| {
            Stored {
                id,
                patient,
                status: status.unwrap_or_default(),
                version: version.unwrap_or(1),
                own: referral_task::Stored {
                    code: code.filter(|c| !c.is_empty()),
                    part_of,
                    focus: (focus_type.filter(|t| !t.is_empty()), focus),
                    owner: (owner_type.filter(|t| !t.is_empty()), owner),
                },
            }
        },
    ))
}

/// `parentProblem` (`FH7.303`).
async fn parent_problem(
    conn: &mut PgConnection,
    parent: Option<&str>,
    patient: i64,
    own: Option<&str>,
) -> Result<Option<String>, openemr_db::Error> {
    let Some(parent) = parent else {
        return Ok(None);
    };
    if own.is_some_and(|own| own.eq_ignore_ascii_case(parent)) {
        return Ok(Some("A task can't be part of itself".to_owned()));
    }
    let Some(found) = stored_task(conn, parent).await? else {
        return Ok(Some(format!("Task.partOf names no task: {parent}")));
    };
    if found.patient != Some(patient) {
        return Ok(Some(
            "Task.partOf must name a task for the same patient".to_owned(),
        ));
    }
    let Some(own) = own else {
        return Ok(None);
    };
    let mut seen = vec![parent.to_lowercase()];
    let mut next = found.own.part_of;
    for _ in 0..100 {
        let Some(uuid) = next else { break };
        let text = uuid.to_string();
        if text.eq_ignore_ascii_case(own) {
            return Ok(Some(format!(
                "Task.partOf would make a loop: {parent} is already part of this task"
            )));
        }
        if seen.contains(&text) {
            break;
        }
        seen.push(text.clone());
        next = stored_task(conn, &text).await?.and_then(|t| t.own.part_of);
    }
    Ok(None)
}

/// Whether the record `uuid` of `kind` is found, for the patient `puuid`
/// when it is a patient's record (`inRecord`, `isUser`).
async fn found(
    conn: &mut PgConnection,
    user: &str,
    (kind, uuid): (&str, &str),
    puuid: &str,
) -> Result<bool, openemr_db::Error> {
    if kind == "Practitioner" {
        return Ok(uuid_text(uuid)
            && sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT 1 FROM users WHERE uuid = $1::uuid AND coalesce(abook_type, '') COLLATE openemr_ci <> 'external_org')",
            )
            .bind(uuid)
            .fetch_one(&mut *conn)
            .await?);
    }
    let patient = Uuid::try_parse(puuid).map_or(Asking::Staff(user), Asking::Patient);
    let staff = Asking::Staff(user);
    let answer = match kind {
        "ServiceRequest" => fhir_service_request::one(conn, uuid, patient, None).await?,
        "RelatedPerson" => fhir_related_person::one(conn, uuid, patient).await?,
        "QuestionnaireResponse" => fhir_questionnaire_response::one(conn, uuid, patient).await?,
        "Observation" => fhir_observation::one(conn, uuid, patient, None).await?,
        "Procedure" => fhir_procedure::one(conn, uuid, patient).await?,
        "DocumentReference" => fhir_document::one(conn, uuid, patient).await?,
        "Questionnaire" => fhir_questionnaire::one(conn, uuid, staff).await?,
        "Organization" => fhir_organization::one(conn, uuid).await?,
        "PractitionerRole" => fhir_role::one(conn, uuid, staff).await?,
        _ => return Ok(true),
    };
    Ok(answer.status() == StatusCode::OK)
}

/// `recordProblems` (`FH7.303`): each reference that names nothing.
async fn record_problems(
    conn: &mut PgConnection,
    user: &str,
    read: &Read,
    puuid: &str,
) -> Result<Map<String, Value>, openemr_db::Error> {
    let looked = |kind: &str| RECORD_TYPES.contains(&kind) || SERVER_TYPES.contains(&kind);
    let mut references: Vec<(String, String, String)> = Vec::new();
    for element in ["focus", "owner", "requester"] {
        if let Some(kind) = read.fields[&format!("{element}_type")]
            .as_str()
            .filter(|k| looked(k))
        {
            let uuid = read.fields[&format!("{element}_uuid")]
                .as_str()
                .unwrap_or_default();
            references.push((element.to_owned(), kind.to_owned(), uuid.to_owned()));
        }
    }
    for (element, rows) in [("input", &read.inputs), ("output", &read.outputs)] {
        for (i, row) in rows {
            if let (Some(kind), Some(uuid)) = (&row[5].1, &row[6].1)
                && looked(kind)
            {
                references.push((format!("{element}[{i}]"), kind.clone(), uuid.clone()));
            }
        }
    }
    let mut problems = Map::new();
    for (element, kind, uuid) in references {
        if !found(conn, user, (&kind, &uuid), puuid).await? {
            let place = if SERVER_TYPES.contains(&kind.as_str()) {
                "on this server"
            } else {
                "for this task's patient"
            };
            problems.insert(
                element.clone(),
                json!(format!("Task.{element} names no {kind} {place}: {uuid}")),
            );
        }
    }
    Ok(problems)
}

/// Union, as PHP's `+=`: `more`'s keys `errors` lacks.
fn add(errors: &mut Map<String, Value>, more: Map<String, Value>) {
    for (key, value) in more {
        errors.entry(key).or_insert(value);
    }
}

/// The task's columns that `fields` holds, as text.
fn columns(fields: &Map<String, Value>, skip: &[&str]) -> Vec<(&'static str, Option<String>)> {
    COLUMNS
        .iter()
        .filter(|c| !skip.contains(c) && fields.contains_key(**c))
        .map(|c| (*c, fields[*c].as_str().map(str::to_owned)))
        .collect()
}

/// The SQL expression of a column's `$n`.
fn cast(column: &str, n: usize) -> String {
    if column.ends_with("_uuid") {
        format!("${n}::uuid")
    } else if column == "authored_on" {
        format!("${n}::timestamp")
    } else {
        format!("${n}")
    }
}

/// Store the task's inputs and outputs (`insertParameters`).
async fn store_rows(
    conn: &mut PgConnection,
    task: i64,
    read: &Read,
) -> Result<(), openemr_db::Error> {
    for (table, rows) in [("task_input", &read.inputs), ("task_output", &read.outputs)] {
        for (seq, row) in rows {
            let names: Vec<&str> = row.iter().map(|(c, _)| *c).collect();
            let places: Vec<String> = names
                .iter()
                .enumerate()
                .map(|(i, c)| cast(c, i + 3))
                .collect();
            // Safe: the table and columns are constants; values are bound.
            let mut query = sqlx::query(sqlx::AssertSqlSafe(format!(
                "INSERT INTO {table} (task_id, seq, {}) VALUES ($1, $2, {})",
                names.join(", "),
                places.join(", ")
            )))
            .bind(task)
            .bind(i32::try_from(*seq).unwrap_or_default());
            for (_, value) in row {
                query = query.bind(value.clone());
            }
            query.execute(&mut *conn).await?;
        }
    }
    Ok(())
}

/// The caller's user id (`authUserID`).
async fn user_id(conn: &mut PgConnection, user: &str) -> Result<Option<i64>, openemr_db::Error> {
    Ok(
        sqlx::query_scalar("SELECT id::bigint FROM users WHERE username = $1 ORDER BY id LIMIT 1")
            .bind(user)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// The task as `GET /fhir/Task/:uuid` reads it, with `status` and its
/// version as an `ETag` (`withETag`, `FH7.306`).
async fn answered(
    conn: &mut PgConnection,
    user: &str,
    uuid: &str,
    status: StatusCode,
) -> Result<Response, openemr_db::Error> {
    let read = fhir_task::one(conn, uuid, Asking::Staff(user), None).await?;
    if read.status() != StatusCode::OK {
        return Ok(read);
    }
    let (mut parts, body) = read.into_parts();
    let bytes = to_bytes(body, usize::MAX).await.unwrap_or_default();
    let version = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|v| v["meta"]["versionId"].as_str().map(str::to_owned));
    parts.status = status;
    if let Some(version) = version.and_then(|v| HeaderValue::from_str(&format!("W/\"{v}\"")).ok()) {
        parts.headers.insert("etag", version);
    }
    Ok(Response::from_parts(parts, axum::body::Body::from(bytes)))
}

/// The body checked and read.
async fn read(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Result<Read, Response>, openemr_db::Error> {
    if let Err(refused) = checked(body, ("Task", &MEMBERS, &LISTS)) {
        return Ok(Err(refused));
    }
    let fhir = fhir_address(conn).await?;
    Ok(Ok(
        read_body(conn, &Value::Object(body.clone()), &fhir).await?
    ))
}

/// The patient `puuid` names.
async fn pid_of(conn: &mut PgConnection, puuid: &str) -> Result<Option<i64>, openemr_db::Error> {
    Ok(
        sqlx::query_scalar("SELECT pid::bigint FROM patient_data WHERE uuid = $1::uuid")
            .bind(puuid)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// `POST /fhir/Task` (`FH7.304`), by the user `user`: `201` with the task.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    user: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let mut task = match read(conn, body).await? {
        Ok(task) => task,
        Err(refused) => return Ok(refused),
    };
    let mut errors = std::mem::take(&mut task.errors);
    let pid = match &task.puuid {
        Some(puuid) => pid_of(conn, puuid).await?,
        None => None,
    };
    if let (Some(puuid), None) = (&task.puuid, pid) {
        errors.insert(
            "for".into(),
            json!(format!("Patient reference could not be resolved: {puuid}")),
        );
    }
    if let Some(pid) = pid {
        let parent = task.fields["part_of_uuid"].as_str().map(str::to_owned);
        if let Some(problem) = parent_problem(conn, parent.as_deref(), pid, None).await? {
            errors.insert("partOf".into(), json!(problem));
        }
        let puuid = task.puuid.clone().unwrap_or_default();
        let problems = record_problems(conn, user, &task, &puuid).await?;
        add(&mut errors, problems);
    }
    let (Some(pid), true) = (pid, errors.is_empty()) else {
        return Ok(invalid(&Value::Object(errors)));
    };
    if task.fields["authored_on"].is_null() {
        let now: String =
            sqlx::query_scalar("SELECT to_char(LOCALTIMESTAMP(0), 'YYYY-MM-DD HH24:MI:SS')")
                .fetch_one(&mut *conn)
                .await?;
        task.fields.insert("authored_on".into(), json!(now));
    }
    let by = user_id(conn, user).await?;
    let uuid = openemr_db::password::comb_uuid();
    let values = columns(&task.fields, &[]);
    let names: Vec<&str> = values.iter().map(|(c, _)| *c).collect();
    let places: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(i, c)| cast(c, i + 4))
        .collect();
    let mut tx = conn.begin().await?;
    // Safe: the columns are constants; values are bound.
    let mut query = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO task (uuid, patient_id, created_by, updated_by, version, {}) \
         VALUES ($1, $2, $3, $3, 1, {}) RETURNING id",
        names.join(", "),
        places.join(", ")
    )))
    .bind(uuid)
    .bind(pid)
    .bind(by);
    for (_, value) in &values {
        query = query.bind(value.clone());
    }
    let id = query.fetch_one(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created) \
         VALUES ($1, 'task', 'id', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
    )
    .bind(uuid)
    .execute(&mut *tx)
    .await?;
    store_rows(&mut tx, id, &task).await?;
    tx.commit().await?;
    answered(conn, user, &uuid.to_string(), StatusCode::CREATED).await
}

/// `FhirTaskRestController::ifMatchVersion`: the version an `If-Match`
/// names, `None` for none, or `Err` for one that is not a version.
fn if_match(headers: &HeaderMap) -> Result<Option<i32>, ()> {
    let Some(header) = headers.get("if-match").and_then(|h| h.to_str().ok()) else {
        return Ok(None);
    };
    let header = header.trim();
    if header.is_empty() || header == "*" {
        return Ok(None);
    }
    let quoted = header.strip_prefix("W/").unwrap_or(header);
    quoted
        .strip_prefix('"')
        .and_then(|q| q.strip_suffix('"'))
        .filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|d| d.parse().ok())
        .map(Some)
        .ok_or(())
}

/// `transitionProblem` (`FH7.305`).
fn transition_problem(from: &str, to: &str) -> Option<String> {
    if from == to
        || !FINAL.contains(&from)
        || (to == "entered-in-error" && from != "entered-in-error")
    {
        return None;
    }
    let tail = if from == "entered-in-error" {
        ""
    } else {
        "; only entered-in-error can correct it"
    };
    Some(format!("A task that is {from} can't become {to}{tail}"))
}

/// The `412` for a version that changed.
fn conflict() -> Response {
    outcome(
        StatusCode::PRECONDITION_FAILED,
        "error",
        "conflict",
        "The task changed since it was read: read it again, then update it with If-Match set to its new version",
    )
}

/// The update's refusals after the task is found (`FH7.305`).
async fn update_problems(
    conn: &mut PgConnection,
    user: &str,
    (id, stored): (&str, &Stored),
    task: &Read,
) -> Result<Map<String, Value>, openemr_db::Error> {
    let mut errors = task.errors.clone();
    errors.remove("authoredOn");
    if let Some(puuid) = &task.puuid {
        match pid_of(conn, puuid).await? {
            None => {
                errors.insert(
                    "for".into(),
                    json!(format!("Patient reference could not be resolved: {puuid}")),
                );
            }
            Some(pid) if Some(pid) != stored.patient => {
                errors.insert(
                    "for".into(),
                    json!("Task.for can't change: it must name the task's patient"),
                );
            }
            Some(_) => {
                let problems = record_problems(conn, user, task, puuid).await?;
                add(&mut errors, problems);
            }
        }
    }
    if let Some(to) = task.fields.get("status").and_then(Value::as_str)
        && let Some(problem) = transition_problem(&stored.status, to)
    {
        errors.insert("status".into(), json!(problem));
    }
    if let Some(patient) = stored.patient {
        let parent = task.fields["part_of_uuid"].as_str().map(str::to_owned);
        if let Some(problem) = parent_problem(conn, parent.as_deref(), patient, Some(id)).await? {
            errors.insert("partOf".into(), json!(problem));
        }
    }
    let locked = referral_task::problems(conn, &stored.own, &task.fields).await?;
    add(&mut errors, locked);
    Ok(errors)
}

/// `PUT /fhir/Task/:uuid` (`FH7.305`, `FH7.306`), by the user `user`; a
/// client limited to the address book entry `entry` has its own tasks alone
/// (`FH7.345`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn update(
    conn: &mut PgConnection,
    (user, entry): (&str, Option<Uuid>),
    id: &str,
    headers: &HeaderMap,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let Ok(expected) = if_match(headers) else {
        return Ok(outcome(
            StatusCode::BAD_REQUEST,
            "error",
            "invalid",
            "If-Match must be a version as W/\"{versionId}\"",
        ));
    };
    match body.get("id") {
        None | Some(Value::Null) => {}
        Some(Value::String(same)) if same == id => {}
        Some(_) => {
            let text = "id in URL must match id in resource body";
            return Ok(outcome(StatusCode::BAD_REQUEST, "error", "invalid", text));
        }
    }
    let task = match read(conn, body).await? {
        Ok(task) => task,
        Err(refused) => return Ok(refused),
    };
    let stored = stored_task(conn, id).await?;
    // Another's task is as one that is not there.
    let Some(stored) = stored.filter(|t| entry.is_none() || t.own.owner.1 == entry) else {
        return Ok((StatusCode::NOT_FOUND, axum::Json(json!([]))).into_response());
    };
    let mut errors = update_problems(conn, user, (id, &stored), &task).await?;
    if entry.is_some() && !stored.own.keeps_owner(&task.fields) {
        errors.insert(
            "owner".into(),
            json!("Task.owner can't change: this client is limited to its own tasks"),
        );
    }
    if !errors.is_empty() {
        return Ok(invalid(&Value::Object(errors)));
    }
    let version = expected.unwrap_or(stored.version);
    if version != stored.version {
        return Ok(conflict());
    }
    let by = user_id(conn, user).await?;
    let values = columns(&task.fields, &["authored_on"]);
    let sets: Vec<String> = values
        .iter()
        .enumerate()
        .map(|(i, (c, _))| format!("{c} = {}", cast(c, i + 4)))
        .collect();
    let mut tx = conn.begin().await?;
    // Safe: the columns are constants; values are bound.
    let mut query = sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE task SET updated_by = $3, version = version + 1, last_modified = LOCALTIMESTAMP(0){}{} \
         WHERE uuid = $1::uuid AND version = $2",
        if sets.is_empty() { "" } else { ", " },
        sets.join(", ")
    )))
    .bind(id)
    .bind(version)
    .bind(by);
    for (_, value) in &values {
        query = query.bind(value.clone());
    }
    if query.execute(&mut *tx).await?.rows_affected() < 1 {
        return Ok(conflict());
    }
    for table in ["task_input", "task_output"] {
        // Safe: the table is a constant; the id is bound.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE task_id = $1"
        )))
        .bind(stored.id)
        .execute(&mut *tx)
        .await?;
    }
    store_rows(&mut tx, stored.id, &task).await?;
    tx.commit().await?;
    referral_task::changed(conn, user, &stored.status, &task.fields).await?;
    answered(conn, user, id, StatusCode::OK).await
}

#[cfg(test)]
mod tests {
    use super::{
        INPUT_TYPES, INPUT_VALUES, OUTPUT_TYPES, OUTPUT_VALUES, absolute_url, canonical, parameter,
        parameters, part_of, transition_problem,
    };
    use serde_json::{Map, Value, json};

    const FHIR: &str = "https://emr.example/apis/default/fhir";
    const UUID: &str = "9a0e0000-0000-4000-8000-0000000000aa";

    /// An input with a good type and this value.
    fn input(element: &str, value: &Value) -> Value {
        json!({ "type": { "text": "Form" }, element: value })
    }

    /// The columns that hold something.
    fn held(row: &super::Row) -> Vec<(&'static str, String)> {
        row.iter()
            .filter_map(|(column, value)| value.clone().map(|v| (*column, v)))
            .collect()
    }

    /// `FH7.302`: a reference and a coded value each keep all they say.
    #[test]
    fn a_parameters_value_is_kept_whole() {
        let row = |entry: &Value| {
            held(&parameter(entry, &INPUT_VALUES, &INPUT_TYPES, FHIR).expect("a row"))
        };
        let reference = json!({
            "type": { "coding": [{ "system": "http://s.example", "code": "c", "display": "D" }] },
            "valueReference": { "reference": format!("Questionnaire/{UUID}"), "display": "PHQ-9" },
        });
        assert_eq!(
            row(&reference),
            [
                ("type_system", "http://s.example".to_owned()),
                ("type_code", "c".to_owned()),
                ("type_display", "D".to_owned()),
                ("value_element", "valueReference".to_owned()),
                ("value_type", "Questionnaire".to_owned()),
                ("value_uuid", UUID.to_owned()),
                ("value_display", "PHQ-9".to_owned()),
            ]
        );
        let concept = json!({
            "coding": [{ "system": "http://v.example", "code": "v", "display": "V" }],
            "text": "In words",
        });
        assert_eq!(
            row(&input("valueCodeableConcept", &concept)),
            [
                ("type_text", "Form".to_owned()),
                ("value_element", "valueCodeableConcept".to_owned()),
                ("value_system", "http://v.example".to_owned()),
                ("value_code", "v".to_owned()),
                ("value_display", "V".to_owned()),
                ("value_text", "In words".to_owned()),
            ]
        );
    }

    /// `FH7.302`: what a row cannot hold whole is refused, in OpenEMR's words.
    #[test]
    fn a_parameter_a_row_cannot_hold_is_refused() {
        let coding = |system: &str, code: &str| json!({ "system": system, "code": code });
        let two = json!([coding("s", "a"), coding("s", "b")]);
        let long = "é".repeat(256);
        let typed = |kind: Value| json!({ "type": kind, "valueString": "x" });
        let value = |value: Value| input("valueCodeableConcept", &value);
        let patient = json!({ "reference": format!("Patient/{UUID}") });
        let shown =
            json!({ "reference": format!("Questionnaire/{UUID}"), "display": long.as_str() });
        for (entry, why) in [
            (json!("x"), "must be an object"),
            (typed(json!({ "coding": two })), "type takes one coding"),
            (
                typed(json!({ "coding": [{ "code": "a" }] })),
                "type.coding needs a system and a code",
            ),
            (typed(json!({})), "needs a type"),
            (typed(json!({ "text": long })), "type is too long"),
            (
                typed(json!({ "coding": [coding("s", &"c".repeat(64))] })),
                "type is too long",
            ),
            (input("valueReference", &patient), "must reference one of"),
            (
                input("valueReference", &shown),
                "valueReference.display is longer than 255",
            ),
            (
                value(json!({ "coding": two })),
                "valueCodeableConcept takes one coding",
            ),
            (
                value(json!({ "coding": [{ "system": "s" }] })),
                "valueCodeableConcept.coding needs",
            ),
            (value(json!({})), "needs a coding"),
            (
                value(json!({ "text": "x".repeat(10_001) })),
                "valueCodeableConcept is too long",
            ),
            (
                value(json!({ "coding": [coding(&long, "a")] })),
                "valueCodeableConcept is too long",
            ),
            (
                input("valueString", &json!("  ")),
                "valueString must be a string",
            ),
            (
                input("valueString", &json!(5)),
                "valueString must be a string",
            ),
            (
                input("valueMarkdown", &json!("x".repeat(10_001))),
                "valueMarkdown is longer than 10000",
            ),
            (
                input("valueCanonical", &json!("a|b|c")),
                "valueCanonical must be a url",
            ),
            (
                input("valueBoolean", &json!(true)),
                "can't be a valueBoolean",
            ),
        ] {
            let refused = parameter(&entry, &INPUT_VALUES, &INPUT_TYPES, FHIR);
            assert!(
                refused.as_ref().is_err_and(|said| said.starts_with(why)),
                "{why}: {refused:?}"
            );
        }
        // As long as its column takes, counted in characters, is kept.
        let full =
            json!({ "type": { "text": "é".repeat(255) }, "valueString": "x".repeat(10_000) });
        assert!(parameter(&full, &INPUT_VALUES, &INPUT_TYPES, FHIR).is_ok());
        // An output takes no url.
        let url = input("valueUrl", &json!("https://example.org/r"));
        assert!(parameter(&url, &INPUT_VALUES, &INPUT_TYPES, FHIR).is_ok());
        assert!(parameter(&url, &OUTPUT_VALUES, &OUTPUT_TYPES, FHIR).is_err());
    }

    /// `FH7.302`: a list, of at most fifty, each entry's fault at its place.
    #[test]
    fn a_tasks_parameters_are_a_short_list() {
        let read = |body: Value| {
            let mut errors = Map::new();
            let kinds = (&INPUT_VALUES[..], &INPUT_TYPES[..]);
            let rows = parameters(&body, "input", kinds, FHIR, &mut errors);
            (rows.len(), Value::Object(errors))
        };
        let good = input("valueString", &json!("x"));
        assert_eq!(read(json!({})), (0, json!({})));
        assert_eq!(read(json!({ "input": vec![&good; 50] })), (50, json!({})));
        assert_eq!(
            read(json!({ "input": vec![&good; 51] })),
            (0, json!({ "input": "Task.input takes at most 50" }))
        );
        assert_eq!(
            read(json!({ "input": "x" })),
            (0, json!({ "input": "Task.input must be a list" }))
        );
        assert_eq!(
            read(json!({ "input": [good, 5] })),
            (
                1,
                json!({ "input[1]": "Task.input[1] must be an object with a type and a value" })
            )
        );
    }

    /// `FH7.302`: one parent, a `Task`.
    #[test]
    fn a_task_has_one_parent_task() {
        let read = |parents: Value| {
            let (mut fields, mut errors) = (Map::new(), Map::new());
            let body = json!({ "partOf": parents });
            part_of(&body, FHIR, &mut fields, &mut errors);
            (
                fields["part_of_uuid"].clone(),
                errors.contains_key("partOf"),
            )
        };
        let task = json!({ "reference": format!("Task/{UUID}") });
        let other = json!({ "reference": format!("Patient/{UUID}") });
        assert_eq!(read(json!(null)), (json!(null), false));
        assert_eq!(read(json!([])), (json!(null), false));
        assert_eq!(read(json!([task])), (json!(UUID), false));
        assert_eq!(read(json!([other])), (json!(null), true));
        assert_eq!(read(json!([task, task])), (json!(null), true));
    }

    #[test]
    fn statuses_change_as_openemr_lets_them() {
        assert_eq!(transition_problem("requested", "completed"), None);
        assert_eq!(transition_problem("completed", "entered-in-error"), None);
        assert_eq!(
            transition_problem("completed", "in-progress").as_deref(),
            Some(
                "A task that is completed can't become in-progress; only entered-in-error can correct it"
            )
        );
        assert_eq!(
            transition_problem("entered-in-error", "completed").as_deref(),
            Some("A task that is entered-in-error can't become completed")
        );
    }

    #[test]
    fn urls_and_canonicals_are_checked() {
        assert!(absolute_url("https://example.org/r"));
        assert!(!absolute_url("not a url"));
        assert!(canonical("https://example.org/Questionnaire/1|2.0"));
        assert!(!canonical("a|b|c"));
    }
}
