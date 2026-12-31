//! The FHIR `ServiceRequest` resource (`fhir:FH7.122`–`FH7.125`), as OpenEMR's
//! `FhirServiceRequestProcedureOrderService` builds it.

mod referral;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_orders::{self, Parts};
use openemr_db::records::{self, Table};
use openemr_db::{codes, fhir_referrals, patients};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_allergy::{a_coding, parsed};
use crate::fhir_encounter::{Asking, coding, given, instant, may_see};
use crate::fhir_search::{ByPatient, bundle, by_patient_changed, full_uuid, not_a_uuid, refused};

const PROFILE: &str = "http://hl7.org/fhir/us/core/StructureDefinition/us-core-servicerequest";
const SNOMED: &str = "http://snomed.info/sct";

fn status(order: &Map<String, Value>) -> &'static str {
    let stored = given(order, "order_status").unwrap_or_default();
    match stored.to_lowercase().as_str() {
        "complete" | "completed" => "completed",
        "canceled" | "cancelled" => "revoked",
        "on-hold" => "on-hold",
        "draft" => "draft",
        _ => "active",
    }
}

fn intent(order: &Map<String, Value>) -> &str {
    let known = [
        "proposal",
        "plan",
        "directive",
        "order",
        "original-order",
        "reflex-order",
        "filler-order",
        "instance-order",
        "option",
    ];
    given(order, "order_intent")
        .filter(|stored| known.contains(stored))
        .unwrap_or("order")
}

/// A known priority; none otherwise (`FH7.124`).
fn priority(order: &Map<String, Value>) -> Option<&'static str> {
    Some(
        match given(order, "order_priority")?.to_lowercase().as_str() {
            "routine" | "normal" => "routine",
            "urgent" | "high" => "urgent",
            "asap" => "asap",
            "stat" | "emergency" => "stat",
            _ => return None,
        },
    )
}

fn category(order: &Map<String, Value>) -> Value {
    let (code, display) = match given(order, "procedure_order_type") {
        Some("laboratory_test") => ("108252007", "Laboratory procedure"),
        Some("imaging") => ("363679005", "Imaging"),
        Some("procedure") => ("387713003", "Surgical procedure"),
        _ => ("103693007", "Diagnostic procedure"),
    };
    json!({ "coding": [coding(SNOMED, code, Some(display))] })
}

/// Who is to do it, when that is recorded.
fn performer_type(order: &Map<String, Value>) -> Option<Value> {
    let (code, display) = match given(order, "performer_type")? {
        "laboratory" => ("159001", "Laboratory technician"),
        "radiology" => ("66862007", "Radiologist"),
        "pathology" => ("61207006", "Pathologist"),
        _ => return None,
    };
    Some(json!({ "coding": [coding(SNOMED, code, Some(display))] }))
}

/// A test: coded when its code names a known type, with its name as text.
async fn test(
    conn: &mut PgConnection,
    stored: &Map<String, Value>,
) -> Result<Option<Value>, openemr_db::Error> {
    let name = given(stored, "procedure_name");
    let code = given(stored, "procedure_code");
    let mut out = json!({});
    if let Some(typed) = code.filter(|c| c.contains(':'))
        && let Some((Some(system), code, full)) = parsed(typed).into_iter().next()
    {
        let described = codes::lookup_description(conn, full).await?;
        let display = Some(described.as_str()).filter(|d| !d.is_empty()).or(name);
        out["coding"] = json!([a_coding(Some(system), code, display)]);
    }
    if let Some(text) = name.or_else(|| code.filter(|_| out.get("coding").is_none())) {
        out["text"] = json!(text);
    }
    Ok(out
        .as_object()
        .is_some_and(|o| !o.is_empty())
        .then_some(out))
}

/// `code`, the first test, and `orderDetail`, the others (`FH7.124`).
async fn tests(
    conn: &mut PgConnection,
    parts: &Parts,
    out: &mut Value,
) -> Result<(), openemr_db::Error> {
    let mut found = Vec::new();
    for stored in &parts.tests {
        found.extend(test(conn, stored).await?);
    }
    let mut found = found.into_iter();
    out["code"] = found.next().unwrap_or_else(|| {
        let absent = "http://terminology.hl7.org/CodeSystem/data-absent-reason";
        json!({ "coding": [coding(absent, "unknown", Some("Unknown"))] })
    });
    let others: Vec<Value> = found.collect();
    if !others.is_empty() {
        out["orderDetail"] = Value::Array(others);
    }
    Ok(())
}

/// Each diagnosis of the order and its tests, once.
async fn reasons(
    conn: &mut PgConnection,
    order: &Map<String, Value>,
    parts: &Parts,
) -> Result<Vec<Value>, openemr_db::Error> {
    let all: Vec<&str> = std::iter::once(given(order, "order_diagnosis"))
        .chain(parts.tests.iter().map(|t| given(t, "diagnoses")))
        .flatten()
        .collect();
    let all = all.join(";");
    let mut out = Vec::new();
    for (system, code, full) in parsed(&all) {
        let Some(system) = system else {
            continue;
        };
        let described = codes::lookup_description(conn, full).await?;
        let display = Some(described.as_str()).filter(|d| !d.is_empty());
        out.push(json!({ "coding": [a_coding(Some(system), code, display)] }));
    }
    Ok(out)
}

fn reference(kind: &str, id: &str) -> Value {
    json!({ "reference": format!("{kind}/{id}"), "type": kind })
}

/// The references, times and words of an order.
fn details(order: &Map<String, Value>, parts: &Parts, offset: &str, out: &mut Value) {
    let at = |key| given(order, key).map(|when| instant(when, offset));
    if let Some(patient) = given(order, "puuid") {
        out["subject"] = reference("Patient", patient);
    }
    if let Some(encounter) = given(order, "euuid") {
        out["encounter"] = reference("Encounter", encounter);
    }
    match (at("starts"), at("ends")) {
        (Some(start), Some(end)) => {
            out["occurrencePeriod"] = json!({ "start": start, "end": end });
        }
        (Some(start), None) => out["occurrenceDateTime"] = json!(start),
        (None, _) => {}
    }
    if let Some(ordered) = at("date_ordered") {
        out["authoredOn"] = json!(ordered);
        out["meta"]["lastUpdated"] = json!(ordered);
    }
    if let Some(provider) = given(order, "provider_uuid") {
        out["requester"] = reference("Practitioner", provider);
    }
    if let Some(laboratory) = given(order, "laboratory_uuid") {
        out["performer"] = json!([reference("Organization", laboratory)]);
    }
    if let Some(history) = given(order, "clinical_hx") {
        out["note"] = json!([{ "text": history }]);
    }
    if let Some(instructions) = given(order, "patient_instructions") {
        out["patientInstruction"] = json!(instructions);
    }
    let specimens: Vec<Value> = parts
        .specimens
        .iter()
        .filter_map(|s| given(s, "uuid"))
        .map(|id| reference("Specimen", id))
        .collect();
    if !specimens.is_empty() {
        out["specimen"] = Value::Array(specimens);
    }
}

/// The resource of an order (`FH7.123`).
async fn resource(
    conn: &mut PgConnection,
    order: &Map<String, Value>,
    offset: &str,
) -> Result<Value, openemr_db::Error> {
    let number = given(order, "id").unwrap_or_default();
    let parts = fhir_orders::parts(conn, number).await?;
    let mut out = json!({
        "resourceType": "ServiceRequest",
        "id": given(order, "uuid"),
        "meta": { "versionId": "1", "profile": [PROFILE] },
        "status": status(order),
        "intent": intent(order),
        "category": [category(order)],
    });
    if let Some(priority) = priority(order) {
        out["priority"] = json!(priority);
    }
    if let Some(performer) = performer_type(order) {
        out["performerType"] = performer;
    }
    tests(conn, &parts, &mut out).await?;
    let reasons = reasons(conn, order, &parts).await?;
    if !reasons.is_empty() {
        out["reasonCode"] = Value::Array(reasons);
    }
    details(order, &parts, offset, &mut out);
    Ok(out)
}

/// The resources of `search` that `asking` may see, one page of them.
async fn found(
    conn: &mut PgConnection,
    mut search: ByPatient,
    asking: Asking<'_>,
    entry: Option<Uuid>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [
        Table::ProcedureOrders,
        Table::ProcedureProviders,
        Table::ProcedureSpecimens,
        Table::Transactions,
        Table::PatientData,
        Table::Users,
        Table::FormEncounter,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.patients.push(vec![patient]);
    }
    // Each with whether it is a referral; orders come first (`FH7.122`).
    let mut rows = Vec::new();
    // A client limited to an address book entry has referrals alone
    // (`FH7.344`).
    let orders = match entry {
        Some(_) => Vec::new(),
        None => fhir_orders::search(conn, &search.ids, &search.patients).await?,
    };
    // Each part on its own column, as OpenEMR's services name them.
    for order in search.changed(conn, orders, "date_ordered").await? {
        let shown = match asking {
            Asking::Staff(username) => may_see(conn, username, &order).await?,
            Asking::Patient(_) => true,
        };
        if shown {
            rows.push((false, order));
        }
    }
    let referrals = fhir_referrals::search(conn, &search.ids, &search.patients, entry).await?;
    for record in search.changed(conn, referrals, "last_update").await? {
        rows.push((true, record));
    }
    let (offset, _) = patients::offset(conn).await?;
    let mut resources = Vec::new();
    for (referred, row) in search.page(rows) {
        resources.push(if referred {
            referral::resource(conn, &row, &offset).await?
        } else {
            resource(conn, &row, &offset).await?
        });
    }
    Ok(resources)
}

/// `GET /fhir/ServiceRequest/:uuid` (`FH7.122`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn one(
    conn: &mut PgConnection,
    id: &str,
    asking: Asking<'_>,
    entry: Option<Uuid>,
) -> Result<Response, openemr_db::Error> {
    let Some(uuid) = full_uuid(id) else {
        return Ok(not_a_uuid());
    };
    let mut resources = found(conn, ByPatient::one(uuid), asking, entry).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/ServiceRequest` (`FH7.122`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn list(
    conn: &mut PgConnection,
    site: &str,
    query: Option<&str>,
    asking: Asking<'_>,
    entry: Option<Uuid>,
) -> Result<Response, openemr_db::Error> {
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    // Not yet built (`FH7.125`).
    let unbuilt = ["category", "code", "authored", "status", "intent"];
    if pairs.iter().any(|(key, _)| {
        unbuilt.contains(&key.split_once(':').map_or(key.as_str(), |(name, _)| name))
    }) {
        return Ok(refused(&crate::fhir_search::Refused::NotBuilt));
    }
    let search = match by_patient_changed(&pairs) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, search, asking, entry).await?;
    bundle(conn, site, "ServiceRequest", resources).await
}

#[cfg(test)]
mod tests {
    use super::{performer_type, priority, status};
    use serde_json::json;

    #[test]
    fn nothing_is_guessed_about_priority_or_performer() {
        let order = json!({"order_priority": "whenever", "procedure_order_type": "imaging"});
        let order = order.as_object().expect("object");
        assert!(priority(order).is_none());
        assert!(performer_type(order).is_none());
        let urgent = json!({"order_priority": "HIGH", "order_status": "canceled"});
        let urgent = urgent.as_object().expect("object");
        assert_eq!(priority(urgent), Some("urgent"));
        assert_eq!(status(urgent), "revoked");
    }
}
