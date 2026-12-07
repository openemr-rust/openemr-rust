//! The FHIR `Patient` resource (`fhir:FH7.12`–`FH7.16`), as OpenEMR's
//! `FhirPatientService::parseOpenEMRRecord` builds it from the patient record
//! the standard API also answers (`AP6.45`).

use std::collections::BTreeMap;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::lists::{self, ListOption};
use openemr_db::patients::{by_uuid, to_bool};
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

const US_CORE: &str = "http://hl7.org/fhir/us/core/StructureDefinition/";
const NULL_FLAVOR: &str = "http://terminology.hl7.org/CodeSystem/v3-NullFlavor";
const DATA_ABSENT: &str = "http://terminology.hl7.org/CodeSystem/data-absent-reason";
const RACE_AND_ETHNICITY: &str = "urn:oid:2.16.840.1.113883.6.238";
const IDENTIFIER_TYPES: &str = "http://terminology.hl7.org/CodeSystem/v2-0203";

/// The lists the resource reads.
const LISTS: [&str; 7] = [
    "race",
    "ethnicity",
    "language",
    "gender_identity",
    "administrative_sex",
    "tribal_affiliations",
    "yes_no_unknown",
];

/// What a patient record is read against.
#[derive(Debug, Default)]
pub struct Context {
    /// Each list's options by id.
    lists: BTreeMap<&'static str, BTreeMap<String, ListOption>>,
    /// The database session's offset, `+hh:mm` (`FH7.15`).
    offset: String,
    /// A year ago, the start of an address that has none.
    year_ago: String,
}

impl Context {
    fn option(&self, list: &str, id: &str) -> Option<&ListOption> {
        self.lists.get(list)?.get(id)
    }

    /// Read the lists and the offset.
    ///
    /// # Errors
    ///
    /// [`openemr_db::Error`] when the database fails.
    pub async fn load(conn: &mut PgConnection) -> Result<Self, openemr_db::Error> {
        let mut context = Self::default();
        for list in LISTS {
            let options = lists::options(conn, list).await?;
            let by_id = options.into_iter().map(|o| (o.option_id.clone(), o));
            context.lists.insert(list, by_id.collect());
        }
        (context.offset, context.year_ago) = openemr_db::patients::offset(conn).await?;
        Ok(context)
    }
}

/// A member of the record as text, when it has some: PHP's `!empty`.
fn given<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record
        .get(key)
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty() && *v != "0")
}

fn coding(system: Option<&str>, code: &str, display: &str) -> Value {
    let mut coding = Map::new();
    if let Some(system) = system.filter(|s| !s.is_empty()) {
        coding.insert("system".to_owned(), json!(system));
    }
    coding.insert("code".to_owned(), json!(code));
    if !display.is_empty() {
        coding.insert("display".to_owned(), json!(display.trim()));
    }
    Value::Object(coding)
}

/// The system and code of a list option's `codes`, `type:code`
/// (`CodeTypesService`).
fn coded(codes: &str) -> (Option<&'static str>, &str) {
    let mut parts = codes.split(':');
    let (first, second) = (parts.next().unwrap_or_default(), parts.next());
    let Some(code) = second else {
        return (None, first);
    };
    let system = match first {
        "SNOMED-CT" | "SNOMED" | "SNOMED-PR" => Some("http://snomed.info/sct"),
        "DataAbsentReason" => Some(DATA_ABSENT),
        "LOINC" => Some("http://loinc.org"),
        _ => None,
    };
    (system, code)
}

fn extension(url: &str, member: &str, value: Value) -> Value {
    let mut out = Map::new();
    if !value.is_null() {
        out.insert(member.to_owned(), value);
    }
    out.insert("url".to_owned(), json!(url));
    Value::Object(out)
}

fn nested(url: &str, inner: &[Value]) -> Value {
    json!({ "extension": inner, "url": url })
}

fn birth_sex(sex: &str) -> Value {
    let code = match sex {
        "male" => "M",
        "female" => "F",
        "oth" => "OTH",
        "asku" => "ASKU",
        "asked-declined" => "asked-declined",
        _ => "UNK",
    };
    extension(
        &format!("{US_CORE}us-core-birthsex"),
        "valueCode",
        json!(code),
    )
}

fn race(record: &Map<String, Value>, context: &Context) -> Value {
    let (mut system, mut code, mut display) = (NULL_FLAVOR, "UNK", "Unknown");
    if let Some(race) = given(record, "race") {
        if race == "decline_to_specify" || race == "declne_to_specfy" {
            (code, display) = ("ASKU", "Asked but no answer");
        } else if let Some(option) = context.option("race", race) {
            system = RACE_AND_ETHNICITY;
            code = option.notes.as_deref().unwrap_or_default();
            display = &option.title;
        }
    }
    nested(
        &format!("{US_CORE}us-core-race"),
        &[
            extension(
                "ombCategory",
                "valueCoding",
                coding(Some(system), code, display),
            ),
            extension("text", "valueString", json!(display)),
        ],
    )
}

fn ethnicity(record: &Map<String, Value>, context: &Context) -> Option<Value> {
    let ethnicity = given(record, "ethnicity")?;
    let mut inner = Vec::new();
    let mut text = Value::Null;
    if let Some(option) = context.option("ethnicity", ethnicity) {
        text = json!(option.title);
        if !matches!(
            option.option_id.as_str(),
            "decline_to_specify" | "declne_to_specfy"
        ) {
            let code = option.notes.as_deref().unwrap_or_default();
            let value = coding(Some(RACE_AND_ETHNICITY), code, &option.title);
            inner.push(extension("ombCategory", "valueCoding", value));
        }
    }
    inner.push(extension("text", "valueString", text));
    Some(nested(&format!("{US_CORE}us-core-ethnicity"), &inner))
}

fn gender_identity(record: &Map<String, Value>, context: &Context) -> Option<Value> {
    let identity = given(record, "gender_identity")?;
    let unknown = || (Some(NULL_FLAVOR), "UNK".to_owned(), "Unknown".to_owned());
    let (system, code, display) = match identity {
        "OTH" => (Some(NULL_FLAVOR), "OTH".to_owned(), "Other".to_owned()),
        "UNK" | "asked-declined" => unknown(),
        other => context
            .option("gender_identity", other)
            .map_or_else(unknown, |option| {
                let (system, code) = coded(&option.codes);
                (system, code.to_owned(), option.title.clone())
            }),
    };
    let concept = json!({ "coding": [coding(system, &code, &display)] });
    Some(extension(
        &format!("{US_CORE}us-core-genderidentity"),
        "valueCodeableConcept",
        concept,
    ))
}

/// An extension whose value is a coding from `list`, data-absent when the
/// patient's value is not on it.
fn listed(context: &Context, list: &str, value: Option<&str>, absent: &str) -> Value {
    value.and_then(|v| context.option(list, v)).map_or_else(
        || coding(Some(absent), "unknown", "Unknown"),
        |option| {
            let (system, code) = coded(&option.codes);
            coding(system, code, &option.title)
        },
    )
}

fn tribe(record: &Map<String, Value>, context: &Context) -> Option<Value> {
    let value = given(record, "tribal_affiliations")?;
    let option = context.option("tribal_affiliations", value)?;
    if option.title.is_empty() {
        return None;
    }
    let system = "http://terminology.hl7.org/CodeSystem/v3-TribalEntityUS";
    let concept = json!({ "coding": [coding(Some(system), &option.option_id, &option.title)] });
    Some(nested(
        &format!("{US_CORE}us-core-tribal-affiliation"),
        &[extension(
            "tribalAffiliation",
            "valueCodeableConcept",
            concept,
        )],
    ))
}

fn extensions(record: &Map<String, Value>, context: &Context, sex: &str) -> Vec<Value> {
    let sex_value = listed(
        context,
        "administrative_sex",
        given(record, "sex_identified"),
        "DataAbsentReason",
    );
    // OpenEMR asks whether the column is set, not whether it is empty.
    let interpreter = record.get("interpreter_needed").and_then(Value::as_str);
    let interpreter = listed(context, "yes_no_unknown", interpreter, DATA_ABSENT);
    [
        Some(birth_sex(sex)),
        Some(race(record, context)),
        ethnicity(record, context),
        gender_identity(record, context),
        Some(extension(
            &format!("{US_CORE}us-core-sex"),
            "valueCoding",
            sex_value,
        )),
        tribe(record, context),
        Some(extension(
            &format!("{US_CORE}us-core-interpreter-needed"),
            "valueCoding",
            interpreter,
        )),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// A stored time, or date, with the offset after it (`FH7.15`).
fn instant(stored: &str, context: &Context, milliseconds: bool) -> String {
    let (date, time) = stored.split_once(' ').unwrap_or((stored, "00:00:00"));
    let fraction = if milliseconds { ".000" } else { "" };
    format!("{date}T{time}{fraction}{}", context.offset)
}

/// A name's parts, in the resource's members.
fn human_name(
    usage: &str,
    family: Option<&str>,
    given: [Option<&str>; 2],
    prefix: Option<&str>,
    suffix: Option<&str>,
) -> Map<String, Value> {
    let mut name = Map::new();
    name.insert("use".to_owned(), json!(usage));
    if let Some(family) = family {
        name.insert("family".to_owned(), json!(family));
    }
    let given: Vec<&str> = given.into_iter().flatten().collect();
    if !given.is_empty() {
        name.insert("given".to_owned(), json!(given));
    }
    if let Some(prefix) = prefix {
        name.insert("prefix".to_owned(), json!([prefix]));
    }
    if let Some(suffix) = suffix {
        name.insert("suffix".to_owned(), json!([suffix]));
    }
    name
}

fn names(record: &Map<String, Value>, context: &Context) -> Vec<Value> {
    let mut names = vec![Value::Object(human_name(
        "official",
        given(record, "lname"),
        [given(record, "fname"), given(record, "mname")],
        given(record, "title"),
        given(record, "suffix"),
    ))];
    let previous = record.get("previous_names").and_then(Value::as_array);
    for old in previous.into_iter().flatten().filter_map(Value::as_object) {
        let mut name = human_name(
            "old",
            given(old, "previous_name_last"),
            [
                given(old, "previous_name_first"),
                given(old, "previous_name_middle"),
            ],
            // OpenEMR asks for `previous_name_title`, which no record has.
            None,
            given(old, "previous_name_suffix"),
        );
        if let Some(end) = given(old, "previous_name_enddate") {
            name.insert(
                "period".to_owned(),
                json!({ "end": instant(end, context, false) }),
            );
        }
        names.push(Value::Object(name));
    }
    names
}

/// An address of the record, when it says where (`UtilsService`).
fn address(address: &Map<String, Value>, context: &Context) -> Option<Value> {
    let mut out = Map::new();
    let mut insert = |key: &str, value: Value| out.insert(key.to_owned(), value);
    if let Some(kind) = given(address, "type") {
        insert("type", json!(kind));
    }
    let ended = given(address, "period_end");
    if let Some(usage) = ended.map(|_| "old").or_else(|| given(address, "use")) {
        insert("use", json!(usage));
    }
    let mut period = Map::new();
    let start = given(address, "period_start").map_or_else(
        || format!("{}{}", context.year_ago, context.offset),
        |start| instant(start, context, true),
    );
    period.insert("start".to_owned(), json!(start));
    if let Some(end) = ended {
        period.insert("end".to_owned(), json!(instant(end, context, true)));
    }
    insert("period", Value::Object(period));
    let lines: Vec<&str> = ["line1", "line2"]
        .into_iter()
        .filter_map(|key| given(address, key))
        .collect();
    let mut located = given(address, "line1").is_some();
    if !lines.is_empty() {
        insert("line", json!(lines));
    }
    for (key, member) in [
        ("city", "city"),
        ("district", "district"),
        ("state", "state"),
        ("postal_code", "postalCode"),
        ("country_code", "country"),
    ] {
        if let Some(value) = given(address, key) {
            insert(member, json!(value));
            located = true;
        }
    }
    located.then_some(Value::Object(out))
}

fn telecom(record: &Map<String, Value>) -> Vec<Value> {
    [
        ("phone_home", "phone", "home"),
        ("phone_biz", "phone", "work"),
        ("phone_cell", "phone", "mobile"),
        ("email", "email", "home"),
        ("email_direct", "email", "mobile"),
    ]
    .into_iter()
    .filter_map(|(key, system, usage)| {
        given(record, key).map(|value| json!({ "system": system, "value": value, "use": usage }))
    })
    .collect()
}

fn identifiers(record: &Map<String, Value>) -> Vec<Value> {
    [
        ("ss", "SS", "http://hl7.org/fhir/sid/us-ssn"),
        ("pubpid", "PT", IDENTIFIER_TYPES),
    ]
    .into_iter()
    .filter_map(|(key, code, system)| {
        given(record, key).map(|value| {
            json!({
                "use": "official",
                "type": { "coding": [{ "system": IDENTIFIER_TYPES, "code": code }] },
                "system": system,
                "value": value,
            })
        })
    })
    .collect()
}

fn communication(record: &Map<String, Value>, context: &Context) -> Value {
    let language = given(record, "language").and_then(|l| context.option("language", l));
    let concept = language.map_or_else(
        || json!({ "coding": [coding(Some(DATA_ABSENT), "unknown", "Unknown")] }),
        |option| {
            let code = option.notes.as_deref().unwrap_or_default();
            json!({
                "coding": [coding(Some("urn:ietf:bcp:47"), code, &option.title)],
                "text": option.title,
            })
        },
    );
    json!({ "language": concept })
}

/// The generated narrative (`FH7.16`), when the patient has a name.
fn narrative(record: &Map<String, Value>) -> Option<Value> {
    let mut text = given(record, "fname").unwrap_or_default().to_owned();
    if let Some(last) = given(record, "lname") {
        text.push(' ');
        text.push_str(last);
    }
    if text.is_empty() {
        return None;
    }
    let text = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let div = format!("<div xmlns=\"http://www.w3.org/1999/xhtml\"> <p>{text}</p></div>");
    Some(json!({ "status": "generated", "div": div }))
}

/// The resource of the patient `record` (`FH7.13`, `FH7.14`).
#[must_use]
pub fn resource(record: &Map<String, Value>, context: &Context) -> Value {
    let mut out = Map::new();
    let mut insert = |key: &str, value: Value| {
        let empty = value.is_null() || value.as_array().is_some_and(Vec::is_empty);
        if !empty {
            out.insert(key.to_owned(), value);
        }
    };
    insert("resourceType", json!("Patient"));
    insert("id", record.get("uuid").cloned().unwrap_or(Value::Null));
    let profile = format!("{US_CORE}us-core-patient");
    let mut meta = json!({
        "versionId": "1",
        "profile": [profile, format!("{profile}|3.1.1"), format!("{profile}|8.0.0")],
    });
    if let Some(updated) = given(record, "last_updated") {
        meta["lastUpdated"] = json!(instant(updated, context, false));
    }
    insert("meta", meta);
    insert("active", json!(record.get("active").is_none_or(to_bool)));
    insert("text", narrative(record).unwrap_or(Value::Null));
    insert("name", Value::Array(names(record, context)));
    let addresses = record.get("addresses").and_then(Value::as_array);
    let addresses = addresses
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .filter_map(|a| address(a, context));
    insert("address", Value::Array(addresses.collect()));
    insert("telecom", Value::Array(telecom(record)));
    insert(
        "birthDate",
        record.get("DOB").cloned().unwrap_or(Value::Null),
    );
    let sex = record
        .get("sex")
        .and_then(Value::as_str)
        .unwrap_or("Unknown");
    let sex = sex.to_ascii_lowercase();
    let gender = match sex.as_str() {
        "male" | "female" => sex.as_str(),
        "unk" => "unknown",
        _ => "other",
    };
    insert("gender", json!(gender));
    insert("extension", Value::Array(extensions(record, context, &sex)));
    insert("identifier", Value::Array(identifiers(record)));
    insert("communication", json!([communication(record, context)]));
    if let Some(provider) = given(record, "provider_uuid") {
        let reference = format!("Practitioner/{provider}");
        insert(
            "generalPractitioner",
            json!([{ "reference": reference, "type": "Practitioner" }]),
        );
    }
    match given(record, "deceased_date") {
        Some(died) => insert("deceasedDateTime", json!(instant(died, context, false))),
        None => insert("deceasedBoolean", json!(false)),
    }
    Value::Object(out)
}

/// `GET /fhir/Patient/:uuid` (`FH7.12`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(conn: &mut PgConnection, id: &str) -> Result<Response, openemr_db::Error> {
    let Some(uuid) = Uuid::try_parse(id).ok().filter(|_| id.len() == 36) else {
        let body = json!({"validationErrors": {"_id": "The search field argument was invalid, improperly formatted, or could not be parsed.  Inner message: UUID columns must be a valid UUID string"}});
        return Ok((StatusCode::BAD_REQUEST, Json(body)).into_response());
    };
    records::fill_missing_uuids(conn, Table::PatientData).await?;
    let Some(record) = by_uuid(conn, uuid, 0).await? else {
        return Ok((StatusCode::NOT_FOUND, Json(json!([]))).into_response());
    };
    let context = Context::load(conn).await?;
    Ok(Json(resource(&record, &context)).into_response())
}

#[cfg(test)]
mod tests {
    use super::{Context, resource};
    use serde_json::json;

    #[test]
    fn a_name_cannot_write_markup_into_the_narrative() {
        let record = json!({"fname": "<script>x</script>", "lname": "A&B"});
        let record = record.as_object().expect("object");
        let out = resource(record, &Context::default());
        let div = out["text"]["div"].as_str().expect("div");
        assert!(!div.contains("<script>"), "{div}");
        assert!(
            div.contains("&lt;script&gt;x&lt;/script&gt; A&amp;B"),
            "{div}"
        );
        // The name itself is data, not markup, and is kept as stored.
        assert_eq!(out["name"][0]["family"], "A&B");
    }

    #[test]
    fn a_member_without_a_value_is_left_out() {
        let record = json!({"fname": "", "lname": "", "DOB": null});
        let out = resource(record.as_object().expect("object"), &Context::default());
        for member in ["text", "telecom", "identifier", "address", "birthDate"] {
            assert!(out.get(member).is_none(), "{member}: {out}");
        }
        assert_eq!(out["deceasedBoolean"], false);
        assert_eq!(out["gender"], "other");
    }
}
