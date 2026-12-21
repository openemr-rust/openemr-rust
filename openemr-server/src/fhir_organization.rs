//! The FHIR `Organization` resource (`fhir:FH7.78`–`FH7.81`), as OpenEMR's
//! organization services build it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_organizations::{self, SOURCES, Source};
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::{coding, given};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, full_uuid, not_a_uuid, refused,
};

const CLIA: &str = "urn:oid:2.16.840.1.113883.4.7";

fn identifiers(source: Source, record: &Map<String, Value>) -> Vec<Value> {
    let npi = "http://hl7.org/fhir/sid/us-npi";
    let cms = "http://hl7.org/fhir/v2/0203";
    let kept: &[(&str, &str)] = match source {
        Source::Facility => &[("npi", npi), ("clia", CLIA)],
        Source::Insurer => &[("cms_id", cms), ("alt_cms_id", cms)],
        Source::Laboratory | Source::AddressBook => &[("npi", npi)],
    };
    kept.iter()
        .filter_map(|(key, system)| {
            let value = given(record, key)?;
            Some(json!({ "system": system, "value": value }))
        })
        .collect()
}

/// The address; an insurer's country counts only with a street part.
fn address(source: Source, record: &Map<String, Value>) -> Option<Value> {
    let mut out = Map::new();
    let lines: Vec<&str> = ["line1", "line2"]
        .into_iter()
        .filter_map(|key| given(record, key))
        .collect();
    if !lines.is_empty() {
        out.insert("line".to_owned(), json!(lines));
    }
    for (key, member) in [
        ("city", "city"),
        ("state", "state"),
        ("postal_code", "postalCode"),
        ("country", "country"),
    ] {
        if let Some(value) = given(record, key) {
            out.insert(member.to_owned(), json!(value));
        }
    }
    if source == Source::Insurer && out.keys().all(|k| k == "country") {
        return None;
    }
    (!out.is_empty()).then(|| Value::Object(out))
}

fn telecom(source: Source, record: &Map<String, Value>) -> Vec<Value> {
    let order: &[&str] = match source {
        Source::Facility => &["phone", "email", "fax"],
        Source::Insurer => &["phone", "fax"],
        Source::Laboratory => &[],
        Source::AddressBook => &["phone", "fax", "email", "url"],
    };
    order
        .iter()
        .filter_map(|system| {
            let value = given(record, system)?;
            Some(json!({ "system": system, "value": value, "use": "work" }))
        })
        .collect()
}

fn narrative(name: &str) -> Value {
    let text = name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let div = format!("<div xmlns=\"http://www.w3.org/1999/xhtml\"> <p>{text}</p></div>");
    json!({ "status": "generated", "div": div })
}

/// The resource of an organization of `source` (`FH7.79`), `offset` the
/// database session's.
fn resource(source: Source, record: &Map<String, Value>, offset: &str) -> Value {
    let name = record.get("name").and_then(Value::as_str);
    let mut out = json!({
        "resourceType": "Organization",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1" },
        "active": record.get("active").and_then(Value::as_str) == Some("1"),
    });
    out["name"] = name.map_or_else(
        || {
            let url = "http://hl7.org/fhir/StructureDefinition/data-absent-reason";
            json!({ "extension": [{ "valueCode": "unknown", "url": url }] })
        },
        |name| json!(name),
    );
    if let Some(changed) = given(record, "last_updated") {
        out["meta"]["lastUpdated"] = json!(format!("{}{offset}", changed.replacen(' ', "T", 1)));
    }
    let kind = match source {
        Source::Facility | Source::Laboratory => Some(("prov", "Healthcare Provider")),
        Source::Insurer => Some(("ins", "Insurance Company")),
        Source::AddressBook => None,
    };
    if let Some((code, display)) = kind {
        let system = "http://terminology.hl7.org/CodeSystem/organization-type";
        out["type"] = json!([{ "coding": [coding(system, code, Some(display))] }]);
        if let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) {
            out["text"] = narrative(name);
        }
    }
    let identifiers = identifiers(source, record);
    if !identifiers.is_empty() {
        out["identifier"] = Value::Array(identifiers);
    }
    let telecom = telecom(source, record);
    if !telecom.is_empty() {
        out["telecom"] = Value::Array(telecom);
    }
    if let Some(address) = address(source, record) {
        out["address"] = json!([address]);
    }
    out
}

/// A search: by id and page, and the name starts wanted.
#[derive(Debug, Default, PartialEq, Eq)]
struct Search {
    by: ByPatient,
    names: Vec<Vec<String>>,
}

/// The search of the parameters `pairs` (`FH7.78`, `FH7.81`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let (mut names, mut rest) = (Vec::new(), Vec::new());
    for (key, value) in pairs {
        match key.as_str() {
            "name" => {
                let starts: Vec<String> = value
                    .split(',')
                    .filter(|v| !v.is_empty())
                    .map(str::to_lowercase)
                    .collect();
                if !starts.is_empty() {
                    names.push(starts);
                }
            }
            "email" | "phone" | "telecom" | "address" | "address-city" | "address-postalcode"
            | "address-state" => return Err(Refused::NotBuilt),
            _ if key.starts_with("name:") => return Err(Refused::NotBuilt),
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    Ok(Search {
        by: by_patient_changed(&rest)?,
        names,
    })
}

/// The organizations of `search`, one page of them.
async fn found(conn: &mut PgConnection, search: Search) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [
        Table::Facility,
        Table::InsuranceCompanies,
        Table::ProcedureProviders,
        Table::Users,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    let mut rows = Vec::new();
    for source in SOURCES {
        for row in fhir_organizations::search(conn, source, &search.by.ids).await? {
            let name = given(&row, "name").map(str::to_lowercase);
            let named = search.names.iter().all(|starts| {
                name.as_ref()
                    .is_some_and(|n| starts.iter().any(|s| n.starts_with(s)))
            });
            if named {
                rows.push((source, row));
            }
        }
    }
    // Every kind on its `last_updated`, as OpenEMR's services name it.
    let rows = search
        .by
        .changed_by(conn, rows, |(_, row)| {
            row.get("last_updated").and_then(Value::as_str)
        })
        .await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(search
        .by
        .page(rows)
        .iter()
        .map(|(source, row)| resource(*source, row, &offset))
        .collect())
}

/// `GET /fhir/Organization/:uuid` (`FH7.78`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn one(conn: &mut PgConnection, id: &str) -> Result<Response, openemr_db::Error> {
    let Some(uuid) = full_uuid(id) else {
        return Ok(not_a_uuid());
    };
    let by_id = Search {
        by: ByPatient::one(uuid),
        names: Vec::new(),
    };
    let mut resources = found(conn, by_id).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/Organization` (`FH7.78`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn list(
    conn: &mut PgConnection,
    site: &str,
    query: Option<&str>,
) -> Result<Response, openemr_db::Error> {
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    let search = match search(&pairs) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, search).await?;
    bundle(conn, site, "Organization", resources).await
}

#[cfg(test)]
mod tests {
    use super::{Source, resource};
    use serde_json::json;

    #[test]
    fn an_address_has_no_made_up_period() {
        let record = json!({"name": "A <b> Clinic", "line1": "1 Synthetic Way", "country": "US"});
        let record = record.as_object().expect("object");
        let out = resource(Source::Facility, record, "+00:00");
        assert!(out["address"][0].get("period").is_none());
        let div = out["text"]["div"].as_str().expect("div");
        assert!(div.contains("A &lt;b&gt; Clinic"), "{div}");
        let listed = resource(Source::AddressBook, record, "+00:00");
        assert!(listed.get("type").is_none() && listed.get("text").is_none());
        let lone = json!({"name": "B", "country": "US"});
        let lone = resource(Source::Insurer, lone.as_object().expect("object"), "+00:00");
        assert!(lone.get("address").is_none());
    }
}
