//! `POST /fhir/RelatedPerson` and `PUT /fhir/RelatedPerson/:uuid`
//! (`spec/fhir` `FH7.266`–`FH7.270`): `FhirGenericRestController` (8.6.0),
//! then `FhirRelatedPersonService`, `ContactRelationService` and
//! `PersonService`: a person, linked to the patient's contact by a relation,
//! with its own contact's telecoms and addresses.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::records::{Numbered, take_turn};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::Asking;
use crate::fhir_generic_write::{
    Day, checked, codings, db_date, fhir_address, member, patient_uuid, safe_error, stored, string,
    uuid_text,
};
use crate::fhir_patient_write::{invalid, is_array, items, set};
use crate::fhir_related_person;
use crate::fhir_write::outcome;

/// The members `FHIRRelatedPerson` has, with those of `FHIRDomainResource`
/// and `FHIRResource` (`FH7.266`).
const MEMBERS: [&str; 20] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "active",
    "patient",
    "relationship",
    "name",
    "telecom",
    "gender",
    "birthDate",
    "address",
    "photo",
    "period",
    "communication",
];

/// The members whose constructor takes only a list (`FH7.266`).
const LISTS: [&str; 10] = [
    "identifier",
    "relationship",
    "name",
    "telecom",
    "address",
    "photo",
    "communication",
    "contained",
    "extension",
    "modifierExtension",
];

/// The role codes a relationship may be given in.
const ROLE_CODES: [&str; 2] = [
    "http://terminology.hl7.org/CodeSystem/v3-RoleCode",
    "http://terminology.hl7.org/CodeSystem/role-code",
];

/// An address as `parseFhirResource` reads it.
struct Address {
    line1: String,
    line2: String,
    city: String,
    state: String,
    postal_code: String,
    country: String,
    usage: String,
}

/// What `parseFhirResource` makes (`FH7.267`).
#[derive(Default)]
struct Parsed {
    puuid: Option<String>,
    relationship: Option<String>,
    first: Option<String>,
    middle: Option<String>,
    last: Option<String>,
    gender: Option<String>,
    birth: Option<Day>,
    active: Option<bool>,
    /// Each telecom's system, use and value.
    telecoms: Vec<(String, String, String)>,
    addresses: Vec<Address>,
}

/// A text member, not empty.
fn text_of(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

/// PHP's truthiness of a decoded value.
fn truthy(value: &Value) -> bool {
    !crate::fhir_patient_write::empty(Some(value))
}

/// `FhirRelatedPersonService::parseFhirResource` (`FH7.267`); what it throws.
fn parsed(body: &Value, fhir: &str) -> Result<Parsed, String> {
    let at = |key: &str| set(Some(body), key);
    let mut out = Parsed {
        puuid: string(at("patient"), "reference").and_then(|r| patient_uuid(r, fhir)),
        ..Parsed::default()
    };
    out.relationship = items(at("relationship")).into_iter().find_map(|concept| {
        codings(Some(concept)).into_iter().find_map(|coding| {
            let system = member(Some(coding), "system").and_then(Value::as_str)?;
            ROLE_CODES
                .contains(&system)
                .then(|| text_of(member(Some(coding), "code")))
                .flatten()
        })
    });
    let names = items(at("name"));
    let name = names
        .iter()
        .find(|n| is_array(n) && member(Some(n), "use") == Some(&json!("official")))
        .copied()
        .or_else(|| match at("name") {
            Some(Value::Array(list)) => list.first().filter(|n| is_array(n)),
            _ => None,
        });
    if let Some(name) = name {
        out.last = text_of(member(Some(name), "family"));
        if let Some(Value::Array(given)) = member(Some(name), "given") {
            out.first = text_of(given.first());
            out.middle = text_of(given.get(1));
        }
    }
    out.gender = text_of(at("gender"));
    out.birth = db_date(at("birthDate"), "RelatedPerson.birthDate")?;
    out.active = at("active").map(truthy);
    for telecom in items(at("telecom")) {
        let Some(value) = string(Some(telecom), "value") else {
            continue;
        };
        out.telecoms.push((
            string(Some(telecom), "system")
                .unwrap_or("phone")
                .to_owned(),
            string(Some(telecom), "use").unwrap_or("home").to_owned(),
            value.to_owned(),
        ));
    }
    for address in items(at("address")).into_iter().filter(|a| is_array(a)) {
        let lines = member(Some(address), "line");
        let line = |at: usize| match lines {
            Some(Value::Array(list)) => text_of(list.get(at)).unwrap_or_default(),
            _ => String::new(),
        };
        let part = |key: &str| string(Some(address), key).unwrap_or_default().to_owned();
        out.addresses.push(Address {
            line1: line(0),
            line2: line(1),
            city: part("city"),
            state: part("state"),
            postal_code: part("postalCode"),
            country: part("country"),
            usage: string(Some(address), "use").unwrap_or("home").to_owned(),
        });
    }
    Ok(out)
}

/// `unknownRelationshipMessage` (`FH7.268`): a code that is not an option
/// of `related_person_relationship`, with the options in order.
async fn unknown_relationship(
    conn: &mut PgConnection,
    code: &str,
) -> Result<Option<Response>, openemr_db::Error> {
    let options: Vec<String> = sqlx::query_scalar(
        "SELECT option_id FROM list_options WHERE list_id COLLATE openemr_ci = 'related_person_relationship' \
         ORDER BY seq, option_id",
    )
    .fetch_all(&mut *conn)
    .await?;
    if options.iter().any(|option| option == code) {
        return Ok(None);
    }
    let text = format!(
        "Unknown relationship code \"{code}\"; expected one of: {}",
        options.join(", ")
    );
    Ok(Some(invalid(&json!({ "relationship": text }))))
}

/// The patient's `pid`, from the uuid the body names.
async fn pid_of(conn: &mut PgConnection, puuid: &str) -> Result<Option<i64>, openemr_db::Error> {
    Ok(
        sqlx::query_scalar("SELECT pid::bigint FROM patient_data WHERE uuid = $1::uuid")
            .bind(puuid)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// `ContactService::getOrCreateForEntity`: the contact of a row, made
/// (its id from `sequences`) when there is none.
async fn contact_of(
    conn: &mut PgConnection,
    table: &str,
    id: i64,
) -> Result<i64, openemr_db::Error> {
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT id::bigint FROM contact WHERE foreign_table_name COLLATE openemr_ci = $1 \
         AND foreign_id = $2 ORDER BY foreign_table_name <> $1, id LIMIT 1",
    )
    .bind(table)
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(found) = found {
        return Ok(found);
    }
    let contact = openemr_db::encounters::next_number(conn).await?;
    sqlx::query("INSERT INTO contact (id, foreign_table_name, foreign_id) VALUES ($1, $2, $3)")
        .bind(contact)
        .bind(table)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    Ok(contact)
}

/// `writeTelecoms` and `writeAddresses` for the contact `contact`.
async fn write_contact_points(
    conn: &mut PgConnection,
    contact: i64,
    parsed: &Parsed,
) -> Result<(), openemr_db::Error> {
    for (system, usage, value) in &parsed.telecoms {
        sqlx::query(
            "INSERT INTO contact_telecom (contact_id, system, \"use\", value, status) \
             VALUES ($1, $2, $3, $4, 'A')",
        )
        .bind(contact)
        .bind(system)
        .bind(usage)
        .bind(value)
        .execute(&mut *conn)
        .await?;
    }
    for address in parsed
        .addresses
        .iter()
        .filter(|a| !a.line1.is_empty() || !a.city.is_empty())
    {
        take_turn(conn, Numbered::Addresses).await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO addresses (id, line1, line2, city, state, zip, country) \
             VALUES ((SELECT coalesce(max(id), 0) + 1 FROM addresses), $1, $2, $3, $4, $5, $6) \
             RETURNING id::bigint",
        )
        .bind(&address.line1)
        .bind(&address.line2)
        .bind(&address.city)
        .bind(&address.state)
        .bind(&address.postal_code)
        .bind(&address.country)
        .fetch_one(&mut *conn)
        .await?;
        sqlx::query(
            "INSERT INTO contact_address (contact_id, address_id, \"use\", type, status) \
             VALUES ($1, $2, $3, 'both', 'A')",
        )
        .bind(contact)
        .bind(id)
        .bind(&address.usage)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// The caller's user id (`authUserID`).
async fn caller_id(conn: &mut PgConnection, user: &str) -> Result<Option<i64>, openemr_db::Error> {
    Ok(
        sqlx::query_scalar("SELECT id::bigint FROM users WHERE username = $1")
            .bind(user)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// `PersonService::validatePerson`'s birth date check (`FH7.268`).
async fn birth_refused(
    conn: &mut PgConnection,
    birth: Option<&String>,
) -> Result<Option<Response>, openemr_db::Error> {
    let Some(birth) = birth else {
        return Ok(None);
    };
    let future: bool = sqlx::query_scalar("SELECT $1::date > LOCALTIMESTAMP")
        .bind(birth)
        .fetch_one(&mut *conn)
        .await?;
    Ok(future.then(|| invalid(&json!({ "birth_date": "Birth date cannot be in the future" }))))
}

/// The body checked and parsed; the `400` for what fails.
async fn read(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Result<(Parsed, Option<String>), Response>, openemr_db::Error> {
    if let Err(refused) = checked(body, ("RelatedPerson", &MEMBERS, &LISTS)) {
        return Ok(Err(refused));
    }
    let fhir = fhir_address(conn).await?;
    let Ok(mut parsed) = parsed(&Value::Object(body.clone()), &fhir) else {
        let text = "Invalid FHIR resource";
        return Ok(Err(safe_error(StatusCode::BAD_REQUEST, "invalid", text)));
    };
    let birth = match parsed.birth.take() {
        Some(day) => Some(stored(conn, day, false).await?),
        None => None,
    };
    Ok(Ok((parsed, birth)))
}

/// `POST /fhir/RelatedPerson` (`FH7.268`): the person and the relation,
/// answered with the person's uuid and the two ids.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    user: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let (parsed, birth) = match read(conn, body).await? {
        Ok(read) => read,
        Err(refused) => return Ok(refused),
    };
    let Some(puuid) = parsed.puuid.as_deref() else {
        let text = "FHIR RelatedPerson requires a resolvable Patient reference";
        return Ok(invalid(&json!({ "patient": text })));
    };
    let Some(pid) = pid_of(conn, puuid).await? else {
        let text = format!("Patient reference could not be resolved: {puuid}");
        return Ok(invalid(&json!({ "patient": text })));
    };
    let Some(relationship) = parsed.relationship.as_deref() else {
        return Ok(invalid(
            &json!({ "relationship": "relationship code is required" }),
        ));
    };
    if let Some(refused) = unknown_relationship(conn, relationship).await? {
        return Ok(refused);
    }
    if parsed.first.is_none() && parsed.last.is_none() {
        let text = "at least one of first_name/last_name is required";
        return Ok(invalid(&json!({ "name": text })));
    }
    if let Some(refused) = birth_refused(conn, birth.as_ref()).await? {
        return Ok(refused);
    }
    if let (Some(first), Some(last), Some(birth)) = (&parsed.first, &parsed.last, &birth) {
        let duplicate: Option<i64> = sqlx::query_scalar(
            "SELECT id::bigint FROM person WHERE first_name COLLATE openemr_ci = $1 \
             AND last_name COLLATE openemr_ci = $2 AND birth_date = $3::date LIMIT 1",
        )
        .bind(first)
        .bind(last)
        .bind(birth)
        .fetch_optional(&mut *conn)
        .await?;
        if let Some(id) = duplicate {
            let text = format!("Possible duplicate person found: ID {id}");
            return Ok(invalid(&json!({ "duplicate": text })));
        }
    }
    let by = caller_id(conn, user).await?;
    let person = openemr_db::encounters::next_number(conn).await?;
    let uuid = openemr_db::password::comb_uuid();
    sqlx::query(
        "INSERT INTO person (id, uuid, first_name, middle_name, last_name, gender, birth_date, \
           active, created_date, created_by, updated_date, updated_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7::date, 1, LOCALTIMESTAMP(0), $8, \
           LOCALTIMESTAMP(0), $8)",
    )
    .bind(person)
    .bind(uuid)
    .bind(parsed.first.clone().unwrap_or_default())
    .bind(parsed.middle.clone().unwrap_or_default())
    .bind(parsed.last.clone().unwrap_or_default())
    .bind(parsed.gender.clone().unwrap_or_default())
    .bind(&birth)
    .bind(by)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, \
           document_drive, mapped, created) \
         VALUES ($1, 'person', 'id', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
    )
    .bind(uuid)
    .execute(&mut *conn)
    .await?;
    let target = contact_of(conn, "person", person).await?;
    let owner = contact_of(conn, "patient_data", pid).await?;
    let relation = openemr_db::encounters::next_number(conn).await?;
    sqlx::query(
        "INSERT INTO contact_relation (id, contact_id, target_table, target_id, relationship, \
           active, contact_priority, is_primary_contact, is_emergency_contact, \
           can_make_medical_decisions, can_receive_medical_info) \
         VALUES ($1, $2, 'person', $3, $4, $5, 1, 0, 0, 0, 0)",
    )
    .bind(relation)
    .bind(owner)
    .bind(person)
    .bind(relationship)
    .bind(i16::from(parsed.active.unwrap_or(true)))
    .execute(&mut *conn)
    .await?;
    write_contact_points(conn, target, &parsed).await?;
    let made = json!({ "uuid": uuid.to_string(), "person_id": person, "relation_id": relation });
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

/// The relation's code and activity as the body gives them, and the
/// person's telecoms and addresses replaced (`FH7.269`).
async fn change_relation(
    conn: &mut PgConnection,
    (person, owner): (i64, i64),
    parsed: &Parsed,
) -> Result<(), openemr_db::Error> {
    let target = contact_of(conn, "person", person).await?;
    if let Some(relationship) = &parsed.relationship {
        sqlx::query(
            "UPDATE contact_relation SET relationship = $1 \
             WHERE target_table COLLATE openemr_ci = 'person' \
               AND target_id = $2 AND contact_id = $3",
        )
        .bind(relationship)
        .bind(person)
        .bind(owner)
        .execute(&mut *conn)
        .await?;
    }
    if let Some(active) = parsed.active {
        sqlx::query(
            "UPDATE contact_relation SET active = $1 \
             WHERE target_table COLLATE openemr_ci = 'person' \
               AND target_id = $2 AND contact_id = $3",
        )
        .bind(i16::from(active))
        .bind(person)
        .bind(owner)
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query("DELETE FROM contact_telecom WHERE contact_id = $1")
        .bind(target)
        .execute(&mut *conn)
        .await?;
    let gone: Vec<i64> = sqlx::query_scalar(
        "DELETE FROM contact_address WHERE contact_id = $1 RETURNING address_id::bigint",
    )
    .bind(target)
    .fetch_all(&mut *conn)
    .await?;
    sqlx::query("DELETE FROM addresses WHERE id = ANY($1)")
        .bind(&gone)
        .execute(&mut *conn)
        .await?;
    write_contact_points(conn, target, parsed).await?;
    Ok(())
}

/// `PUT /fhir/RelatedPerson/:uuid` (`FH7.269`, `FH7.270`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn update(
    conn: &mut PgConnection,
    user: &str,
    id: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    match body.get("id") {
        None | Some(Value::Null) => {}
        Some(Value::String(same)) if same == id => {}
        Some(_) => {
            let text = "id in URL must match id in resource body";
            return Ok(outcome(StatusCode::BAD_REQUEST, "error", "invalid", text));
        }
    }
    let (parsed, birth) = match read(conn, body).await? {
        Ok(read) => read,
        Err(refused) => return Ok(refused),
    };
    let Some(puuid) = parsed.puuid.as_deref() else {
        let text = "FHIR RelatedPerson PUT requires a patient reference identifying which patient owns this relationship";
        return Ok(invalid(&json!({ "patient": text })));
    };
    let Some(pid) = pid_of(conn, puuid).await? else {
        let text = format!("Patient reference could not be resolved: {puuid}");
        return Ok(invalid(&json!({ "patient": text })));
    };
    if !uuid_text(id) {
        return Ok(invalid(&json!({ "uuid": "invalid uuid format" })));
    }
    if let Some(relationship) = parsed.relationship.as_deref()
        && let Some(refused) = unknown_relationship(conn, relationship).await?
    {
        return Ok(refused);
    }
    let not_found = || invalid(&json!({ "uuid": "RelatedPerson not found" }));
    let person: Option<i64> =
        sqlx::query_scalar("SELECT id::bigint FROM person WHERE uuid = $1::uuid")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
    let Some(person) = person else {
        return Ok(not_found());
    };
    let owner = contact_of(conn, "patient_data", pid).await?;
    let related: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM contact_relation WHERE target_table COLLATE openemr_ci = 'person' \
           AND target_id = $1 AND contact_id = $2)",
    )
    .bind(person)
    .bind(owner)
    .fetch_one(&mut *conn)
    .await?;
    if !related {
        return Ok(not_found());
    }
    let person_given = parsed.first.is_some()
        || parsed.last.is_some()
        || parsed.middle.is_some()
        || parsed.gender.is_some()
        || birth.is_some();
    if person_given {
        if parsed.first.is_none() && parsed.last.is_none() {
            let text = "Either first name or last name is required";
            return Ok(invalid(&json!({ "name": text })));
        }
        if let Some(refused) = birth_refused(conn, birth.as_ref()).await? {
            return Ok(refused);
        }
        let by = caller_id(conn, user).await?;
        sqlx::query(
            "UPDATE person SET first_name = coalesce($1, first_name), \
               middle_name = coalesce($2, middle_name), last_name = coalesce($3, last_name), \
               gender = coalesce($4, gender), birth_date = coalesce($5::date, birth_date), \
               updated_date = LOCALTIMESTAMP(0), updated_by = coalesce($6, created_by) \
             WHERE id = $7",
        )
        .bind(&parsed.first)
        .bind(&parsed.middle)
        .bind(&parsed.last)
        .bind(&parsed.gender)
        .bind(&birth)
        .bind(by)
        .bind(person)
        .execute(&mut *conn)
        .await?;
    }
    change_relation(conn, (person, owner), &parsed).await?;
    fhir_related_person::one(conn, id, Asking::Staff(user)).await
}

#[cfg(test)]
mod tests {
    use super::parsed;
    use serde_json::json;

    const FHIR: &str = "https://emr.example/apis/default/fhir";

    #[test]
    fn a_relation_reads_its_code_name_and_contact_points() {
        let body = json!({
            "patient": { "reference": "Patient/00000000-0000-4000-8000-000000009801" },
            "relationship": [
                { "coding": [{ "system": "http://x", "code": "NO" }] },
                { "coding": [{ "system": "http://terminology.hl7.org/CodeSystem/v3-RoleCode", "code": "MTH" }] },
            ],
            "name": [{ "family": "Zz", "given": ["Ann", "B"] }],
            "active": 0,
            "telecom": [{ "value": "555" }, { "system": "email" }],
            "address": [{ "line": ["1 A"], "city": "C" }, "x"],
        });
        let read = parsed(&body, FHIR).expect("parsed");
        assert_eq!(read.relationship.as_deref(), Some("MTH"));
        assert_eq!(
            (
                read.first.as_deref(),
                read.middle.as_deref(),
                read.last.as_deref()
            ),
            (Some("Ann"), Some("B"), Some("Zz"))
        );
        assert_eq!(read.active, Some(false));
        assert_eq!(
            read.telecoms,
            vec![("phone".to_owned(), "home".to_owned(), "555".to_owned())]
        );
        assert_eq!(read.addresses.len(), 1);
        assert_eq!(read.addresses[0].usage, "home");
    }
}
