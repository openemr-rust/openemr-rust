//! `POST /fhir/Immunization` and `PUT /fhir/Immunization/:uuid`
//! (`spec/fhir` `FH7.229`–`FH7.234`): `FhirGenericRestController` (8.6.0),
//! then `FhirImmunizationService::parseFhirResource`, `DoseUnit` and
//! `ImmunizationService`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::server_error;
use crate::api_validate::{Chain, Pattern, Rule, is_numeric, validate};
use crate::fhir_encounter::Asking;
use crate::fhir_generic_write::{
    Day, attributed, checked, fhir_address, first_code, outcome_internal, patient_uuid,
    reference_uuid, safe_error, stored, string, uuid_text,
};
use crate::fhir_immunization::{self, ucum};
use crate::fhir_patient_write::{empty, invalid, is_array, items, set, text};
use crate::fhir_write::outcome;

/// The members `FHIRImmunization` has, with those of `FHIRDomainResource`
/// and `FHIRResource` (`FH7.229`).
const MEMBERS: [&str; 37] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "status",
    "statusReason",
    "vaccineCode",
    "patient",
    "encounter",
    "occurrenceDateTime",
    "occurrenceString",
    "recorded",
    "primarySource",
    "reportOrigin",
    "location",
    "manufacturer",
    "lotNumber",
    "expirationDate",
    "site",
    "route",
    "doseQuantity",
    "performer",
    "note",
    "reasonCode",
    "reasonReference",
    "isSubpotent",
    "subpotentReason",
    "education",
    "programEligibility",
    "fundingSource",
    "reaction",
    "protocolApplied",
];

/// The members whose constructor takes only a list (`FH7.229`).
const LISTS: [&str; 13] = [
    "identifier",
    "performer",
    "note",
    "reasonCode",
    "reasonReference",
    "subpotentReason",
    "education",
    "programEligibility",
    "reaction",
    "protocolApplied",
    "contained",
    "extension",
    "modifierExtension",
];

/// The `immunizations` columns `parseFhirResource` may fill.
const COLUMNS: [&str; 16] = [
    "patient_id",
    "cvx_code",
    "administered_date",
    "completion_status",
    "added_erroneously",
    "refusal_reason",
    "lot_number",
    "expiration_date",
    "administration_site",
    "amount_administered",
    "amount_administered_unit",
    "note",
    "administered_by_id",
    "encounter_id",
    "create_date",
    "information_source",
];

/// What `parseFhirResource` reads before it asks the database.
#[derive(Default)]
struct Parsed {
    data: Map<String, Value>,
    patient: Option<String>,
    given: Option<Day>,
    expires: Option<Day>,
    recorded: Option<Day>,
    /// The dose's system, code and unit text, when a unit was sent.
    unit: Option<(String, Option<String>, Option<String>)>,
    performer: Option<String>,
    encounter: Option<String>,
}

/// PHP's truthiness of a decoded value.
fn truthy(value: &Value) -> bool {
    !empty(Some(value))
}

/// `FhirImmunizationService::referenceUuid`: the uuid of a reference of
/// `kind`, when it is one.
fn reference_of(reference: Option<&Value>, kind: &str, fhir: &str) -> Option<String> {
    string(reference, "reference")
        .and_then(|r| reference_uuid(r, kind, fhir))
        .filter(|uuid| uuid_text(uuid))
}

/// `parseFhirResource` up to its first query (`FH7.230`); what it throws.
fn parsed(body: &Value, fhir: &str) -> Result<Parsed, String> {
    let at = |key: &str| set(Some(body), key);
    let mut out = Parsed {
        patient: string(at("patient"), "reference").and_then(|r| patient_uuid(r, fhir)),
        ..Parsed::default()
    };
    let data = &mut out.data;
    if let Some(cvx) = first_code(at("vaccineCode")) {
        data.insert("cvx_code".to_owned(), json!(cvx));
    }
    out.given = crate::fhir_generic_write::db_date(
        at("occurrenceDateTime"),
        "Immunization.occurrenceDateTime",
    )?;
    if let Some(Value::String(status)) = at("status") {
        let (completion, erroneous) = match status.as_str() {
            "completed" => (Some("Completed"), Some("0")),
            "entered-in-error" => (None, Some("1")),
            "not-done" => (Some("Refused"), Some("0")),
            _ => (None, None),
        };
        if let Some(completion) = completion {
            data.insert("completion_status".to_owned(), json!(completion));
        }
        if let Some(erroneous) = erroneous {
            data.insert("added_erroneously".to_owned(), json!(erroneous));
        }
    }
    if let Some(reason) = first_code(at("statusReason")) {
        data.insert("refusal_reason".to_owned(), json!(reason));
    }
    if let Some(Value::String(lot)) = at("lotNumber")
        && !lot.is_empty()
    {
        data.insert("lot_number".to_owned(), json!(lot));
    }
    out.expires =
        crate::fhir_generic_write::db_date(at("expirationDate"), "Immunization.expirationDate")?;
    if let Some(site) = first_code(at("site")) {
        data.insert("administration_site".to_owned(), json!(site));
    }
    let dose = at("doseQuantity").filter(|d| is_array(d));
    let amount = dose.and_then(|d| set(Some(d), "value"));
    if let Some(amount) = amount
        && match amount {
            Value::Number(n) => n.as_f64() != Some(0.0),
            Value::String(s) => is_numeric(s) && s.trim().parse::<f64>().ok() != Some(0.0),
            _ => false,
        }
    {
        data.insert("amount_administered".to_owned(), json!(text(Some(amount))));
    }
    let member = |key: &str| match dose.and_then(|d| set(Some(d), key)) {
        Some(Value::String(s)) => Some(s.clone()),
        _ => None,
    };
    let (system, code, unit) = (member("system"), member("code"), member("unit"));
    let sent = code
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .or_else(|| unit.as_deref().map(str::trim))
        .unwrap_or_default();
    if !sent.is_empty() {
        out.unit = Some((system.unwrap_or_default().trim().to_owned(), code, unit));
    }
    if let Some(note) = items(at("note")).first().copied().filter(|n| is_array(n))
        && let Some(text) = string(Some(note), "text")
    {
        data.insert("note".to_owned(), json!(text));
    }
    out.performer = items(at("performer")).into_iter().find_map(|performer| {
        let actor = set(Some(performer), "actor");
        reference_of(actor, "Practitioner", fhir)
    });
    out.encounter = reference_of(at("encounter"), "Encounter", fhir);
    out.recorded = crate::fhir_generic_write::db_date(at("recorded"), "Immunization.recorded")?;
    if let Some(primary) = at("primarySource") {
        let source = if truthy(primary) {
            "new_immunization_record"
        } else {
            "other_provider"
        };
        data.insert("information_source".to_owned(), json!(source));
    }
    Ok(out)
}

/// PHP's `trim`: ASCII space, tab, newline, carriage return, vertical tab and NUL.
fn php_trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\x0b', '\0'])
}

/// `DoseUnit::optionFor` (`FH7.231`) over the active `drug_units` with a
/// title, matched by the UCUM codes `FH7.68` knows.
fn dose_option(
    (system, code, unit): (&str, Option<&str>, Option<&str>),
    options: &[(String, String)],
) -> Option<String> {
    let system = php_trim(system);
    let code = php_trim(code.unwrap_or_default());
    let unit = php_trim(unit.unwrap_or_default());
    let ucum_of = |title: &str| {
        if is_numeric(title.trim()) {
            None
        } else {
            ucum(title.trim())
        }
    };
    if !code.is_empty() {
        if !system.is_empty() && system != "http://unitsofmeasure.org" {
            return None;
        }
        return options
            .iter()
            .find(|(_, title)| title == code || ucum_of(title) == Some(code))
            .map(|(id, _)| id.clone());
    }
    if unit.is_empty() {
        return None;
    }
    options
        .iter()
        .find(|(_, title)| {
            php_trim(title).eq_ignore_ascii_case(unit) || ucum_of(title) == Some(unit)
        })
        .map(|(id, _)| id.clone())
}

/// The record `parseFhirResource` makes of `body` for `caller`; else the
/// `400` for what it throws, or for a dose unit the list lacks
/// (`FH7.230`, `FH7.231`).
async fn record(
    conn: &mut PgConnection,
    caller: &str,
    body: &Map<String, Value>,
) -> Result<Result<Map<String, Value>, Response>, openemr_db::Error> {
    let refused = || safe_error(StatusCode::BAD_REQUEST, "invalid", "Invalid FHIR resource");
    let fhir = fhir_address(conn).await?;
    let Ok(parsed) = parsed(&Value::Object(body.clone()), &fhir) else {
        return Ok(Err(refused()));
    };
    let mut data = parsed.data;
    if let Some(puuid) = parsed.patient {
        let pid: Option<i64> =
            sqlx::query_scalar("SELECT pid::bigint FROM patient_data WHERE uuid = $1::uuid")
                .bind(puuid)
                .fetch_optional(&mut *conn)
                .await?;
        if let Some(pid) = pid {
            data.insert("patient_id".to_owned(), json!(pid.to_string()));
        }
    }
    for (column, day) in [
        ("administered_date", parsed.given),
        ("expiration_date", parsed.expires),
    ] {
        if let Some(day) = day {
            let local = stored(conn, day, false).await?;
            data.insert(column.to_owned(), json!(local));
        }
    }
    let mut unknown = None;
    if let Some((system, code, unit)) = &parsed.unit {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT option_id, title FROM list_options \
             WHERE list_id COLLATE openemr_ci = 'drug_units' AND activity = 1 \
             ORDER BY seq, list_id COLLATE openemr_ci, option_id COLLATE openemr_ci",
        )
        .fetch_all(&mut *conn)
        .await?;
        let mut options: Vec<(String, String)> = Vec::with_capacity(rows.len());
        for (id, title) in rows {
            if php_trim(&title).is_empty() {
                continue;
            }
            if let Some((_, existing)) = options.iter_mut().find(|(seen, _)| *seen == id) {
                *existing = title;
            } else {
                options.push((id, title));
            }
        }
        if let Some(id) = dose_option((system, code.as_deref(), unit.as_deref()), &options) {
            data.insert("amount_administered_unit".to_owned(), json!(id));
        } else {
            let code = code.as_deref().unwrap_or_default().trim();
            let sent = if code.is_empty() {
                unit.as_deref().unwrap_or_default().trim()
            } else {
                code
            };
            let elsewhere =
                !code.is_empty() && !system.is_empty() && system != "http://unitsofmeasure.org";
            let from = if elsewhere {
                format!(" from system {system}")
            } else {
                String::new()
            };
            unknown = Some(format!("\"{sent}\"{from}"));
        }
    }
    if let Some(performer) = parsed.performer {
        let Some(id) = attributed(conn, caller, &performer).await? else {
            return Ok(Err(refused()));
        };
        data.insert("administered_by_id".to_owned(), json!(id.to_string()));
    }
    if let Some(encounter) = parsed.encounter {
        let number: Option<i64> = sqlx::query_scalar(
            "SELECT encounter::bigint FROM form_encounter WHERE uuid = $1::uuid",
        )
        .bind(encounter)
        .fetch_optional(&mut *conn)
        .await?
        .flatten();
        if let Some(number) = number {
            data.insert("encounter_id".to_owned(), json!(number.to_string()));
        }
    }
    if let Some(day) = parsed.recorded {
        let local = stored(conn, day, true).await?;
        data.insert("create_date".to_owned(), json!(local));
    }
    if let Some(unit) = unknown {
        let text = format!(
            "Immunization.doseQuantity unit {unit} names no unit in the Drug Units list; send one of its units as a UCUM code (mL, ug, g) or by name with no code"
        );
        return Ok(Err(invalid(&json!({ "doseQuantity": text }))));
    }
    Ok(Ok(data))
}

/// `ImmunizationValidator`'s chains; `update` makes each optional and
/// checks the uuid, `listed` whether it names an immunization.
fn chains(update: bool, listed: bool) -> Vec<Chain> {
    use Pattern::{LotNumber, PositiveInteger, UpToFourDigits};
    use Rule::{Between, Callback, Date, LengthBetween, Numeric, Regex};
    let length = || vec![LengthBetween(1, 255)];
    let mut out = vec![
        Chain::required("patient_id", vec![Regex(PositiveInteger)]),
        Chain::required("cvx_code", vec![Regex(UpToFourDigits)]),
        Chain::required("administered_date", vec![Date]),
        Chain::optional("completion_status", length()),
        Chain::optional("manufacturer", length()),
        Chain::optional("lot_number", vec![Regex(LotNumber)]),
        Chain::optional("administered_by_id", vec![Regex(PositiveInteger)]),
        Chain::optional("note", vec![]),
        Chain::optional("route", length()),
        Chain::optional("administration_site", length()),
        Chain::optional("amount_administered", vec![Numeric, Between(0, 50)]),
        Chain::optional("amount_administered_unit", length()),
        Chain::optional("expiration_date", vec![Date]),
        Chain::optional("refusal_reason", length()),
        Chain::optional("information_source", length()),
    ];
    if update {
        for chain in &mut out {
            chain.required = false;
        }
        out.push(
            Chain::required("uuid", vec![Callback(listed), Rule::Uuid]).named("Immunization UUID"),
        );
    }
    out
}

/// `encounterOwnershipError`: an encounter that is not the patient's.
async fn foreign_encounter(
    conn: &mut PgConnection,
    data: &Map<String, Value>,
    pid: i64,
) -> Result<Option<Response>, openemr_db::Error> {
    let Some(Value::String(number)) = data.get("encounter_id") else {
        return Ok(None);
    };
    let owner: Option<i64> =
        sqlx::query_scalar("SELECT pid::bigint FROM form_encounter WHERE encounter = $1::bigint")
            .bind(number)
            .fetch_optional(&mut *conn)
            .await?
            .flatten();
    if owner == Some(pid) {
        return Ok(None);
    }
    let text = "Encounter reference does not belong to this patient";
    Ok(Some(invalid(&json!({ "encounter": text }))))
}

/// The columns and values `buildInsertColumns` or `buildUpdateColumns`
/// make of the record.
fn columns(data: &Map<String, Value>, update: bool) -> Vec<(&'static str, String)> {
    COLUMNS
        .iter()
        .filter(|column| !(update && **column == "patient_id"))
        .filter_map(|column| match data.get(*column) {
            Some(Value::String(value)) => Some((*column, value.clone())),
            _ => None,
        })
        .collect()
}

/// `POST /fhir/Immunization` (`FH7.232`): an immunization, answered with
/// its id and uuid.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    caller: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    if let Err(refused) = checked(body, ("Immunization", &MEMBERS, &LISTS)) {
        return Ok(refused);
    }
    let data = match record(conn, caller, body).await? {
        Ok(data) => data,
        Err(refused) => return Ok(refused),
    };
    if data.is_empty() {
        return Ok(invalid(&json!({ "data": "Invalid Data" })));
    }
    let Ok(messages) = validate(&chains(false, false), &data) else {
        return Ok(server_error());
    };
    if !messages.is_empty() {
        return Ok(invalid(&Value::Object(messages)));
    }
    let pid: i64 = text(data.get("patient_id")).parse().unwrap_or_default();
    if let Some(refused) = foreign_encounter(conn, &data, pid).await? {
        return Ok(refused);
    }
    // OpenEMR also sets `create_date=NOW()`, so a recorded time names
    // the column twice and the insert fails.
    if data.contains_key("create_date") {
        return Ok(outcome_internal());
    }
    let (now, _) = openemr_db::patients::now(conn).await?;
    // OpenEMR leaves `update_date` to MySQL, which stores the zero date;
    // a PostgreSQL timestamp has none, so it is when the row was made.
    let mut values: Vec<(&'static str, Option<String>)> = vec![
        ("create_date", Some(now.clone())),
        ("update_date", Some(now)),
    ];
    values.extend(columns(&data, false).into_iter().map(|(c, v)| (c, Some(v))));
    let (id, uuid) = records::insert(conn, Table::Immunizations, &values).await?;
    let made = json!({ "id": id, "uuid": uuid.to_string() });
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

/// `PUT /fhir/Immunization/:uuid` (`FH7.233`, `FH7.234`): the
/// immunization changed, answered as `GET` reads it.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn update(
    conn: &mut PgConnection,
    caller: &str,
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
    if let Err(refused) = checked(body, ("Immunization", &MEMBERS, &LISTS)) {
        return Ok(refused);
    }
    let mut data = match record(conn, caller, body).await? {
        Ok(data) => data,
        Err(refused) => return Ok(refused),
    };
    if !data.contains_key("patient_id") {
        let text = "Immunization.patient is required and must reference a known patient";
        return Ok(invalid(&json!({ "patient": text })));
    }
    data.insert("uuid".to_owned(), json!(id));
    let shot = Uuid::parse_str(id).ok();
    let listed = match shot {
        Some(uuid) => records::uuid_exists(conn, Table::Immunizations, uuid).await?,
        None => false,
    };
    let Ok(messages) = validate(&chains(true, listed), &data) else {
        return Ok(server_error());
    };
    if !messages.is_empty() {
        return Ok(invalid(&Value::Object(messages)));
    }
    let not_found = || invalid(&json!({ "uuid": "Immunization not found" }));
    let Some(shot) = shot else {
        return Ok(not_found());
    };
    let owner: Option<i64> =
        sqlx::query_scalar("SELECT patient_id::bigint FROM immunizations WHERE uuid = $1")
            .bind(shot)
            .fetch_optional(&mut *conn)
            .await?
            .flatten();
    let pid: i64 = text(data.get("patient_id")).parse().unwrap_or_default();
    let Some(owner) = owner.filter(|owner| *owner == pid) else {
        return Ok(not_found());
    };
    if let Some(refused) = foreign_encounter(conn, &data, owner).await? {
        return Ok(refused);
    }
    let values = columns(&data, true);
    if values.is_empty() {
        let text = "No updatable Immunization fields were supplied";
        return Ok(invalid(&json!({ "data": text })));
    }
    records::update_by_uuid(conn, Table::Immunizations, &values, shot).await?;
    fhir_immunization::one(conn, id, Asking::Staff(caller)).await
}

#[cfg(test)]
mod tests {
    use super::{dose_option, parsed};
    use serde_json::json;

    const FHIR: &str = "https://emr.example/apis/default/fhir";

    #[test]
    fn dose_units_are_found_by_code_or_name() {
        let options: Vec<(String, String)> =
            [("1", "mg"), ("7", "mcg"), ("8", "grams"), ("9", "mL")]
                .iter()
                .map(|(id, title)| ((*id).to_owned(), (*title).to_owned()))
                .collect();
        let ucum = "http://unitsofmeasure.org";
        assert_eq!(
            dose_option((ucum, Some("ug"), None), &options).as_deref(),
            Some("7")
        );
        assert_eq!(
            dose_option(("", Some("mL"), None), &options).as_deref(),
            Some("9")
        );
        assert_eq!(dose_option(("http://x", Some("mL"), None), &options), None);
        assert_eq!(
            dose_option(("", None, Some(" GRAMS ")), &options).as_deref(),
            Some("8")
        );
        assert_eq!(
            dose_option(("", None, Some("g")), &options).as_deref(),
            Some("8")
        );
        assert_eq!(dose_option(("", None, Some("drops")), &options), None);
    }

    #[test]
    fn the_record_is_what_parse_fhir_resource_reads() {
        let body = json!({
            "resourceType": "Immunization",
            "status": "not-done",
            "statusReason": { "coding": [{ "code": "PATOBJ" }] },
            "vaccineCode": { "coding": [{ "code": "207" }] },
            "lotNumber": "L-1",
            "site": { "coding": [{ "code": "LA" }] },
            "doseQuantity": { "value": "0.5", "unit": "mL" },
            "note": [{ "text": "Left arm" }],
            "primarySource": "false",
        });
        let read = parsed(&body, FHIR).expect("parsed");
        assert_eq!(
            serde_json::Value::Object(read.data),
            json!({
                "cvx_code": "207",
                "completion_status": "Refused",
                "added_erroneously": "0",
                "refusal_reason": "PATOBJ",
                "lot_number": "L-1",
                "administration_site": "LA",
                "amount_administered": "0.5",
                "note": "Left arm",
                "information_source": "new_immunization_record",
            })
        );
        assert!(read.unit.is_some());
    }
}
