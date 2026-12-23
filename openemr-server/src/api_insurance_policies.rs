//! The standard API's patient insurance routes (`AP6.102`–`AP6.108`), as
//! OpenEMR's `InsuranceRestController`, `InsuranceService` and
//! `CoverageValidator` answer them.

use axum::http::StatusCode;
use axum::response::Response;
use openemr_db::encounters::pid_of;
use openemr_db::insurance_policies::{self as policies, Person, Record, Search};
use openemr_db::login::{global, php_bool};
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

use crate::api::{failure, server_error};
use crate::api_insurance_companies::{Parameters, linked, parameters};
use crate::api_patients::paged_links;
use crate::api_records::processing;
use crate::api_validate::{Chain, Rule, body_fields, is_ymd, php_string, validate};
use crate::search_values::{codes, period};

const KINDS: [&str; 3] = ["primary", "secondary", "tertiary"];

/// `InsurancePolicyTypes::POLICY_TYPES`.
const POLICY_TYPES: [&str; 10] = ["", "12", "13", "14", "15", "16", "41", "42", "43", "47"];

/// The body's fields a write stores, beside `type` and `date_end`, and the
/// column of each.
const COLUMNS: [(&str, &str); 28] = [
    ("provider", "provider"),
    ("plan_name", "plan_name"),
    ("policy_number", "policy_number"),
    ("group_number", "group_number"),
    ("subscriber_lname", "subscriber_lname"),
    ("subscriber_mname", "subscriber_mname"),
    ("subscriber_fname", "subscriber_fname"),
    ("subscriber_relationship", "subscriber_relationship"),
    ("subscriber_ss", "subscriber_ss"),
    ("subscriber_DOB", "subscriber_dob"),
    ("subscriber_street", "subscriber_street"),
    ("subscriber_postal_code", "subscriber_postal_code"),
    ("subscriber_city", "subscriber_city"),
    ("subscriber_state", "subscriber_state"),
    ("subscriber_country", "subscriber_country"),
    ("subscriber_phone", "subscriber_phone"),
    ("subscriber_employer", "subscriber_employer"),
    ("subscriber_employer_street", "subscriber_employer_street"),
    (
        "subscriber_employer_postal_code",
        "subscriber_employer_postal_code",
    ),
    ("subscriber_employer_state", "subscriber_employer_state"),
    ("subscriber_employer_country", "subscriber_employer_country"),
    ("subscriber_employer_city", "subscriber_employer_city"),
    ("copay", "copay"),
    ("date", "date"),
    ("subscriber_sex", "subscriber_sex"),
    ("accept_assignment", "accept_assignment"),
    ("policy_type", "policy_type"),
    ("type", "type"),
];

type Answer = Result<Response, Response>;

fn db(error: openemr_db::Error) -> Response {
    crate::work::failed(error)
}

/// The text PHP reads from the field `key`, empty when there is none.
fn text(fields: &Record, key: &str) -> String {
    fields.get(key).and_then(php_string).unwrap_or_default()
}

/// The field's text when PHP's `empty` would not call it empty.
fn given(fields: &Record, key: &str) -> Option<String> {
    Some(text(fields, key)).filter(|t| !t.is_empty() && t != "0")
}

fn invalid(messages: Value) -> Response {
    processing(StatusCode::BAD_REQUEST, messages, json!([]), json!([]))
}

fn found(data: Value) -> Response {
    processing(StatusCode::OK, json!([]), data, json!([]))
}

/// `500` for a uuid that cannot be read.
fn unreadable_uuid(uuid: &str) -> Response {
    failure(
        StatusCode::INTERNAL_SERVER_ERROR,
        &format!("Invalid UUID string: {uuid}"),
        0,
    )
}

/// A UUID in its written form.
fn written(text: &str) -> Option<Uuid> {
    Uuid::try_parse(text).ok().filter(|_| text.len() == 36)
}

/// What `InsuranceService`'s construction does.
async fn fill(conn: &mut PgConnection) -> Result<(), Response> {
    for table in [
        Table::InsuranceData,
        Table::PatientData,
        Table::InsuranceCompanies,
    ] {
        records::fill_missing_uuids(conn, table).await.map_err(db)?;
    }
    Ok(())
}

/// The searches `parameters` make (`AP6.102`).
fn searches(parameters: &Parameters) -> Option<Vec<Search>> {
    let mut out = Vec::new();
    for (name, _, values) in parameters {
        if name != "puuid" && values.iter().any(|(key, _)| key.contains('[')) {
            return None;
        }
        let texts = values.iter().map(|(_, v)| v.as_str());
        let owned = || texts.clone().map(str::to_owned).collect();
        let terms = || texts.clone().flat_map(codes).collect();
        let periods = || texts.clone().map(period).collect::<Option<Vec<_>>>();
        out.push(match name.as_str() {
            "puuid" => continue,
            "uuid" => Search::Uuids(
                texts
                    .clone()
                    .map(|v| written(v.rsplit('|').next().unwrap_or_default()))
                    .collect::<Option<_>>()?,
            ),
            "type" => Search::Code("type", terms()),
            "policy_type" => Search::Code("policy_type", terms()),
            "plan_name" => Search::PlanName(owned()),
            "policy_number" => Search::Exact("policy_number", owned()),
            "group_number" => Search::Exact("group_number", owned()),
            "date" => Search::Date("date", periods()?),
            "date_end" => Search::Date("date_end", periods()?),
            _ => return None,
        });
    }
    Some(out)
}

/// `GET /api/patient/:puuid/insurance` (`AP6.102`): `base` is the site
/// address and the request's path.
///
/// # Errors
///
/// The answer to a database failure.
pub async fn list(
    conn: &mut PgConnection,
    base: &str,
    puuid: &str,
    raw_query: Option<&str>,
) -> Answer {
    fill(conn).await?;
    let parameters = parameters(raw_query);
    let (Some(patient), Some(searches)) = (written(puuid), searches(&parameters)) else {
        return Ok(invalid(
            json!({"search": ["invalid or unsupported search parameter"]}),
        ));
    };
    let data = policies::search(conn, patient, &searches)
        .await
        .map_err(db)?;
    Ok(processing(
        StatusCode::OK,
        json!([]),
        data.into_iter().map(Value::Object).collect(),
        paged_links(base, &linked(&parameters), (0, 0, false)),
    ))
}

/// `GET /api/patient/:puuid/insurance/:uuid` (`AP6.103`).
///
/// # Errors
///
/// The answer to an id that is no UUID, or to a database failure.
pub async fn one(conn: &mut PgConnection, puuid: &str, uuid: &str) -> Answer {
    fill(conn).await?;
    let (Some(patient), Some(policy)) = (written(puuid), written(uuid)) else {
        return Err(failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "UUID columns must be a valid UUID string",
            0,
        ));
    };
    let rows = policies::search(conn, patient, &[Search::Uuids(vec![policy])])
        .await
        .map_err(db)?;
    Ok(match rows.into_iter().next() {
        Some(row) => found(Value::Object(row)),
        None => processing(StatusCode::NOT_FOUND, json!([]), json!([]), json!([])),
    })
}

/// What the database says about a write, for [`chains`].
struct Facts {
    only_one: bool,
    /// Whether each list field's value is an option: relationship, state,
    /// country, sex, the employer's state and country; and the lists.
    listed: Vec<(&'static str, String, bool)>,
    relationship: Option<(&'static str, &'static str)>,
    date: Option<(&'static str, &'static str)>,
}

/// The self and other subscriber checks (`AP6.104`): the reason and
/// message of a refusal.
fn subscriber(fields: &Record, patient: &Person) -> Option<(&'static str, &'static str)> {
    const NAME: (&str, &str) = (
        "Record::INVALID_SELF_SUBSCRIBER_NAME",
        "Subscriber name must match patient name for self relationship",
    );
    let (first, last, ss) = (
        given(fields, "subscriber_fname")?,
        given(fields, "subscriber_lname")?,
        given(fields, "subscriber_ss")?,
    );
    if text(fields, "subscriber_relationship") != "self" {
        return (patient.ss == ss).then_some((
            "Record::INVALID_SUBSCRIBER_SSN",
            "Subscriber social security number must not match patient social security number \
             for non-self relationship",
        ));
    }
    let current = patient.name.0 == first && patient.name.1 == last;
    if patient.ss != ss {
        let named = current
            || patient
                .previous
                .iter()
                .any(|(f, l)| *f == first && *l == last);
        return Some(if named {
            (
                "Record::INVALID_SELF_SUBSCRIBER_SSN",
                "Subscriber social security number must match patient social security number \
                 for self relationship",
            )
        } else {
            NAME
        });
    }
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let previous = patient
        .previous
        .iter()
        .any(|(f, l)| same(f, &first) && same(l, &last));
    (!current && !previous).then_some(NAME)
}

/// The refusal of `date`, if any (`AP6.104`).
async fn dated(
    conn: &mut PgConnection,
    fields: &Record,
    pid: i64,
) -> Result<Option<(&'static str, &'static str)>, Response> {
    let (Some(date), Some(kind)) = (given(fields, "date"), given(fields, "type")) else {
        return Ok(None);
    };
    let except = match given(fields, "uuid") {
        Some(uuid) => Some(written(&uuid).ok_or_else(|| unreadable_uuid(&uuid))?),
        None => None,
    };
    if is_ymd(&date)
        && policies::starts_on(conn, pid, &kind, &date, except)
            .await
            .map_err(db)?
    {
        return Ok(Some((
            "Record::DUPLICATE_RECORD",
            "A policy for this type with the same effective date already exists for this patient",
        )));
    }
    let end = text(fields, "date_end");
    Ok((is_ymd(&date) && is_ymd(&end) && date > end).then_some((
        "DateTime::INVALID_START_DATE",
        "Start date cannot be after end date",
    )))
}

/// The facts a write of `fields` for the patient `pid` is checked against.
async fn facts(conn: &mut PgConnection, fields: &Record, pid: i64) -> Result<Facts, Response> {
    let only_one = php_bool(&global(conn, "insurance_only_one", "0").await.map_err(db)?);
    let states = global(conn, "state_list", "state").await.map_err(db)?;
    let countries = global(conn, "country_list", "country").await.map_err(db)?;
    let mut listed = Vec::new();
    for (key, list) in [
        ("subscriber_relationship", "sub_relation"),
        ("subscriber_state", states.as_str()),
        ("subscriber_country", countries.as_str()),
        ("subscriber_sex", "sex"),
        ("subscriber_employer_state", states.as_str()),
        ("subscriber_employer_country", countries.as_str()),
    ] {
        let known = policies::listed(conn, list, &text(fields, key))
            .await
            .map_err(db)?;
        listed.push((key, list.to_owned(), known));
    }
    let patient = policies::person(conn, pid).await.map_err(db)?;
    Ok(Facts {
        only_one,
        listed,
        relationship: subscriber(fields, &patient),
        date: dated(conn, fields, pid).await?,
    })
}

/// `listOption(...)` for the field `key`.
fn option(facts: &Facts, key: &str) -> Rule {
    let name = key.replace('_', " ");
    let (list, known) = facts
        .listed
        .iter()
        .find(|(k, ..)| *k == key)
        .map_or(("", false), |(_, list, known)| (list.as_str(), *known));
    Rule::Thrown(
        known,
        "ListOptionRule::INVALID_LIST_OPTION".to_owned(),
        format!("The value for the {name} field is not a valid option in the {list} list"),
    )
}

/// `inArray(allowed)`: the value is one of these strings.
fn one_of(fields: &Record, key: &str, name: &str, allowed: &[&str]) -> Rule {
    let held = fields
        .get(key)
        .and_then(Value::as_str)
        .is_some_and(|v| allowed.contains(&v));
    Rule::Thrown(
        held,
        "InArray::NOT_IN_ARRAY".to_owned(),
        format!("{name} must be in the defined set of values"),
    )
}

/// A callback that has already decided to refuse, or not.
fn refusal(verdict: Option<(&'static str, &'static str)>) -> Rule {
    let (reason, message) = verdict.unwrap_or_default();
    Rule::Thrown(verdict.is_none(), reason.to_owned(), message.to_owned())
}

/// The subscriber's and the policy's checks, in `CoverageValidator`'s order.
fn subscriber_chains(fields: &Record, facts: &Facts) -> Vec<Chain> {
    let long = || vec![Rule::LengthBetween(2, 255)];
    vec![
        Chain::required("subscriber_lname", long()),
        Chain::optional("subscriber_mname", vec![Rule::LengthBetween(1, 255)]),
        Chain::required("subscriber_fname", vec![Rule::LengthBetween(1, 255)]),
        Chain::required(
            "subscriber_relationship",
            vec![
                option(facts, "subscriber_relationship"),
                refusal(facts.relationship),
            ],
        ),
        Chain::required("subscriber_DOB", vec![Rule::Date]),
        Chain::required("subscriber_street", long()),
        Chain::required("subscriber_postal_code", long()),
        Chain::required("subscriber_city", long()),
        Chain::required("subscriber_state", vec![option(facts, "subscriber_state")]),
        Chain::optional(
            "subscriber_country",
            vec![option(facts, "subscriber_country")],
        ),
        Chain::optional("subscriber_phone", long()),
        Chain::required("subscriber_sex", vec![option(facts, "subscriber_sex")]),
        Chain::required(
            "accept_assignment",
            vec![one_of(
                fields,
                "accept_assignment",
                "accept assignment",
                &["TRUE", "FALSE"],
            )],
        ),
        Chain::optional(
            "policy_type",
            vec![one_of(fields, "policy_type", "policy type", &POLICY_TYPES)],
        ),
        Chain::optional("subscriber_employer", long()),
        Chain::optional("subscriber_employer_street", long()),
        Chain::optional("subscriber_employer_postal_code", long()),
        Chain::optional(
            "subscriber_employer_state",
            vec![option(facts, "subscriber_employer_state")],
        ),
        Chain::optional(
            "subscriber_employer_country",
            vec![option(facts, "subscriber_employer_country")],
        ),
        Chain::optional("subscriber_employer_city", long()),
        Chain::optional("copay", long()),
        Chain::required("date", vec![Rule::Date, refusal(facts.date)]),
    ]
}

/// The checks of a write; an update (`existing`: whether its uuid names a
/// policy) requires only `type` and the uuid.
fn chains(fields: &Record, facts: &Facts, existing: Option<bool>) -> Vec<Chain> {
    let long = || vec![Rule::LengthBetween(2, 255)];
    let primary = fields.get("type").and_then(Value::as_str) == Some("primary");
    let mut out = vec![
        Chain::required("pid", vec![Rule::Numeric]),
        Chain::required(
            "type",
            vec![
                one_of(fields, "type", "type", &KINDS),
                refusal((facts.only_one && !primary).then_some((
                    "INSURANCE_ONLY_ONE::INVALID_INSURANCE_TYPE",
                    "only primary insurance allowed with insurance_only_one global setting enabled",
                ))),
            ],
        ),
        Chain::required("provider", vec![Rule::Numeric]),
        Chain::optional("plan_name", long()),
        Chain::required("policy_number", long()),
        Chain::optional("group_number", long()),
    ];
    out.extend(subscriber_chains(fields, facts));
    if existing.is_some() {
        for chain in &mut out {
            chain.required = chain.key == "type";
        }
    }
    out.push(Chain {
        required: ["date", "pid", "type"]
            .iter()
            .all(|key| given(fields, key).is_some()),
        ..Chain::optional("date_end", vec![Rule::Date])
    });
    if let Some(exists) = existing {
        out.push(
            Chain::required("uuid", vec![Rule::Callback(exists), Rule::Uuid])
                .named("Coverage UUID"),
        );
    }
    out
}

/// The messages refusing a write of `fields`, empty when it passes.
async fn check(
    conn: &mut PgConnection,
    fields: &Record,
    pid: i64,
    update: bool,
) -> Result<Map<String, Value>, Response> {
    let facts = facts(conn, fields, pid).await?;
    let existing = if update {
        Some(match written(&text(fields, "uuid")) {
            Some(uuid) => policies::record(conn, uuid).await.map_err(db)?.is_some(),
            None => false,
        })
    } else {
        None
    };
    validate(&chains(fields, &facts, existing), fields).map_err(|_| server_error())
}

/// The patient `puuid` names, or the refusal of it (`AP6.105`).
async fn patient(conn: &mut PgConnection, puuid: &str) -> Result<i64, Response> {
    let refused = || invalid(json!({"puuid::INVALID_PUUID": "Patient uuid invalid"}));
    let uuid = written(puuid).ok_or_else(refused)?;
    pid_of(conn, uuid)
        .await
        .map_err(db)?
        .filter(|pid| *pid != 0)
        .ok_or_else(refused)
}

/// A write's body for the patient `pid`.
fn body_of(body: &[u8], pid: i64) -> Record {
    let mut fields = body_fields(body);
    if fields.get("type").is_none_or(Value::is_null) {
        fields.insert("type".to_owned(), json!("primary"));
    }
    fields.insert("pid".to_owned(), json!(pid));
    fields
}

/// The columns an update replaces from `fields`.
fn replacement(fields: &Record) -> Vec<(&'static str, Option<String>)> {
    let mut values: Vec<_> = COLUMNS
        .iter()
        .map(|&(key, column)| {
            let value = fields.get(key).and_then(php_string);
            // These two columns are not null.
            let value = match column {
                "accept_assignment" | "policy_type" => Some(value.unwrap_or_default()),
                _ => value,
            };
            (column, value)
        })
        .collect();
    values.push(("date_end", given(fields, "date_end")));
    values
}

/// The record of the policy `uuid`, which has just been written.
async fn written_record(conn: &mut PgConnection, uuid: Uuid) -> Result<Record, Response> {
    policies::record(conn, uuid)
        .await
        .map_err(db)?
        .ok_or_else(server_error)
}

/// `POST /api/patient/:puuid/insurance` (`AP6.105`).
///
/// # Errors
///
/// The answer to a refused patient, or to a database failure.
pub async fn create(conn: &mut PgConnection, puuid: &str, body: &[u8]) -> Answer {
    fill(conn).await?;
    let pid = patient(conn, puuid).await?;
    let fields = body_of(body, pid);
    Ok(match stored_new(conn, &fields, pid).await? {
        Ok(record) => found(Value::Object(record)),
        Err(messages) => invalid(messages),
    })
}

/// `InsuranceService::insert` of `fields` for the patient `pid` (`0` for
/// none): the policy as `getOne` reads it, or the messages refusing it
/// (`AP6.105`).
///
/// # Errors
///
/// The answer to a database failure.
pub(crate) async fn stored_new(
    conn: &mut PgConnection,
    fields: &Record,
    pid: i64,
) -> Result<Result<Record, Value>, Response> {
    fill(conn).await?;
    let messages = check(conn, fields, pid, false).await?;
    if !messages.is_empty() {
        return Ok(Err(Value::Object(messages)));
    }
    let mut values: Vec<_> = COLUMNS
        .iter()
        .map(|&(key, column)| (column, Some(text(fields, key))))
        .collect();
    let end = fields.get("date_end").and_then(Value::as_str);
    values.push(("date_end", end.filter(|e| !e.is_empty()).map(str::to_owned)));
    values.push(("pid", Some(pid.to_string())));
    let (_, uuid) = records::insert(conn, Table::InsuranceData, &values)
        .await
        .map_err(db)?;
    Ok(Ok(written_record(conn, uuid).await?))
}

/// `InsuranceService::update` of `fields` (with its `uuid`) for the
/// patient `pid`: the messages refusing it, else none once it is stored
/// (`AP6.106`).
///
/// # Errors
///
/// The answer to a database failure.
pub(crate) async fn stored_change(
    conn: &mut PgConnection,
    fields: &Record,
    pid: i64,
) -> Result<Option<Value>, Response> {
    fill(conn).await?;
    let messages = check(conn, fields, pid, true).await?;
    if !messages.is_empty() {
        return Ok(Some(Value::Object(messages)));
    }
    let policy = written(&text(fields, "uuid")).ok_or_else(server_error)?;
    let held = written_record(conn, policy).await?;
    if held.get("pid").and_then(Value::as_i64) != Some(pid) {
        return Ok(Some(json!({"uuid": "Insurance policy not found"})));
    }
    policies::replace(conn, policy, &replacement(fields))
        .await
        .map_err(db)?;
    Ok(None)
}

/// `PUT /api/patient/:puuid/insurance/:insuranceUuid` (`AP6.106`).
///
/// # Errors
///
/// The answer to a refused patient or uuid, or to a database failure.
pub async fn update(conn: &mut PgConnection, puuid: &str, uuid: &str, body: &[u8]) -> Answer {
    fill(conn).await?;
    let pid = patient(conn, puuid).await?;
    let mut fields = body_of(body, pid);
    fields.insert("uuid".to_owned(), json!(uuid));
    let messages = check(conn, &fields, pid, true).await?;
    if !messages.is_empty() {
        return Ok(invalid(Value::Object(messages)));
    }
    let policy = written(uuid).ok_or_else(|| unreadable_uuid(uuid))?;
    let held = written_record(conn, policy).await?;
    if held.get("pid").and_then(Value::as_i64) != Some(pid) {
        return Ok(invalid(json!({"uuid": "Insurance policy not found"})));
    }
    policies::replace(conn, policy, &replacement(&fields))
        .await
        .map_err(db)?;
    Ok(found(Value::Object(written_record(conn, policy).await?)))
}

/// The refusal of a record that would not pass an update.
fn prohibited(which: &str, reason: &str) -> Response {
    invalid(json!({"type": {reason:
        format!("{which} insurance could not be saved as it was missing data required for \
                 database updates")}}))
}

/// The swap's `type` and the source's record, or the refusal of the
/// request (`AP6.107`, `AP6.108`).
async fn source(
    conn: &mut PgConnection,
    pid: i64,
    kind: Option<&str>,
    uuid: Option<&str>,
) -> Result<(String, Uuid, Record), Response> {
    let (Some(kind), Some(uuid)) = (kind, uuid) else {
        let mut missing = Map::new();
        for (key, value) in [("type", kind), ("uuid", uuid)] {
            if value.is_none() {
                missing.insert(
                    key.to_owned(),
                    json!({"Required::NON_EXISTENT_KEY":
                        format!("{key} must be provided, but does not exist")}),
                );
            }
        }
        return Err(invalid(Value::Object(missing)));
    };
    let policy = written(uuid).ok_or_else(|| unreadable_uuid(uuid))?;
    // `AP6.108`: another patient's policy is as unknown.
    let record = policies::record(conn, policy)
        .await
        .map_err(db)?
        .filter(|r| r.get("pid").and_then(Value::as_i64) == Some(pid));
    let fields = body_fields(
        json!({"uuid": uuid, "pid": pid, "type": kind})
            .to_string()
            .as_bytes(),
    );
    let conflict = match &record {
        None => Some(("Record::INVALID_RECORD_UUID", "Invalid coverage uuid")),
        Some(record) => conflicting(conn, pid, kind, record).await?,
    };
    let chains = [
        Chain::required("uuid", vec![Rule::Callback(record.is_some()), Rule::Uuid])
            .named("Coverage UUID"),
        Chain::required("pid", vec![Rule::Numeric]).named("Patient ID"),
        Chain::required(
            "type",
            vec![
                one_of(&fields, "type", "Coverage Type", &KINDS),
                refusal(conflict),
            ],
        )
        .named("Coverage Type"),
    ];
    let messages = validate(&chains, &fields).map_err(|_| server_error())?;
    match record {
        Some(record) if messages.is_empty() => Ok((kind.to_owned(), policy, record)),
        _ => Err(invalid(Value::Object(messages))),
    }
}

/// The refusal of giving `record` the type `kind` for its date.
async fn conflicting(
    conn: &mut PgConnection,
    pid: i64,
    kind: &str,
    record: &Record,
) -> Result<Option<(&'static str, &'static str)>, Response> {
    let Some(date) = given(record, "date") else {
        return Ok(None);
    };
    let latest = policies::latest(conn, pid, kind).await.map_err(db)?;
    let other = latest.and_then(|(_, d)| d).is_some_and(|d| d != date);
    let taken = other
        && policies::starts_on(conn, pid, kind, &date, None)
            .await
            .map_err(db)?;
    Ok(taken.then_some((
        "Record::INVALID_TARGET_POLICY_DATE",
        "Target coverage type already has a policy with an effective date that conflicts with \
         the source policy effective date",
    )))
}

/// One update of a swap: the record as `InsuranceService::update` writes it,
/// or `false` when it does not pass.
async fn save(conn: &mut PgConnection, record: &Record, pid: i64) -> Result<bool, Response> {
    if !check(conn, record, pid, true).await?.is_empty() {
        return Ok(false);
    }
    let uuid = written(&text(record, "uuid")).ok_or_else(server_error)?;
    policies::replace(conn, uuid, &replacement(record))
        .await
        .map_err(db)?;
    Ok(true)
}

/// Give `source` the type `kind` and `target` the source's, in the order
/// that keeps each patient, type and date apart; `false` when an update
/// does not pass.
async fn exchange(
    conn: &mut PgConnection,
    pid: i64,
    kind: &str,
    source: &mut Record,
    target: &mut Option<Record>,
) -> Result<bool, Response> {
    let mut waits = None;
    if let Some(target) = target {
        // With one date for both, the target waits at a date no policy has.
        if target.get("date") == source.get("date") {
            waits = target
                .get("date")
                .cloned()
                .filter(|d| !d.is_null())
                // Without its end, which would be before that date.
                .map(|start| (start, target.insert("date_end".to_owned(), Value::Null)));
            target.insert("date".to_owned(), json!("9999-12-31"));
        }
        target.insert(
            "type".to_owned(),
            source.get("type").cloned().unwrap_or_default(),
        );
        if !save(conn, target, pid).await? {
            return Ok(false);
        }
    }
    source.insert("type".to_owned(), json!(kind));
    if !save(conn, source, pid).await? {
        return Ok(false);
    }
    let Some(target) = target else {
        return Ok(true);
    };
    if let Some((start, end)) = waits {
        target.insert("date".to_owned(), start);
        target.insert("date_end".to_owned(), end.unwrap_or_default());
    }
    save(conn, target, pid).await
}

/// `GET /api/patient/:puuid/insurance/$swap-insurance` (`AP6.107`).
///
/// # Errors
///
/// The answer to a refused request, or to a database failure.
pub async fn swap(conn: &mut PgConnection, puuid: &str, raw_query: Option<&str>) -> Answer {
    fill(conn).await?;
    let query = parameters(raw_query);
    let value = |name: &str| {
        query
            .iter()
            .find(|(n, is_array, _)| n == name && !is_array)
            .and_then(|(_, _, values)| values.first())
            .map(|(_, v)| v.as_str())
    };
    let pid = patient(conn, puuid).await?;
    let mut tx = conn.begin().await.map_err(crate::work::failed)?;
    let (kind, policy, mut from) = source(&mut tx, pid, value("type"), value("uuid")).await?;
    let latest = policies::latest(&mut tx, pid, &kind).await.map_err(db)?;
    let mut target = match latest.and_then(|(uuid, _)| uuid) {
        Some(uuid) => policies::record(&mut tx, uuid).await.map_err(db)?,
        None => None,
    };
    if let Some(target) = &target
        && !check(&mut tx, target, pid, true).await?.is_empty()
    {
        return Ok(prohibited(
            "Target",
            "Record::TARGET_INSURANCE_UPDATE_PROHIBITED",
        ));
    }
    if !check(&mut tx, &from, pid, true).await?.is_empty() {
        return Ok(prohibited(
            "Source",
            "Record::SOURCE_INSURANCE_UPDATE_PROHIBITED",
        ));
    }
    if !exchange(&mut tx, pid, &kind, &mut from, &mut target).await? {
        // Dropping the transaction undoes it.
        return Ok(crate::api_records::internal_error(&format!(
            "Failed to update insurance policy with uuid: {policy}"
        )));
    }
    tx.commit().await.map_err(crate::work::failed)?;
    Ok(found(json!({
        "src": from,
        "target": target,
    })))
}
