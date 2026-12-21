//! The FHIR `Procedure` resource (`fhir:FH7.87`–`FH7.92`), as OpenEMR's two
//! procedure services build it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::records::{self, Table};
use openemr_db::{codes, fhir_procedures};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_allergy::{a_coding, parsed};
use crate::fhir_encounter::{Asking, coding, given, instant, may_see};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, dates, full_uuid, not_a_uuid, on, refused,
};

const PROFILE: &str = "http://hl7.org/fhir/us/core/StructureDefinition/us-core-procedure";

/// Where a procedure comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Order,
    Surgery,
}

fn reference(kind: &str, id: &str) -> Value {
    json!({ "reference": format!("{kind}/{id}"), "type": kind })
}

/// Each code of `list` with a system, with its description.
async fn codings(conn: &mut PgConnection, list: &str) -> Result<Vec<Value>, openemr_db::Error> {
    let mut out = Vec::new();
    for (system, code, text) in parsed(list) {
        if system.is_some() {
            let described = codes::lookup_description(conn, text).await?;
            let display = Some(described.as_str()).filter(|d| !d.is_empty());
            out.push(a_coding(system, code, display));
        }
    }
    Ok(out)
}

fn status(record: &Map<String, Value>) -> &'static str {
    let reported = given(record, "report_id").is_some();
    let dated = given(record, "report_date").or_else(|| given(record, "date_ordered"));
    match (reported, given(record, "unfinished").is_some(), dated) {
        (false, _, _) => "preparation",
        (true, _, None) => "unknown",
        (true, true, Some(_)) => "in-progress",
        (true, false, Some(_)) => "completed",
    }
}

/// The members both sources have.
fn common(source: Source, record: &Map<String, Value>) -> Value {
    let versions: &[&str] = match source {
        Source::Order => &["", "|7.0.0", "|8.0.0"],
        Source::Surgery => &["", "|3.1.1", "|7.0.0", "|8.0.0"],
    };
    let profiles: Vec<String> = versions.iter().map(|v| format!("{PROFILE}{v}")).collect();
    let mut out = json!({
        "resourceType": "Procedure",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1", "profile": profiles },
    });
    out["subject"] = given(record, "puuid").map_or_else(
        || {
            let url = "http://hl7.org/fhir/StructureDefinition/data-absent-reason";
            json!({ "extension": [{ "valueCode": "unknown", "url": url }] })
        },
        |id| reference("Patient", id),
    );
    if let Some(id) = given(record, "euuid") {
        out["encounter"] = reference("Encounter", id);
    }
    out
}

/// A procedure order (`FH7.88`).
async fn order(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
    offset: &str,
) -> Result<Value, openemr_db::Error> {
    let mut out = common(Source::Order, record);
    if let Some(id) = given(record, "uuid") {
        out["basedOn"] = json!([reference("ServiceRequest", id)]);
    }
    out["status"] = json!(status(record));
    if let Some(date) = given(record, "report_date").or_else(|| given(record, "date_ordered")) {
        out["meta"]["lastUpdated"] = json!(instant(date, offset));
        out["performedDateTime"] = json!(instant(date, offset));
    }
    if let Some(id) = given(record, "provider_uuid") {
        out["performer"] = json!([{ "actor": reference("Practitioner", id) }]);
    }
    let mut reasons = Vec::new();
    for coding in codings(conn, given(record, "order_diagnosis").unwrap_or_default()).await? {
        reasons.push(json!({ "coding": [coding] }));
    }
    if !reasons.is_empty() {
        out["reasonCode"] = Value::Array(reasons);
    }
    let name = given(record, "procedure_name");
    let mut named = codings(conn, given(record, "procedure_code").unwrap_or_default()).await?;
    if let Some(standard) = given(record, "standard_code") {
        let described = codes::lookup_description(conn, &format!("LOINC:{standard}")).await?;
        let display = Some(described.as_str()).filter(|d| !d.is_empty()).or(name);
        named.push(coding("http://loinc.org", standard, display));
    }
    out["code"] = if !named.is_empty() {
        json!({ "coding": named })
    } else if let Some(name) = name {
        json!({ "text": name })
    } else {
        let absent = "http://terminology.hl7.org/CodeSystem/data-absent-reason";
        json!({ "coding": [coding(absent, "unknown", Some("Unknown"))] })
    };
    if let Some(note) = given(record, "report_notes") {
        out["note"] = json!([{ "text": note }]);
    }
    Ok(out)
}

/// A surgery (`FH7.89`–`FH7.91`).
async fn surgery(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
    offset: &str,
) -> Result<Value, openemr_db::Error> {
    let mut out = common(Source::Surgery, record);
    let ended = given(record, "enddate").is_some() || given(record, "began_before_today").is_some();
    out["status"] = json!(if ended { "completed" } else { "in-progress" });
    if let Some(changed) = given(record, "date_modified") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    let mut code = Map::new();
    let named = codings(conn, given(record, "diagnosis").unwrap_or_default()).await?;
    if !named.is_empty() {
        code.insert("coding".to_owned(), Value::Array(named));
    }
    if let Some(title) = given(record, "title") {
        code.insert("text".to_owned(), json!(title));
    }
    if !code.is_empty() {
        out["code"] = Value::Object(code);
    }
    if let Some(date) = given(record, "begdate") {
        out["performedDateTime"] = json!(instant(date, offset));
    }
    if let Some(comment) = given(record, "comments") {
        out["note"] = json!([{ "text": comment }]);
    }
    if let Some(id) = given(record, "recorder_uuid") {
        out["recorder"] = reference("Practitioner", id);
    }
    Ok(out)
}

/// A search: by id and patient, and the days.
#[derive(Debug, Default)]
struct Search {
    by: ByPatient,
    days: Vec<Vec<(openemr_db::patients::Born, String, String)>>,
}

/// The search of the parameters `pairs` (`FH7.87`, `FH7.92`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let (mut days, mut rest) = (Vec::new(), Vec::new());
    for (key, value) in pairs {
        match key.as_str() {
            "date" => {
                let values: Vec<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
                if !values.is_empty() {
                    days.push(dates("date", &values)?);
                }
            }
            "code" => return Err(Refused::NotBuilt),
            _ if key.starts_with("date:") || key.starts_with("code:") => {
                return Err(Refused::NotBuilt);
            }
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    Ok(Search {
        by: by_patient_changed(&rest)?,
        days,
    })
}

/// Whether the record is on the days wanted and `asking` may see it.
async fn shown(
    conn: &mut PgConnection,
    search: &Search,
    record: &Map<String, Value>,
    date: Option<&str>,
    asking: Asking<'_>,
) -> Result<bool, openemr_db::Error> {
    let day = date.and_then(|d| d.get(..10));
    if !search
        .days
        .iter()
        .all(|periods| day.is_some_and(|day| on(day, periods)))
    {
        return Ok(false);
    }
    match asking {
        Asking::Staff(username) => may_see(conn, username, record).await,
        Asking::Patient(_) => Ok(true),
    }
}

/// The resources of `search` that `asking` may see, one page of them.
async fn found(
    conn: &mut PgConnection,
    mut search: Search,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [
        Table::ProcedureOrders,
        Table::Lists,
        Table::PatientData,
        Table::Users,
        Table::FormEncounter,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.by.patients.push(vec![patient]);
    }
    let mut rows = Vec::new();
    let mut orders = fhir_procedures::orders(conn, &search.by.ids, &search.by.patients).await?;
    // An order changed when it was reported, else when it was ordered: as
    // OpenEMR reads `date`, it reads `_lastUpdated` (`FH7.313`).
    for order in &mut orders {
        if let Some(at) = given(order, "report_date").or_else(|| given(order, "date_ordered")) {
            let at = at.to_owned();
            order.insert("changed".to_owned(), Value::String(at));
        }
    }
    for record in search.by.changed(conn, orders, "changed").await? {
        let date = given(&record, "report_date").or_else(|| given(&record, "date_ordered"));
        if shown(conn, &search, &record, date, asking).await? {
            rows.push((Source::Order, record));
        }
    }
    let surgeries = fhir_procedures::surgeries(conn, &search.by.ids, &search.by.patients).await?;
    for record in search.by.changed(conn, surgeries, "date_modified").await? {
        if shown(conn, &search, &record, given(&record, "begdate"), asking).await? {
            rows.push((Source::Surgery, record));
        }
    }
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let mut resources = Vec::new();
    for (source, record) in search.by.page(rows) {
        resources.push(match source {
            Source::Order => order(conn, &record, &offset).await?,
            Source::Surgery => surgery(conn, &record, &offset).await?,
        });
    }
    Ok(resources)
}

/// `GET /fhir/Procedure/:uuid` (`FH7.87`).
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

/// `GET /fhir/Procedure` (`FH7.87`).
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
    bundle(conn, site, "Procedure", resources).await
}

#[cfg(test)]
mod tests {
    use super::status;
    use serde_json::json;

    #[test]
    fn an_order_is_done_when_its_report_is_final() {
        for (record, expected) in [
            (json!({"date_ordered": "2025-01-01"}), "preparation"),
            (json!({"report_id": "1"}), "unknown"),
            (
                json!({"report_id": "1", "report_date": "2025-01-01"}),
                "completed",
            ),
            (
                json!({"report_id": "1", "date_ordered": "2025-01-01", "unfinished": "1"}),
                "in-progress",
            ),
        ] {
            assert_eq!(status(record.as_object().expect("object")), expected);
        }
    }
}
