//! The FHIR `Coverage` resource (`fhir:FH7.158`–`FH7.161`), as OpenEMR's
//! `FhirCoverageService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_coverages;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::{Asking, coding, given, instant};
use crate::fhir_report::{Code, token_codes, token_has};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, full_uuid, not_a_uuid, refused,
};

const PROFILE: &str = "http://hl7.org/fhir/us/core/StructureDefinition/us-core-coverage";
const CLASSES: &str = "http://terminology.hl7.org/CodeSystem/coverage-class";
const ABSENT: &str = "http://terminology.hl7.org/CodeSystem/data-absent-reason";

/// Whether the policy is in force today (`FH7.160`).
fn status(record: &Map<String, Value>) -> &'static str {
    if given(record, "not_begun").is_some() {
        "draft"
    } else if given(record, "ended").is_some() {
        "cancelled"
    } else {
        "active"
    }
}

/// The insurer's source of payment, else a kind from its type.
fn kind(record: &Map<String, Value>) -> Value {
    let number = |key| {
        given(record, key)
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|n| *n > 0)
    };
    let kind = number("insurer_type");
    // Type 8 is self-pay, whose source of payment is 81.
    let source = number("source_of_payment").or_else(|| (kind == Some(8)).then_some(81));
    if let Some(source) = source {
        let system = "https://nahdo.org/sopt";
        return json!({ "coding": [coding(system, &source.to_string(), None)] });
    }
    let (code, display) = match kind {
        Some(2..=5 | 15 | 22..=24) => ("PUBLICPOL", "public healthcare"),
        Some(7 | 25) => ("WCBPOL", "worker's compensation"),
        Some(16) => ("AUTOPOL", "automobile"),
        Some(18) => ("DIS", "disability insurance policy"),
        _ => ("HIP", "health insurance plan policy"),
    };
    let system = "http://terminology.hl7.org/CodeSystem/v3-ActCode";
    json!({ "coding": [coding(system, code, Some(display))] })
}

/// The subscriber's relationship to the patient, else unknown.
fn relationship(record: &Map<String, Value>) -> Value {
    let Some(stored) = given(record, "relationship") else {
        return json!({ "coding": [coding(ABSENT, "unknown", Some("Unknown"))] });
    };
    let code = match stored.to_lowercase().as_str() {
        "self" => ("self", "Self"),
        "spouse" => ("spouse", "Spouse"),
        "child" => ("child", "Child"),
        "parent" => ("parent", "Parent"),
        "common" => ("common", "Common"),
        _ => ("other", "Other"),
    };
    let system = "http://terminology.hl7.org/CodeSystem/subscriber-relationship";
    json!({ "coding": [coding(system, code.0, Some(code.1))] })
}

/// The group and the plan.
fn classes(record: &Map<String, Value>) -> Vec<Value> {
    let plan = given(record, "plan_name");
    let of = |code: &str, display: &str, value: &str| {
        let mut out = json!({
            "type": { "coding": [coding(CLASSES, code, Some(display))] },
            "value": value,
        });
        if let Some(plan) = plan {
            out["name"] = json!(plan);
        }
        out
    };
    let group = given(record, "group_number").map(|g| of("group", "Group", g));
    group
        .into_iter()
        .chain(plan.map(|p| of("plan", "Plan", p)))
        .collect()
}

/// A copayment of at least a cent.
fn copay(record: &Map<String, Value>) -> Option<Value> {
    let amount: f64 = record.get("copay")?.as_str()?.trim().parse().ok()?;
    if !(amount.is_finite() && amount >= 0.01) {
        return None;
    }
    let value: serde_json::Number = format!("{amount}").parse().ok()?;
    let system = "http://terminology.hl7.org/CodeSystem/coverage-copay-type";
    Some(json!({
        "type": { "coding": [coding(system, "copay", Some("Copay"))] },
        "valueMoney": { "value": value, "currency": "USD" },
    }))
}

/// The member number, and the policy type when there is one.
fn identifiers(record: &Map<String, Value>) -> Vec<Value> {
    let types = "http://terminology.hl7.org/CodeSystem/v2-0203";
    let mut member = json!({
        "type": { "coding": [coding(types, "MB", Some("Member Number"))] },
    });
    match given(record, "policy_number") {
        Some(number) => member["value"] = json!(number),
        None => {
            member["extension"] = json!([{
                "valueCode": "unknown",
                "url": "http://hl7.org/fhir/StructureDefinition/data-absent-reason",
            }]);
        }
    }
    let kind = given(record, "policy_type")
        .map(|kind| json!({ "system": "http://openemr.org/fhir/policy-type", "value": kind }));
    std::iter::once(member).chain(kind).collect()
}

/// When the policy runs.
fn period(record: &Map<String, Value>, offset: &str, out: &mut Value) {
    let day = |key| given(record, key).map(|d| instant(&format!("{d} 00:00:00"), offset));
    for (key, member) in [("starts", "start"), ("ends", "end")] {
        if let Some(when) = day(key) {
            out["period"][member] = json!(when);
        }
    }
    // OpenEMR gives the start as when the record changed; there is no other.
    if let Some(start) = day("starts") {
        out["meta"]["lastUpdated"] = json!(start);
    }
}

/// The resource of a policy (`FH7.159`).
fn resource(record: &Map<String, Value>, offset: &str) -> Value {
    let mut out = json!({
        "resourceType": "Coverage",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1", "profile": [PROFILE] },
        "identifier": identifiers(record),
        "status": status(record),
        "type": kind(record),
        "relationship": relationship(record),
    });
    if let Some(number) = given(record, "policy_number") {
        out["subscriberId"] = json!(number);
    }
    if let Some(patient) = given(record, "puuid") {
        out["beneficiary"] = json!({ "reference": format!("Patient/{patient}") });
    }
    if given(record, "relationship").is_some_and(|r| !r.eq_ignore_ascii_case("self")) {
        out["dependent"] = json!("1");
    }
    period(record, offset, &mut out);
    if let Some(insurer) = given(record, "insurer_uuid") {
        out["payor"] = json!([{ "reference": format!("Organization/{insurer}") }]);
    }
    let classes = classes(record);
    if !classes.is_empty() {
        out["class"] = Value::Array(classes);
    }
    let rank = match given(record, "type") {
        Some("primary") => Some(1),
        Some("secondary") => Some(2),
        Some("tertiary") => Some(3),
        _ => None,
    };
    if let Some(rank) = rank {
        out["order"] = json!(rank);
    }
    if let Some(copay) = copay(record) {
        out["costToBeneficiary"] = json!([copay]);
    }
    out
}

/// A search: by id, patient and change, and each token parameter's column
/// with its codes.
#[derive(Debug, Default)]
struct Search {
    by: ByPatient,
    tokens: Vec<(&'static str, Vec<Code>)>,
}

/// The search of `pairs` (`FH7.158`, `FH7.331`): `payor` the insurer's id as
/// stored, `type` the policy's rank.
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let (mut rest, mut tokens) = (Vec::new(), Vec::new());
    for (key, value) in pairs {
        let values: Vec<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
        match key.as_str() {
            "payor" => tokens.push(("provider", token_codes(&values))),
            "type" => tokens.push(("type", token_codes(&values))),
            "status" => return Err(Refused::NotBuilt),
            _ if key.contains(':') && !key.starts_with("_lastUpdated") => {
                return Err(Refused::NotBuilt);
            }
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    Ok(Search {
        by: by_patient_changed(&rest)?,
        tokens,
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
    for table in [
        Table::InsuranceData,
        Table::InsuranceCompanies,
        Table::PatientData,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.patients.push(vec![patient]);
    }
    let mut rows = fhir_coverages::search(conn, &search.ids, &search.patients).await?;
    rows.retain(|row| {
        tokens
            .iter()
            .all(|(column, codes)| token_has(given(row, column), codes))
    });
    let rows = search.changed(conn, rows, "starts").await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(search
        .page(rows)
        .iter()
        .map(|row| resource(row, &offset))
        .collect())
}

/// `GET /fhir/Coverage/:uuid` (`FH7.158`).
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

/// `GET /fhir/Coverage` (`FH7.158`).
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
    bundle(conn, site, "Coverage", resources).await
}

#[cfg(test)]
mod tests {
    use super::{copay, kind, search, status};
    use crate::fhir_report::token_has;

    #[test]
    fn a_payor_is_the_insurers_id_as_stored_and_status_is_not_built() {
        let of = |k: &str, v: &str| search(&[(k.to_owned(), v.to_owned())]);
        let payor = of("payor", "9851").expect("built");
        assert_eq!(payor.tokens[0].0, "provider");
        assert!(token_has(Some("9851"), &payor.tokens[0].1));
        assert!(!token_has(Some("9851.5"), &payor.tokens[0].1));
        let reference = of("payor", "Organization/9851").expect("built");
        assert!(!token_has(Some("9851"), &reference.tokens[0].1));
        assert!(token_has(
            Some("Primary"),
            &of("type", "primary").expect("built").tokens[0].1
        ));
        assert!(of("status", "active").is_err());
        assert!(of("type:not", "primary").is_err());
    }
    use serde_json::json;

    #[test]
    fn an_ended_policy_is_not_in_force_whether_or_not_it_has_a_start() {
        let of = |record: serde_json::Value| record.as_object().expect("object").clone();
        assert_eq!(status(&of(json!({"ended": "1"}))), "cancelled");
        assert_eq!(status(&of(json!({"not_begun": "1"}))), "draft");
        assert_eq!(status(&of(json!({}))), "active");
        assert_eq!(
            kind(&of(json!({"insurer_type": "8"})))["coding"][0]["code"],
            "81"
        );
        assert!(copay(&of(json!({"copay": "0"}))).is_none());
        assert!(copay(&of(json!({"copay": "twenty"}))).is_none());
    }
}
