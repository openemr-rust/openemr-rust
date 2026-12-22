//! The FHIR `Specimen` resource (`fhir:FH7.118`–`FH7.121`), as OpenEMR's
//! `FhirSpecimenService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_specimens;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_allergy::a_coding;
use crate::fhir_encounter::{Asking, given, instant};
use crate::fhir_generic_write::openemr_code;
use crate::fhir_immunization::ucum;
use crate::fhir_report::{Code, same, token_codes};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, date_time, full_uuid, not_a_uuid, refused,
};

const PROFILE: &str = "http://hl7.org/fhir/us/core/StructureDefinition/us-core-specimen";
const SNOMED: &str = "http://snomed.info/sct";
const IDENTIFIER_TYPES: &str = "http://terminology.hl7.org/CodeSystem/v2-0203";
const CONDITIONS: &str = "http://terminology.hl7.org/CodeSystem/v2-0493";

/// A coded value and its words: words alone are `text` (`FH7.120`).
fn concept(code: Option<&str>, words: Option<&str>, system: Option<&str>) -> Option<Value> {
    match code {
        Some(code) => Some(json!({ "coding": [a_coding(system, code, words)] })),
        None => words.map(|text| json!({ "text": text })),
    }
}

/// A concept whose code is SNOMED CT when it is a number.
fn snomed(record: &Map<String, Value>, code: &str, words: &str) -> Option<Value> {
    let code = given(record, code);
    let number = code.is_some_and(|c| c.bytes().all(|b| b.is_ascii_digit()));
    concept(code, given(record, words), number.then_some(SNOMED))
}

/// The volume collected, with a UCUM code where the unit is one.
fn quantity(record: &Map<String, Value>) -> Option<Value> {
    let volume = record.get("volume")?.as_f64().filter(|v| *v > 0.0)?;
    // A whole number without a fraction, as OpenEMR writes it.
    let value = format!("{volume}").parse::<serde_json::Number>().ok()?;
    let mut out = json!({ "value": value });
    if let Some(unit) = given(record, "volume_unit") {
        out["unit"] = json!(unit);
        if let Some(code) = ucum(unit) {
            out["system"] = json!("http://unitsofmeasure.org");
            out["code"] = json!(code);
        }
    }
    Some(out)
}

/// When, how, where from and how much.
fn collection(record: &Map<String, Value>, offset: &str) -> Value {
    let mut out = json!({});
    let at = |key| given(record, key).map(|when| instant(when, offset));
    if let Some(when) = at("collected") {
        out["collectedDateTime"] = json!(when);
    } else {
        for (key, member) in [("collected_from", "start"), ("collected_to", "end")] {
            if let Some(when) = at(key) {
                out["collectedPeriod"][member] = json!(when);
            }
        }
    }
    if let Some(method) = snomed(record, "collection_method_code", "collection_method") {
        out["method"] = method;
    }
    if let Some(site) = snomed(record, "specimen_location_code", "specimen_location") {
        out["bodySite"] = site;
    }
    if let Some(quantity) = quantity(record) {
        out["quantity"] = quantity;
    }
    out
}

/// The resource of a specimen (`FH7.119`).
fn resource(record: &Map<String, Value>, offset: &str) -> Value {
    let mut out = json!({
        "resourceType": "Specimen",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1", "profile": [PROFILE] },
        "status": "available",
    });
    if let Some(changed) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    if let Some(identifier) = given(record, "specimen_identifier") {
        out["identifier"] = json!([{ "value": identifier }]);
    }
    if let Some(accession) = given(record, "accession_identifier") {
        out["accessionIdentifier"] = json!({
            "type": { "coding": [{ "system": IDENTIFIER_TYPES, "code": "ACSN" }] },
            "value": accession,
        });
    }
    if let Some(kind) = snomed(record, "specimen_type_code", "specimen_type") {
        out["type"] = kind;
    }
    if let Some(patient) = given(record, "puuid") {
        out["subject"] = json!({ "reference": format!("Patient/{patient}"), "type": "Patient" });
    }
    let collection = collection(record, offset);
    if collection.as_object().is_some_and(|c| !c.is_empty()) {
        out["collection"] = collection;
    }
    let state = given(record, "condition_code");
    if let Some(state) = concept(state, given(record, "specimen_condition"), Some(CONDITIONS)) {
        out["condition"] = json!([state]);
    }
    if let Some(comment) = given(record, "comments") {
        out["note"] = json!([{ "text": comment }]);
    }
    out
}

/// The token parameters and the columns they compare (`FH7.330`).
const TOKENS: [(&str, &str); 3] = [
    ("identifier", "specimen_identifier"),
    ("accession", "accession_identifier"),
    ("type", "specimen_type_code"),
];

/// A search: by id, patient and change, and each token parameter's column
/// with its codes.
#[derive(Debug, Default)]
struct Search {
    by: ByPatient,
    tokens: Vec<(&'static str, Vec<Code>)>,
}

/// The search of `pairs` (`FH7.118`, `FH7.330`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let (mut rest, mut tokens, mut collected) = (Vec::new(), Vec::new(), Vec::new());
    for (key, value) in pairs {
        let values: Vec<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
        if let Some((_, column)) = TOKENS.iter().find(|(name, _)| name == key) {
            tokens.push((*column, token_codes(&values)));
            continue;
        }
        match key.as_str() {
            "collected" => collected.extend(date_time("collected", value)?),
            // **As OpenEMR does**, `status` is passed over: a deleted
            // specimen is never found.
            "status" => {}
            _ if key.contains(':') => return Err(Refused::NotBuilt),
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    let mut by = by_patient_changed(&rest)?;
    by.dated = collected;
    Ok(Search { by, tokens })
}

/// Whether a stored value is one of `codes`, each typed by its system as
/// `SearchFieldStatementResolver` types it, compared as MySQL compares text.
fn matches(stored: Option<&str>, codes: &[Code]) -> bool {
    let stored = stored.unwrap_or_default();
    codes.iter().any(|(system, code)| {
        same(
            stored,
            &openemr_code(system.as_deref().unwrap_or_default(), &json!(code)),
        )
    })
}

/// The resources of `search` that `asking` may see, one page of them.
async fn found(
    conn: &mut PgConnection,
    Search {
        by: mut search,
        tokens,
    }: Search,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [Table::ProcedureSpecimens, Table::PatientData] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.patients.push(vec![patient]);
    }
    let rows = fhir_specimens::search(conn, &search.ids, &search.patients).await?;
    let mut rows = search.changed(conn, rows, "updated_at").await?;
    rows.retain(|row| {
        tokens
            .iter()
            .all(|(column, codes)| matches(given(row, column), codes))
    });
    let rows = search.dated(conn, rows, "collected").await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(search
        .page(rows)
        .iter()
        .map(|row| resource(row, &offset))
        .collect())
}

/// `GET /fhir/Specimen/:uuid` (`FH7.118`).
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
        ..Search::default()
    };
    let mut resources = found(conn, by_id, asking).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/Specimen` (`FH7.118`).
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
    bundle(conn, site, "Specimen", resources).await
}

#[cfg(test)]
mod tests {
    use super::{matches, quantity, search, snomed};
    use serde_json::json;

    #[test]
    fn a_token_is_the_whole_value_typed_by_its_system() {
        let pairs = [
            ("identifier".to_owned(), "x|syn-tube-1,other".to_owned()),
            ("status".to_owned(), "entered-in-error".to_owned()),
        ];
        let found = search(&pairs).expect("built");
        let (column, codes) = &found.tokens[0];
        assert_eq!(*column, "specimen_identifier");
        assert!(matches(Some("SYN-TUBE-1"), codes));
        assert!(!matches(Some("SYN-TUBE"), codes));
        let typed = [(
            Some("http://snomed.info/sct".to_owned()),
            "122555007".to_owned(),
        )];
        assert!(!matches(Some("122555007"), &typed));
        assert!(!matches(None, &[]));
        let modified = [("identifier:missing".to_owned(), "true".to_owned())];
        assert!(search(&modified).is_err());
    }

    #[test]
    fn only_a_number_is_called_snomed_and_words_are_text() {
        let of = |record: serde_json::Value| {
            snomed(record.as_object().expect("object"), "code", "words").expect("said")
        };
        assert_eq!(of(json!({"words": "Urine"})), json!({"text": "Urine"}));
        let local = of(json!({"code": "UR", "words": "Urine"}));
        assert!(local["coding"][0].get("system").is_none(), "{local}");
        let coded = of(json!({"code": "122575003"}));
        assert_eq!(coded["coding"][0]["system"], "http://snomed.info/sct");
    }

    #[test]
    fn a_volume_keeps_its_unit_and_gets_a_code_only_where_there_is_one() {
        let of = |record: serde_json::Value| quantity(record.as_object().expect("object"));
        let drops = of(json!({"volume": 2.5, "volume_unit": "drops"})).expect("said");
        assert_eq!(drops, json!({"value": 2.5, "unit": "drops"}));
        let whole = of(json!({"volume": 5.0, "volume_unit": "mL"})).expect("said");
        assert_eq!(whole["value"].to_string(), "5");
        assert!(of(json!({"volume": 0.0})).is_none());
    }
}
