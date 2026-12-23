//! The FHIR `MedicationRequest` resource (`fhir:FH7.55`–`FH7.58`), as
//! OpenEMR's `FhirMedicationRequestService` builds it from the prescription
//! the standard API also answers (`AP6.81`).

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::codes;
use openemr_db::prescriptions;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_allergy::{a_coding, parsed};
use crate::fhir_encounter::{Asking, coding, given, instant};
use crate::fhir_immunization::ucum;
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, full_uuid, not_a_uuid, refused,
};

const RXNORM: &str = "http://www.nlm.nih.gov/research/umls/rxnorm";

/// A relative reference with its type.
fn reference(kind: &str, id: &str) -> Value {
    json!({ "reference": format!("{kind}/{id}"), "type": kind })
}

/// The codes of `list`, each with its description or `otherwise`; a code with
/// no type takes the system `bare`.
async fn described(
    conn: &mut PgConnection,
    list: &str,
    bare: Option<&str>,
    otherwise: Option<&str>,
) -> Result<Vec<Value>, openemr_db::Error> {
    let mut out = Vec::new();
    for (system, code, text) in parsed(list) {
        let found = codes::lookup_description(conn, text).await?;
        let display = Some(found.as_str()).filter(|d| !d.is_empty()).or(otherwise);
        out.push(a_coding(system.or(bare), code, display));
    }
    Ok(out)
}

/// The medication: its `RxNorm` code, or else its name.
async fn medication(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
) -> Result<Option<Value>, openemr_db::Error> {
    let name = given(record, "drug");
    if let Some(list) = given(record, "rxnorm_drugcode") {
        let codings = described(conn, list, Some(RXNORM), name).await?;
        if !codings.is_empty() {
            return Ok(Some(json!({ "coding": codings })));
        }
    }
    Ok(name.map(|name| json!({ "text": name })))
}

/// A number written as one, whole or not.
fn number(text: &str) -> Option<Value> {
    let text = text.trim();
    text.parse::<i64>().map(Value::from).ok().or_else(|| {
        let value = text.parse::<f64>().ok().filter(|n| n.is_finite())?;
        serde_json::Number::from_f64(value).map(Value::Number)
    })
}

/// A quantity of `value` in the record's unit.
fn quantity(record: &Map<String, Value>, value: &str) -> Option<Value> {
    let mut out = json!({ "value": number(value)? });
    if let Some(unit) = given(record, "unit_title").map(str::trim) {
        out["unit"] = json!(unit);
        if let Some(code) = ucum(unit) {
            out["system"] = json!("http://unitsofmeasure.org");
            out["code"] = json!(code);
        }
    }
    Some(out)
}

/// The display of a timing abbreviation, as its code system writes it.
fn timing_display(code: &str) -> Option<&str> {
    Some(match code {
        "AM" | "BID" | "PM" | "Q4H" | "Q6H" | "QD" | "QID" | "TID" => code,
        "MO" => "monthly",
        "Q1H" => "every hour",
        "Q3H" => "every 3 hours",
        "Q8H" => "every 8 hours",
        _ => return None,
    })
}

fn timing(record: &Map<String, Value>) -> Option<Value> {
    let text = given(record, "interval_notes");
    let code = match given(record, "interval_codes") {
        Some(code) => {
            let system = "http://terminology.hl7.org/CodeSystem/v3-GTSAbbreviation";
            let mut concept = json!({ "coding": [coding(system, code, timing_display(code))] });
            if let Some(text) = text.or_else(|| given(record, "interval_title")) {
                concept["text"] = json!(text);
            }
            concept
        }
        None => json!({ "text": text? }),
    };
    Some(json!({ "code": code }))
}

/// How to take it (`FH7.56`, `FH7.57`).
pub(crate) async fn dosage(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
) -> Result<Option<Value>, openemr_db::Error> {
    let mut out = Map::new();
    let text = given(record, "drug_dosage_instructions").or_else(|| given(record, "dosage"));
    if let Some(text) = text.filter(|t| number(t).is_none()) {
        out.insert("text".to_owned(), json!(text));
    }
    if let Some(timing) = timing(record) {
        out.insert("timing".to_owned(), timing);
    }
    let title = given(record, "route_title");
    let codings = match given(record, "route_codes") {
        Some(list) => described(conn, list, None, title).await?,
        None => Vec::new(),
    };
    if title.is_some() || !codings.is_empty() {
        let mut route = json!({});
        if !codings.is_empty() {
            route["coding"] = Value::Array(codings);
        }
        if let Some(title) = title {
            route["text"] = json!(title);
        }
        out.insert("route".to_owned(), route);
    }
    if let Some(dose) = given(record, "prescription_drug_size").and_then(|v| quantity(record, v)) {
        out.insert("doseAndRate".to_owned(), json!([{ "doseQuantity": dose }]));
    }
    Ok((!out.is_empty()).then(|| json!([out])))
}

/// A coded part of the adherence extension: the code of `list` with `title`,
/// or data-absent `unknown`.
fn adherence_part(url: &str, list: Option<&str>, title: Option<&str>) -> Value {
    let found = title.and_then(|title| {
        let (system, code, _) = *parsed(list?).first()?;
        Some(a_coding(system, code, Some(title)))
    });
    let coding = found.unwrap_or_else(|| {
        let absent = "http://terminology.hl7.org/CodeSystem/data-absent-reason";
        coding(absent, "unknown", Some("Unknown"))
    });
    json!({ "url": url, "valueCodeableConcept": { "coding": [coding] } })
}

fn adherence(record: &Map<String, Value>, offset: &str) -> Option<Value> {
    given(record, "medication_adherence")?;
    let asserted = given(record, "medication_adherence_date_asserted")?;
    let source = given(record, "medication_adherence_information_source")?;
    Some(json!([{
        "url": "http://hl7.org/fhir/us/core/StructureDefinition/us-core-medication-adherence",
        "extension": [
            adherence_part(
                "medicationAdherence",
                given(record, "medication_adherence_codes"),
                given(record, "medication_adherence_title"),
            ),
            { "url": "dateAsserted", "valueDateTime": instant(asserted, offset) },
            adherence_part(
                "informationSource",
                Some(source),
                given(record, "medication_adherence_information_source_title"),
            ),
        ],
    }]))
}

fn category(record: &Map<String, Value>) -> Value {
    let prescribed = given(record, "source_table") == Some("prescriptions");
    let (code, text) =
        given(record, "category").map_or(("community", Some("Home/Community")), |code| {
            let standing = prescribed.then_some("Home/Community");
            (code, given(record, "category_title").or(standing))
        });
    let display = match code {
        "inpatient" => Some("Inpatient"),
        "outpatient" => Some("Outpatient"),
        "community" => Some("Community"),
        "discharge" => Some("Discharge"),
        _ => None,
    };
    let system = "http://terminology.hl7.org/CodeSystem/medicationrequest-category";
    let mut concept = json!({ "coding": [coding(system, code, display)] });
    if let Some(text) = text {
        concept["text"] = json!(text);
    }
    json!([concept])
}

/// The parts read from the record alone (`FH7.56`); `entity` is the primary
/// business entity.
fn resource(record: &Map<String, Value>, entity: Option<Uuid>, offset: &str) -> Value {
    let intent = given(record, "intent").filter(|i| {
        [
            "proposal",
            "plan",
            "order",
            "original-order",
            "reflex-order",
            "filler-order",
            "instance-order",
            "option",
        ]
        .contains(i)
    });
    let mut out = json!({
        "resourceType": "MedicationRequest",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1" },
        "status": given(record, "status").unwrap_or("unknown"),
        "intent": intent.unwrap_or("plan"),
        "category": category(record),
    });
    if let Some(updated) = given(record, "date_modified") {
        out["meta"]["lastUpdated"] = json!(instant(updated, offset));
    }
    if let Some(authored) = given(record, "date_added") {
        out["authoredOn"] = json!(instant(authored, offset));
    }
    let entity = entity.map(|id| reference("Organization", &id.to_string()));
    let by_user = |key| given(record, key).map(|id| reference("Practitioner", id));
    for (member, value) in [
        (
            "subject",
            given(record, "puuid").map(|id| reference("Patient", id)),
        ),
        (
            "encounter",
            given(record, "euuid").map(|id| reference("Encounter", id)),
        ),
        ("requester", by_user("pruuid").or_else(|| entity.clone())),
        (
            "reportedReference",
            by_user("reporting_source_uuid").or(entity),
        ),
    ] {
        if let Some(value) = value {
            out[member] = value;
        }
    }
    if let Some(note) = given(record, "note") {
        out["note"] = json!([{ "text": note }]);
    }
    if let Some(extension) = adherence(record, offset) {
        out["extension"] = extension;
    }
    out
}

/// The whole resource: with the medication, reason, dosage and dispensing.
async fn built(
    conn: &mut PgConnection,
    mut record: Map<String, Value>,
    entity: Option<Uuid>,
    offset: &str,
) -> Result<Value, openemr_db::Error> {
    let mut refills = None;
    if let Some(uuid) = given(&record, "uuid").and_then(full_uuid) {
        let (stored, unentered) = prescriptions::beyond(conn, uuid).await?;
        refills = stored;
        if unentered {
            record.remove("pruuid");
        }
    }
    let mut out = resource(&record, entity, offset);
    if let Some(medication) = medication(conn, &record).await? {
        out["medicationCodeableConcept"] = medication;
    }
    if let Some(list) = given(&record, "diagnosis") {
        let codings = described(conn, list, None, None).await?;
        if !codings.is_empty() {
            out["reasonCode"] = json!([{ "coding": codings }]);
        }
    }
    if let Some(dosage) = dosage(conn, &record).await? {
        out["dosageInstruction"] = dosage;
    }
    let mut dispense = json!({ "numberOfRepeatsAllowed": refills.unwrap_or(0).max(0) });
    if let Some(amount) = given(&record, "quantity").and_then(|v| quantity(&record, v)) {
        dispense["quantity"] = amount;
    }
    out["dispenseRequest"] = dispense;
    Ok(out)
}

/// A search: by id and patient, and the statuses and intents wanted.
#[derive(Debug, Default, PartialEq, Eq)]
struct Search {
    by: ByPatient,
    equal: Vec<(&'static str, Vec<String>)>,
}

/// The search of the parameters `pairs` (`FH7.55`, `FH7.58`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let mut equal = Vec::new();
    let mut rest = Vec::new();
    for (key, value) in pairs {
        let column = match key.as_str() {
            "status" => "status",
            "intent" => "intent",
            "status:exact" | "intent:exact" | "status:not" | "intent:not" => {
                return Err(Refused::NotBuilt);
            }
            _ => {
                rest.push((key.clone(), value.clone()));
                continue;
            }
        };
        let values: Vec<String> = value
            .split(',')
            .filter(|v| !v.is_empty())
            .map(|v| v.rsplit('|').next().unwrap_or(v).to_owned())
            .collect();
        if !values.is_empty() {
            equal.push((column, values));
        }
    }
    Ok(Search {
        by: by_patient_changed(&rest)?,
        equal,
    })
}

/// Whether the record is in every set the search names.
fn meets(search: &Search, record: &Map<String, Value>) -> bool {
    let within = |sets: &[Vec<Uuid>], key| {
        let id = given(record, key).and_then(full_uuid);
        sets.iter()
            .all(|set| id.is_some_and(|id| set.contains(&id)))
    };
    within(&search.by.ids, "uuid")
        && within(&search.by.patients, "puuid")
        && search.equal.iter().all(|(column, values)| {
            given(record, column).is_some_and(|v| values.iter().any(|w| w == v))
        })
}

/// The rows of the patients named, or of the one id; none when neither is.
async fn rows(
    conn: &mut PgConnection,
    search: &Search,
) -> Result<Vec<Map<String, Value>>, openemr_db::Error> {
    let mut wanted = Vec::new();
    if let Some(patients) = search.by.patients.last() {
        wanted.extend(patients.iter().map(|id| (Some(*id), None)));
    } else if let [one] = search.by.ids.as_slice()
        && let [id] = one.as_slice()
    {
        wanted.push((None, Some(*id)));
    }
    let mut out: Vec<Map<String, Value>> = Vec::new();
    for (patient, uuid) in wanted {
        let read = prescriptions::Search {
            patient,
            uuid,
            equal: Vec::new(),
        };
        out.extend(prescriptions::rows(conn, &read).await?);
    }
    // Prescriptions first; users who share a blank name would repeat a row.
    out.sort_by_cached_key(|row| {
        let list = given(row, "source_table") != Some("prescriptions");
        (list, given(row, "uuid").unwrap_or_default().to_owned())
    });
    out.dedup_by(|later, first| later.get("uuid") == first.get("uuid"));
    out.retain(|row| meets(search, row));
    Ok(out)
}

/// The resources of `search` that `asking` may see, one page of them.
async fn found(
    conn: &mut PgConnection,
    mut search: Search,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [
        Table::Prescriptions,
        Table::Lists,
        Table::PatientData,
        Table::Users,
        Table::FormEncounter,
        Table::Drugs,
        Table::Facility,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.by.patients.push(vec![patient]);
    }
    let rows = rows(conn, &search).await?;
    let rows = search.by.changed(conn, rows, "date_modified").await?;
    let entity = prescriptions::business_entity(conn).await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let mut resources = Vec::new();
    for row in search.by.page(rows) {
        resources.push(built(conn, row, entity, &offset).await?);
    }
    Ok(resources)
}

/// `GET /fhir/MedicationRequest/:uuid` (`FH7.55`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn one(
    conn: &mut PgConnection,
    id: &str,
    asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    let Some(uuid) = full_uuid(id) else {
        return Ok(not_a_uuid());
    };
    let by_id = Search {
        by: ByPatient::one(uuid),
        equal: Vec::new(),
    };
    let mut resources = found(conn, by_id, asking).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/MedicationRequest` (`FH7.55`).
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
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    let search = match search(&pairs) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, search, asking).await?;
    bundle(conn, site, "MedicationRequest", resources).await
}

#[cfg(test)]
mod tests {
    use super::{meets, quantity, resource, search, timing};
    use serde_json::json;

    #[test]
    fn a_fraction_of_a_dose_is_kept() {
        let record = json!({"unit_title": "mg"});
        let record = record.as_object().expect("object");
        assert_eq!(quantity(record, "0.5").expect("dose")["value"], 0.5);
        assert_eq!(quantity(record, "30").expect("dose")["value"], 30);
        assert!(quantity(record, "1/2").is_none());
        assert!(timing(record).is_none());
    }

    #[test]
    fn status_and_intent_narrow_a_search() {
        let pairs = |query: &str| {
            let pairs: Vec<(String, String)> = form_urlencoded::parse(query.as_bytes())
                .into_owned()
                .collect();
            search(&pairs).expect("search")
        };
        let record = json!({"status": "active", "intent": "plan"});
        let record = record.as_object().expect("object");
        assert!(meets(&pairs("status=active,stopped&intent=plan"), record));
        assert!(!meets(&pairs("status=stopped"), record));
        let out = resource(record, None, "+00:00");
        assert!(out.get("requester").is_none());
    }
}
