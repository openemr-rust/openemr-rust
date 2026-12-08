//! The FHIR `DiagnosticReport` resource for laboratory reports
//! (`fhir:FH7.93`–`FH7.96`), as OpenEMR's
//! `FhirDiagnosticReportLaboratoryService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_reports;
use openemr_db::prescriptions::business_entity;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_encounter::{Asking, coding, given, instant, may_see};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient, dates, full_uuid, not_a_uuid, on, refused,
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

/// A search: by id and patient, and the days.
#[derive(Debug, Default)]
struct Search {
    by: ByPatient,
    days: Vec<Vec<(openemr_db::patients::Born, String, String)>>,
}

/// The search of the parameters `pairs` (`FH7.93`, `FH7.96`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let (mut days, mut rest) = (Vec::new(), Vec::new());
    let mut laboratory = false;
    for (key, value) in pairs {
        let values: Vec<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
        match key.as_str() {
            "category" if !values.is_empty() => {
                if values.iter().any(|v| v.rsplit('|').next() != Some("LAB")) {
                    return Err(Refused::NotBuilt);
                }
                laboratory = true;
            }
            "category" => {}
            "date" => {
                if !values.is_empty() {
                    days.push(dates("date", &values)?);
                }
            }
            "code" => return Err(Refused::NotBuilt),
            _ if key.contains(':') => return Err(Refused::NotBuilt),
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    let by = by_patient(&rest)?;
    if !laboratory && by.ids.is_empty() {
        return Err(Refused::NotBuilt);
    }
    Ok(Search { by, days })
}

/// The resources of `search` that `asking` may see, one page of them.
async fn found(
    conn: &mut PgConnection,
    mut search: Search,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [
        Table::ProcedureOrders,
        Table::ProcedureReports,
        Table::ProcedureResults,
        Table::ProcedureProviders,
        Table::PatientData,
        Table::Users,
        Table::FormEncounter,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.by.patients.push(vec![patient]);
    }
    let rows = fhir_reports::rows(conn, &search.by.ids, &search.by.patients).await?;
    let mut reports = Vec::new();
    for rows in rows.chunk_by(|a, b| a.get("uuid") == b.get("uuid")) {
        let Some(first) = rows.first() else {
            continue;
        };
        let day = given(first, "report_date").and_then(|d| d.get(..10));
        if !search
            .days
            .iter()
            .all(|periods| day.is_some_and(|day| on(day, periods)))
        {
            continue;
        }
        if let Asking::Staff(username) = asking
            && !may_see(conn, username, first).await?
        {
            continue;
        }
        reports.push(rows.to_vec());
    }
    let entity = business_entity(conn).await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(search
        .by
        .page(reports)
        .iter()
        .filter_map(|rows| Some(resource(rows.first()?, rows, entity, &offset)))
        .collect())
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
        days: Vec::new(),
    };
    let mut resources = found(conn, by_id, asking).await?;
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
    let resources = found(conn, search, asking).await?;
    bundle(conn, site, "DiagnosticReport", resources).await
}

#[cfg(test)]
mod tests {
    use super::{panel, status};
    use serde_json::json;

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
