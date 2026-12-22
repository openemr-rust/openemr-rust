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
    /// Each telecom or address parameter, its values (`FH7.323`).
    parts: Vec<(&'static str, Vec<String>)>,
}

/// The telecom and address parameters, and whether each is a token (a whole
/// value) rather than a string (its start).
const PARTS: [(&str, bool); 7] = [
    ("email", true),
    ("phone", true),
    ("telecom", true),
    ("address", false),
    ("address-city", false),
    ("address-postalcode", false),
    ("address-state", false),
];

/// The columns of `source` that `parameter` searches, from each service's
/// search definitions; `None` where the service has no such parameter and
/// so drops it (`MappedServiceTrait::searchAllServicesWithSupportedFields`).
fn columns(source: Source, parameter: &str) -> Option<&'static [&'static str]> {
    let telecom = !matches!(source, Source::Insurer | Source::Laboratory);
    Some(match parameter {
        "email" if telecom => &["email"],
        "phone" if telecom => &["phone"],
        "telecom" if telecom => &["email", "phone"],
        "address" => match source {
            Source::Facility => &["line1", "postal_code", "city", "state", "country"],
            Source::Insurer => &["line1", "line2", "postal_code", "city", "state", "country"],
            Source::AddressBook => &["line1", "line2", "postal_code", "city", "state"],
            Source::Laboratory => return None,
        },
        _ if source == Source::Laboratory => return None,
        "address-city" => &["city"],
        "address-postalcode" => &["postal_code"],
        "address-state" => &["state"],
        _ => return None,
    })
}

/// Whether `row` of `source` meets every telecom and address parameter its
/// service has.
fn meets(search: &Search, source: Source, row: &Map<String, Value>) -> bool {
    search.parts.iter().all(|(parameter, values)| {
        let Some(columns) = columns(source, parameter) else {
            return true;
        };
        let whole = PARTS
            .iter()
            .any(|(name, token)| name == parameter && *token);
        columns.iter().any(|column| {
            given(row, column)
                .map(str::to_lowercase)
                .is_some_and(|value| {
                    values.iter().any(|v| {
                        if whole {
                            value == *v
                        } else {
                            value.starts_with(v)
                        }
                    })
                })
        })
    })
}

/// The search of the parameters `pairs` (`FH7.78`, `FH7.81`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let (mut names, mut rest, mut parts) = (Vec::new(), Vec::new(), Vec::new());
    for (key, value) in pairs {
        if let Some((parameter, token)) = PARTS.iter().find(|(name, _)| name == key) {
            let values: Vec<String> = value
                .split(',')
                .filter(|v| !v.is_empty())
                .map(|v| {
                    // A token's system before `|` is not compared.
                    let v = if *token {
                        v.split_once('|').map_or(v, |(_, code)| code)
                    } else {
                        v
                    };
                    v.to_lowercase()
                })
                .collect();
            if !values.is_empty() {
                parts.push((*parameter, values));
            }
            continue;
        }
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
            _ if key.starts_with("name:")
                || PARTS
                    .iter()
                    .any(|(name, _)| key.starts_with(&format!("{name}:"))) =>
            {
                return Err(Refused::NotBuilt);
            }
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    Ok(Search {
        by: by_patient_changed(&rest)?,
        names,
        parts,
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
            if named && meets(&search, source, &row) {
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
        ..Search::default()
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
    use super::{Source, meets, resource, search};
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

    #[test]
    fn each_kind_takes_only_the_parameters_its_service_has() {
        let row = json!({"email": "A@Example.org", "line2": "Unit 3", "city": "Testville"});
        let row = row.as_object().expect("object");
        let finds = |key: &str, value: &str, source: Source| {
            let search = search(&[(key.to_owned(), value.to_owned())]).expect("built");
            meets(&search, source, row)
        };
        assert!(
            finds("email", "mailto|a@example.org", Source::Facility),
            "FH7.323"
        );
        assert!(!finds("email", "a@example", Source::Facility));
        // An insurer and a laboratory have no e-mail to search, so pass it over.
        assert!(finds("email", "nobody@example.org", Source::Insurer));
        assert!(finds("address", "nowhere", Source::Laboratory));
        assert!(finds("address", "unit", Source::Insurer));
        assert!(!finds("address", "unit", Source::Facility));
        assert!(finds("address-city", "TEST", Source::AddressBook));
        assert!(search(&[("address:exact".to_owned(), "x".to_owned())]).is_err());
    }
}
