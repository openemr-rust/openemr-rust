//! The FHIR `Practitioner` resource (`fhir:FH7.73`–`FH7.77`), as OpenEMR's
//! `FhirPractitionerService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_practitioners;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::{Asking, given};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, full_uuid, not_a_uuid, refused,
};

/// The columns of a user a patient may see (`UsersRowPatientAllowlist`).
const DIRECTORY: [&str; 9] = [
    "uuid",
    "active",
    "last_updated",
    "fname",
    "mname",
    "lname",
    "title",
    "phonew1",
    "npi",
];

fn data_missing() -> Value {
    let url = "http://hl7.org/fhir/StructureDefinition/data-absent-reason";
    json!({ "extension": [{ "valueCode": "unknown", "url": url }] })
}

/// The official name, and the narrative of it.
pub(crate) fn name(record: &Map<String, Value>) -> (Value, Option<Value>) {
    let words: Vec<&str> = ["fname", "lname"]
        .into_iter()
        .filter_map(|key| given(record, key))
        .collect();
    if words.iter().all(|w| w.trim().is_empty()) {
        return (data_missing(), None);
    }
    let mut name = json!({ "use": "official" });
    if let Some(title) = given(record, "title") {
        name["prefix"] = json!([title]);
    }
    if let Some(family) = given(record, "lname") {
        name["family"] = json!(family);
    }
    let first: Vec<&str> = ["fname", "mname"]
        .into_iter()
        .filter_map(|key| given(record, key))
        .collect();
    if !first.is_empty() {
        name["given"] = json!(first);
    }
    let text = words
        .join(" ")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let div = format!("<div xmlns=\"http://www.w3.org/1999/xhtml\"> <p>{text}</p></div>");
    (name, Some(json!({ "status": "generated", "div": div })))
}

/// The address, from when the user was last changed.
pub(crate) fn address(record: &Map<String, Value>, offset: &str) -> Option<Value> {
    let mut out = Map::new();
    if let Some(street) = given(record, "street") {
        out.insert("line".to_owned(), json!([street]));
    }
    for (key, member) in [
        ("city", "city"),
        ("state", "state"),
        ("zip", "postalCode"),
        ("country_code", "country"),
    ] {
        if let Some(value) = given(record, key) {
            out.insert(member.to_owned(), json!(value));
        }
    }
    if out.is_empty() {
        return None;
    }
    if let Some(changed) = given(record, "last_updated") {
        let start = format!("{}.000{offset}", changed.replacen(' ', "T", 1));
        out.insert("period".to_owned(), json!({ "start": start }));
    }
    Some(Value::Object(out))
}

pub(crate) fn telecom(record: &Map<String, Value>) -> Vec<Value> {
    [
        ("phone", "phone", "home"),
        ("phonew1", "phone", "work"),
        ("phonecell", "phone", "mobile"),
        ("email", "email", "home"),
    ]
    .into_iter()
    .filter_map(|(key, system, purpose)| {
        let value = given(record, key)?;
        Some(json!({ "system": system, "value": value, "use": purpose }))
    })
    .collect()
}

/// The resource of a practitioner (`FH7.74`), `offset` the database
/// session's.
fn resource(record: &Map<String, Value>, offset: &str) -> Value {
    let (name, text) = name(record);
    let identifier = given(record, "npi").map_or_else(
        data_missing,
        |npi| json!({ "system": "http://hl7.org/fhir/sid/us-npi", "value": npi }),
    );
    let mut out = json!({
        "resourceType": "Practitioner",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1" },
        "active": record.get("active").and_then(Value::as_str) == Some("1"),
        "name": [name],
        "identifier": [identifier],
    });
    if let Some(changed) = given(record, "last_updated") {
        out["meta"]["lastUpdated"] = json!(format!("{}{offset}", changed.replacen(' ', "T", 1)));
    }
    if let Some(text) = text {
        out["text"] = text;
    }
    if let Some(address) = address(record, offset) {
        out["address"] = json!([address]);
    }
    let telecom = telecom(record);
    if !telecom.is_empty() {
        out["telecom"] = Value::Array(telecom);
    }
    out
}

/// A search: by id and page, the name starts wanted, and whether active.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Search {
    pub(crate) by: ByPatient,
    pub(crate) names: Vec<(&'static [&'static str], Vec<String>)>,
    pub(crate) active: Vec<Vec<bool>>,
}

/// The search of the parameters `pairs` (`FH7.73`, `FH7.77`); `directory` is
/// a patient's view, where other parameters are ignored (`FH7.75`).
pub(crate) fn search(pairs: &[(String, String)], directory: bool) -> Result<Search, Refused> {
    let mut search = Search::default();
    let mut rest = Vec::new();
    for (key, value) in pairs {
        let values: Vec<String> = value
            .split(',')
            .filter(|v| !v.is_empty())
            .map(str::to_lowercase)
            .collect();
        let columns: &'static [&'static str] = match key.as_str() {
            "name" => &["title", "fname", "mname", "lname"],
            "family" => &["lname"],
            "given" => &["fname", "mname"],
            "active" => {
                if !values.is_empty() {
                    search
                        .active
                        .push(values.iter().map(|v| v == "true" || v == "1").collect());
                }
                continue;
            }
            "_id" | "_count" | "_offset" => {
                rest.push((key.clone(), value.clone()));
                continue;
            }
            _ if directory => continue,
            "email" | "phone" | "telecom" | "address" | "address-city" | "address-postalcode"
            | "address-state" => return Err(Refused::NotBuilt),
            _ if key.contains(':') => return Err(Refused::NotBuilt),
            _ => {
                rest.push((key.clone(), value.clone()));
                continue;
            }
        };
        if !values.is_empty() {
            search.names.push((columns, values));
        }
    }
    search.by = by_patient_changed(&rest)?;
    Ok(search)
}

pub(crate) fn meets(search: &Search, record: &Map<String, Value>) -> bool {
    let active = record.get("active").and_then(Value::as_str) == Some("1");
    search.active.iter().all(|set| set.contains(&active))
        && search.names.iter().all(|(columns, starts)| {
            columns.iter().any(|column| {
                given(record, column)
                    .map(str::to_lowercase)
                    .is_some_and(|value| starts.iter().any(|s| value.starts_with(s)))
            })
        })
}

/// The resources of `search`, as `asking` may see them, one page of them.
async fn found(
    conn: &mut PgConnection,
    search: Search,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Users).await?;
    let rows = fhir_practitioners::search(conn, &search.by.ids).await?;
    let mut rows = search.by.changed(conn, rows, "last_updated").await?;
    if matches!(asking, Asking::Patient(_)) {
        for row in &mut rows {
            row.retain(|column, _| DIRECTORY.contains(&column.as_str()));
        }
    }
    rows.retain(|row| meets(&search, row));
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(search
        .by
        .page(rows)
        .iter()
        .map(|row| resource(row, &offset))
        .collect())
}

/// `GET /fhir/Practitioner/:uuid` (`FH7.73`).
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

/// `GET /fhir/Practitioner` (`FH7.73`).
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
    let search = match search(&pairs, matches!(asking, Asking::Patient(_))) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, search, asking).await?;
    bundle(conn, site, "Practitioner", resources).await
}

#[cfg(test)]
mod tests {
    use super::{Refused, meets, resource, search};
    use serde_json::json;

    #[test]
    fn a_practitioner_has_their_address_and_numbers() {
        let record = json!({
            "uuid": "u", "active": "1", "fname": "<b>", "lname": "Synthetic",
            "street": "1 Synthetic Way", "zip": "00000", "phone": "555-0100",
            "last_updated": "2025-01-02 03:04:05",
        });
        let out = resource(record.as_object().expect("object"), "+00:00");
        assert_eq!(out["address"][0]["postalCode"], "00000");
        assert_eq!(
            out["address"][0]["period"]["start"],
            "2025-01-02T03:04:05.000+00:00"
        );
        assert_eq!(out["telecom"][0]["use"], "home");
        let div = out["text"]["div"].as_str().expect("div");
        assert!(div.contains("&lt;b&gt; Synthetic"), "{div}");
    }

    #[test]
    fn a_patient_cannot_search_by_what_it_cannot_see() {
        let pairs = [("email".to_owned(), "x".to_owned())];
        assert_eq!(search(&pairs, false), Err(Refused::NotBuilt));
        let seen = search(&pairs, true).expect("ignored");
        let record = json!({"active": "1"});
        assert!(meets(&seen, record.as_object().expect("object")));
    }
}
