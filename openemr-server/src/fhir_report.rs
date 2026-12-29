//! The FHIR `DiagnosticReport` resource for laboratory reports
//! (`fhir:FH7.93`–`FH7.96`), as OpenEMR's
//! `FhirDiagnosticReportLaboratoryService` builds it, and for clinical notes
//! ([`note`]).

pub(crate) mod note;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_notes::{self, Kind};
use openemr_db::fhir_reports::{self, PanelCode};
use openemr_db::prescriptions::business_entity;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_encounter::{Asking, coding, given, instant, may_see};
use crate::fhir_generic_write::openemr_code;
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, dates, full_uuid, not_a_uuid, on, refused,
};

const PROFILE: &str =
    "http://hl7.org/fhir/us/core/StructureDefinition/us-core-diagnosticreport-lab";

fn reference(kind: &str, id: &str) -> Value {
    json!({ "reference": format!("{kind}/{id}"), "type": kind })
}

/// The report's own status (`FH7.95`).
fn status(stored: Option<&str>) -> &'static str {
    match stored.unwrap_or_default() {
        "final" | "review" => "final",
        "prelim" => "preliminary",
        "correct" => "corrected",
        "cancel" => "cancelled",
        "error" => "entered-in-error",
        _ => "unknown",
    }
}

fn panel(record: &Map<String, Value>) -> Value {
    let name = given(record, "procedure_name");
    match (given(record, "standard_code"), name) {
        (Some(code), _) => {
            json!({ "coding": [coding("http://loinc.org", code, name)] })
        }
        (None, Some(name)) => json!({ "text": name }),
        (None, None) => {
            let system = "http://terminology.hl7.org/CodeSystem/v3-NullFlavor";
            json!({ "coding": [coding(system, "UNK", Some("unknown"))] })
        }
    }
}

/// The resource of the report `record`, with its results' rows `results`
/// (`FH7.94`).
fn resource(
    record: &Map<String, Value>,
    results: &[Map<String, Value>],
    entity: Option<Uuid>,
    offset: &str,
) -> Value {
    let profiles = ["", "|3.1.1", "|7.0.0", "|8.0.0"].map(|v| format!("{PROFILE}{v}"));
    let section = "http://terminology.hl7.org/CodeSystem/v2-0074";
    let mut out = json!({
        "resourceType": "DiagnosticReport",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1", "profile": profiles },
        "status": status(given(record, "report_status")),
        "category": [{ "coding": [coding(section, "LAB", Some("Laboratory"))] }],
        "code": panel(record),
    });
    if let Some(date) = given(record, "report_date") {
        let date = instant(date, offset);
        out["meta"]["lastUpdated"] = json!(date);
        out["effectiveDateTime"] = json!(date);
        out["issued"] = json!(date);
    } else {
        let url = "http://hl7.org/fhir/StructureDefinition/data-absent-reason";
        out["_effectiveDateTime"] =
            json!({ "extension": [{ "valueCode": "unknown", "url": url }] });
    }
    if let Some(order) = given(record, "order_uuid") {
        out["basedOn"] = json!([reference("ServiceRequest", order)]);
    }
    for (key, member, to) in [
        ("puuid", "subject", "Patient"),
        ("euuid", "encounter", "Encounter"),
    ] {
        if let Some(id) = given(record, key) {
            out[member] = reference(to, id);
        }
    }
    let laboratory = given(record, "lab_uuid")
        .map(str::to_owned)
        .or_else(|| entity.map(|e| e.to_string()));
    let mut performers: Vec<Value> = laboratory
        .iter()
        .map(|id| reference("Organization", id))
        .collect();
    if let Some(director) = given(record, "director_uuid") {
        performers.push(reference("Practitioner", director));
    }
    if !performers.is_empty() {
        out["performer"] = Value::Array(performers);
    }
    if let Some(provider) = given(record, "provider_uuid") {
        out["resultsInterpreter"] = json!([reference("Practitioner", provider)]);
    }
    let found: Vec<Value> = results
        .iter()
        .filter_map(|row| {
            let mut result = reference("Observation", given(row, "result_uuid")?);
            if let Some(text) = given(row, "result_text") {
                result["display"] = json!(text);
            }
            Some(result)
        })
        .collect();
    if !found.is_empty() {
        out["result"] = Value::Array(found);
    }
    out
}

/// A code asked for: its system, if any, and the code.
pub(crate) type Code = (Option<String>, String);

/// A token parameter's codes, each `system|code` split as
/// `TokenSearchValue::buildFromFHIRString` splits it.
pub(crate) fn token_codes(values: &[&str]) -> Vec<Code> {
    values
        .iter()
        .map(|v| match v.split_once('|') {
            Some((system, rest)) => {
                let code = rest.rsplit('|').next().unwrap_or(rest);
                (
                    (!system.is_empty()).then(|| system.to_owned()),
                    code.to_owned(),
                )
            }
            None => (None, (*v).to_owned()),
        })
        .collect()
}

/// Whether a stored value is one of `codes`, each typed by its system as
/// `SearchFieldStatementResolver` types it, compared as MySQL compares text.
pub(crate) fn token_has(stored: Option<&str>, codes: &[Code]) -> bool {
    let stored = stored.unwrap_or_default();
    codes.iter().any(|(system, code)| {
        same(
            stored,
            &openemr_code(system.as_deref().unwrap_or_default(), &json!(code)),
        )
    })
}

/// The code by which `getServiceForCode` chooses a service: the whole value
/// after its last `|`, its commas not split (`FH7.327`).
pub(crate) fn routed_by(value: &str) -> String {
    value.rsplit('|').next().unwrap_or(value).to_owned()
}

/// A search: by id and patient, the categories, the codes and the days.
#[derive(Debug, Default)]
struct Search {
    by: ByPatient,
    /// The category codes asked for; none means every kind.
    categories: Vec<String>,
    /// Each `code` parameter's codes, of which a report has one of every set.
    codes: Vec<Vec<Code>>,
    /// The first `code` parameter's code as `getServiceForCode` reads it,
    /// after the last `|` and before any comma is split (`FH7.327`).
    routed: Option<String>,
    days: Vec<Vec<(openemr_db::patients::Born, String, String)>>,
}

/// Whether two texts are equal as MySQL compares them: in any case, without
/// trailing spaces.
pub(crate) fn same(a: &str, b: &str) -> bool {
    a.trim_end().eq_ignore_ascii_case(b.trim_end())
}

/// Stored alternatives for each note type or code parameter (FH7.327–FH7.328).
pub(crate) fn note_codes(sets: &[Vec<Code>]) -> Vec<Vec<String>> {
    sets.iter()
        .map(|set| {
            set.iter()
                .map(|(system, code)| {
                    openemr_code(
                        system.as_deref().unwrap_or_default(),
                        &json!(format!("LOINC:{code}")),
                    )
                })
                .collect()
        })
        .collect()
}

/// The laboratory service removes the LOINC system. An unknown token
/// replaces the whole set of alternatives with a missing-code test (FH7.327).
fn panel_code(codes: &[Code]) -> PanelCode {
    if codes.iter().any(|(_, code)| code == "unknown") {
        return PanelCode::Missing;
    }
    PanelCode::AnyOf(
        codes
            .iter()
            .map(|(system, code)| match system.as_deref() {
                Some("http://loinc.org") | None => code.clone(),
                Some(system) => openemr_code(system, &json!(code)),
            })
            .collect(),
    )
}

/// The search of the parameters `pairs` (`FH7.93`, `FH7.96`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let (mut days, mut rest, mut categories) = (Vec::new(), Vec::new(), Vec::new());
    let (mut codes, mut routed) = (Vec::new(), None);
    for (key, value) in pairs {
        let values: Vec<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
        match key.as_str() {
            "category" => categories.extend(
                values
                    .iter()
                    .map(|v| v.rsplit('|').next().unwrap_or(v).to_owned()),
            ),
            "date" => {
                if !values.is_empty() {
                    days.push(dates("date", &values)?);
                }
            }
            "code" => {
                routed.get_or_insert_with(|| routed_by(value));
                codes.push(token_codes(&values));
            }
            _ if key.contains(':') => return Err(Refused::NotBuilt),
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    let by = by_patient_changed(&rest)?;
    Ok(Search {
        by,
        categories,
        codes,
        routed,
        days,
    })
}

/// Which kinds of report a search asks for.
#[derive(Debug, Clone, Copy)]
struct Kinds<'a> {
    laboratory: bool,
    /// The note categories wanted; empty means every one, `None` no note.
    notes: Option<&'a [String]>,
}

/// Whether a record of `date` is on the days and may be seen.
async fn shown(
    conn: &mut PgConnection,
    search: &Search,
    record: &Map<String, Value>,
    date: &str,
    asking: Asking<'_>,
) -> Result<bool, openemr_db::Error> {
    let day = given(record, date).and_then(|d| d.get(..10));
    let on_the_days = search
        .days
        .iter()
        .all(|periods| day.is_some_and(|day| on(day, periods)));
    Ok(match asking {
        Asking::Staff(username) => on_the_days && may_see(conn, username, record).await?,
        Asking::Patient(_) => on_the_days,
    })
}

/// A report found, not yet built.
enum Found {
    Note(Map<String, Value>),
    Laboratory(Vec<Map<String, Value>>),
}

/// The reports of `search` that `asking` may see: notes, then laboratory.
async fn reports(
    conn: &mut PgConnection,
    search: &Search,
    kinds: Kinds<'_>,
    asking: Asking<'_>,
) -> Result<Vec<Found>, openemr_db::Error> {
    let (ids, patients) = (&search.by.ids, &search.by.patients);
    let mut reports = Vec::new();
    if let Some(wanted) = kinds.notes {
        let notes = fhir_notes::filtered(
            conn,
            Kind::Reports,
            ids,
            patients,
            wanted,
            note_codes(&search.codes),
        )
        .await?;
        // A note on its last change, a laboratory report on its date, as
        // OpenEMR's two services name them (`FH7.313`).
        for note in search.by.changed(conn, notes, "last_update").await? {
            if shown(conn, search, &note, "date", asking).await? {
                reports.push(Found::Note(note));
            }
        }
    }
    if kinds.laboratory {
        let codes = search.codes.iter().map(|set| panel_code(set)).collect();
        let rows = fhir_reports::filtered(conn, ids, patients, codes).await?;
        let rows = search.by.changed(conn, rows, "report_date").await?;
        for rows in rows.chunk_by(|a, b| a.get("uuid") == b.get("uuid")) {
            if let Some(first) = rows.first()
                && shown(conn, search, first, "report_date", asking).await?
            {
                reports.push(Found::Laboratory(rows.to_vec()));
            }
        }
    }
    Ok(reports)
}

/// The resources of `search` that `asking` may see, one page of them; none
/// when it asks for a kind not built.
async fn found(
    conn: &mut PgConnection,
    mut search: Search,
    asking: Asking<'_>,
) -> Result<Option<Vec<Value>>, openemr_db::Error> {
    for table in [
        Table::ProcedureOrders,
        Table::ProcedureReports,
        Table::ProcedureResults,
        Table::ProcedureProviders,
        Table::ClinicalNotes,
        Table::PatientData,
        Table::Users,
        Table::Facility,
        Table::FormEncounter,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.by.patients.push(vec![patient]);
    }
    // A code with no category is a note type's or a laboratory panel's, by
    // the first code alone (`FH7.327`).
    let routed = match (&search.routed, search.categories.is_empty()) {
        (Some(code), true) => Some(fhir_notes::is_note_type(conn, code).await?),
        _ => None,
    };
    let categories = search.categories.as_slice();
    let kinds = match routed {
        Some(true) => Kinds {
            laboratory: false,
            notes: Some(&[]),
        },
        Some(false) => Kinds {
            laboratory: true,
            notes: None,
        },
        None if categories.iter().all(|c| c == "LAB") => Kinds {
            laboratory: true,
            notes: categories.is_empty().then_some(categories),
        },
        None if fhir_notes::supports_categories(conn, categories).await? => Kinds {
            laboratory: false,
            notes: Some(categories),
        },
        None => return Ok(None),
    };
    let reports = reports(conn, &search, kinds, asking).await?;
    let entity = business_entity(conn).await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let mut resources = Vec::new();
    for report in search.by.page(reports) {
        match report {
            Found::Note(note) => {
                resources.push(note::resource(conn, &note, entity, &offset).await?);
            }
            Found::Laboratory(rows) => {
                if let Some(first) = rows.first() {
                    resources.push(resource(first, &rows, entity, &offset));
                }
            }
        }
    }
    Ok(Some(resources))
}

/// `GET /fhir/DiagnosticReport/:uuid` (`FH7.93`).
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
    let mut resources = found(conn, by_id, asking).await?.unwrap_or_default();
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/DiagnosticReport` (`FH7.93`).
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
    let Some(resources) = found(conn, search, asking).await? else {
        return Ok(refused(&Refused::NotBuilt));
    };
    bundle(conn, site, "DiagnosticReport", resources).await
}

#[cfg(test)]
mod tests {
    use super::{PanelCode, note_codes, panel, panel_code, search, status};
    use serde_json::json;

    #[test]
    fn a_code_is_a_note_types_with_loinc_or_a_panels_bare() {
        let pairs = [(
            "code".to_owned(),
            "http://loinc.org|18748-4,24331-1".to_owned(),
        )];
        let found = search(&pairs).expect("built");
        assert_eq!(found.routed.as_deref(), Some("18748-4,24331-1"));
        assert_eq!(
            note_codes(&found.codes),
            [vec!["LOINC:18748-4", "LOINC:24331-1"]]
        );
        assert_eq!(
            panel_code(&found.codes[0]),
            PanelCode::AnyOf(vec!["18748-4".into(), "24331-1".into()])
        );
        let other = [(
            Some("http://snomed.info/sct".to_owned()),
            "24331-1".to_owned(),
        )];
        assert!(matches!(panel_code(&other), PanelCode::AnyOf(codes) if codes[0] != "24331-1"));
        let unknown = [(None, "24331-1".to_owned()), (None, "unknown".to_owned())];
        assert_eq!(panel_code(&unknown), PanelCode::Missing);
        assert_eq!(panel_code(&[]), PanelCode::AnyOf(vec![]));
    }

    #[test]
    fn a_report_is_final_only_when_it_is() {
        assert_eq!(status(Some("prelim")), "preliminary");
        assert_eq!(status(Some("error")), "entered-in-error");
        assert_eq!(status(Some("")), "unknown");
        assert_eq!(status(None), "unknown");
        assert_eq!(status(Some("review")), "final");
        let named = json!({"procedure_name": "Synthetic panel"});
        let named = named.as_object().expect("object");
        assert_eq!(panel(named), json!({"text": "Synthetic panel"}));
    }
}
