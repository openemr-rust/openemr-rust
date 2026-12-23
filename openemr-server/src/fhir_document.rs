//! The FHIR `DocumentReference` resource for clinical notes
//! (`fhir:FH7.132`–`FH7.135`), as OpenEMR's
//! `DocumentReference/FhirClinicalNotesService` builds it, and for filed
//! documents ([`filed`]).

mod filed;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_files;
use openemr_db::fhir_notes::{self, Kind};
use openemr_db::prescriptions::business_entity;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_encounter::{Asking, coding, given, instant};
use crate::fhir_report::{Code, note, note_has, routed_by, token_codes};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, dates, full_uuid, not_a_uuid, on, refused,
};
use crate::oauth::{SITE, Settings};

const PROFILE: &str = "http://hl7.org/fhir/us/core/StructureDefinition/us-core-documentreference";

fn reference(kind: &str, id: &str) -> Value {
    json!({ "reference": format!("{kind}/{id}"), "type": kind })
}

/// The text as an attachment, else data-absent.
fn content(record: &Map<String, Value>) -> Value {
    if given(record, "description").is_none() {
        return note::text(record);
    }
    let formats = "http://ihe.net/fhir/ValueSet/IHE.FormatCode.codesystem";
    let sufficient = "urn:ihe:iti:xds:2017:mimeTypeSufficient";
    json!({
        "attachment": note::text(record),
        "format": coding(formats, sufficient, Some("mimeType Sufficient")),
    })
}

/// The practitioner who wrote it, if one did, and the organization.
fn authors(record: &Map<String, Value>, custodian: Option<&Value>) -> Vec<Value> {
    given(record, "author_uuid")
        .map(|id| reference("Practitioner", id))
        .into_iter()
        .chain(custodian.cloned())
        .collect()
}

/// The resource of a note document (`FH7.133`), with its `kind` of note.
fn resource(
    record: &Map<String, Value>,
    kind: &Value,
    entity: Option<Uuid>,
    offset: &str,
) -> Value {
    let profiles = ["", "|3.1.1", "|7.0.0", "|8.0.0"].map(|v| format!("{PROFILE}{v}"));
    let section = "http://hl7.org/fhir/us/core/CodeSystem/us-core-documentreference-category";
    let mut out = json!({
        "resourceType": "DocumentReference",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1", "profile": profiles },
        "identifier": [{ "value": given(record, "uuid") }],
        "status": "current",
        "type": kind,
        "category": [{ "coding": [coding(section, "clinical-note", Some("Clinical Note"))] }],
        "content": [content(record)],
    });
    if let Some(changed) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    if let Some(patient) = given(record, "puuid") {
        out["subject"] = reference("Patient", patient);
    }
    if let Some(date) = given(record, "date") {
        out["date"] = json!(instant(&format!("{date} 00:00:00"), offset));
    }
    let custodian = entity.map(|e| reference("Organization", &e.to_string()));
    let authors = authors(record, custodian.as_ref());
    if !authors.is_empty() {
        out["author"] = Value::Array(authors);
    }
    if let Some(custodian) = custodian {
        out["custodian"] = custodian;
    }
    if let Some(encounter) = given(record, "euuid") {
        out["context"] = json!({ "encounter": [reference("Encounter", encounter)] });
        if let Some(began) = given(record, "encounter_date") {
            out["context"]["period"] = json!({ "start": instant(began, offset) });
        }
    }
    out
}

/// The one kind of document a search may ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Only {
    Notes,
    Directives,
}

/// A search: by id and patient, the one kind if one is named, the types and
/// the days.
#[derive(Debug, Default)]
struct Search {
    by: ByPatient,
    only: Option<Only>,
    /// Each `type` parameter's codes, of which a note has one of every set.
    types: Vec<Vec<Code>>,
    /// The first `type`'s code as `getServiceForCode` reads it (`FH7.328`).
    routed: Option<String>,
    days: Vec<Vec<(openemr_db::patients::Born, String, String)>>,
}

/// The kind a `category` names, if it is one built.
fn named(category: &str) -> Option<Only> {
    match category.rsplit('|').next() {
        Some("clinical-note") => Some(Only::Notes),
        Some("42348-3") => Some(Only::Directives),
        _ => None,
    }
}

/// The search of the parameters `pairs` (`FH7.132`, `FH7.135`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let (mut days, mut rest, mut types) = (Vec::new(), Vec::new(), Vec::new());
    let (mut only, mut routed) = (None, None);
    for (key, value) in pairs {
        let values: Vec<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
        match key.as_str() {
            "category" => {
                for category in &values {
                    // A kind not built, or two kinds at once.
                    let kind = named(category).filter(|k| only.is_none_or(|held| held == *k));
                    only = Some(kind.ok_or(Refused::NotBuilt)?);
                }
            }
            "date" => {
                if !values.is_empty() {
                    days.push(dates("date", &values)?);
                }
            }
            "type" => {
                routed.get_or_insert_with(|| routed_by(value));
                types.push(token_codes(&values));
            }
            _ if key.contains(':') => return Err(Refused::NotBuilt),
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    let by = by_patient_changed(&rest)?;
    Ok(Search {
        by,
        only,
        types,
        routed,
        days,
    })
}

/// Whether a record's date is on the days of the search.
fn on_the_days(search: &Search, record: &Map<String, Value>) -> bool {
    let day = given(record, "date").and_then(|d| d.get(..10));
    search
        .days
        .iter()
        .all(|periods| day.is_some_and(|day| on(day, periods)))
}

/// What a search asks for, once its `type` has chosen a service.
enum Asked {
    /// The kind, or every kind.
    Kind(Option<Only>),
    /// Nothing can be found.
    Nothing,
    /// The filed documents by type, not built.
    NotBuilt,
}

/// What `search` asks for, its `type` going to OpenEMR's service for the
/// first code (`FH7.328`).
async fn asked(conn: &mut PgConnection, search: &Search) -> Result<Asked, openemr_db::Error> {
    let Some(code) = &search.routed else {
        return Ok(Asked::Kind(search.only));
    };
    Ok(match search.only {
        // The directives' service takes no `type`, and so finds nothing.
        Some(Only::Directives) => Asked::Nothing,
        Some(Only::Notes) => Asked::Kind(Some(Only::Notes)),
        None if fhir_notes::is_note_type(conn, code).await? => Asked::Kind(Some(Only::Notes)),
        None if search.types.iter().any(Vec::is_empty) => Asked::Nothing,
        None => Asked::NotBuilt,
    })
}

/// The resources of `search` that `asking` may see, one page of them: notes,
/// then filed documents (`FH7.136`); none when it asks for what is not built.
async fn found(
    conn: &mut PgConnection,
    mut search: Search,
    asking: Asking<'_>,
) -> Result<Option<Vec<Value>>, openemr_db::Error> {
    for table in [
        Table::ClinicalNotes,
        Table::Documents,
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
    let only = match asked(conn, &search).await? {
        Asked::Kind(only) => only,
        Asked::Nothing => return Ok(Some(Vec::new())),
        Asked::NotBuilt => return Ok(None),
    };
    let (ids, patients) = (&search.by.ids, &search.by.patients);
    // Each with whether it is a filed document.
    let mut rows = Vec::new();
    if only != Some(Only::Directives) {
        for note in fhir_notes::search(conn, Kind::Documents, ids, patients).await? {
            let code = given(&note, "code").unwrap_or_default();
            if search.types.iter().all(|codes| note_has(code, codes)) {
                rows.push((false, note));
            }
        }
    }
    if only != Some(Only::Notes) {
        for file in fhir_files::search(conn, ids, patients).await? {
            if only.is_none() || given(&file, "directive").is_some() {
                rows.push((true, file));
            }
        }
    }
    rows.retain(|(_, record)| on_the_days(&search, record));
    // A note's day and a document's date, as OpenEMR's services name them.
    let rows = search
        .by
        .changed_by(conn, rows, |(_, record)| {
            record.get("date").and_then(serde_json::Value::as_str)
        })
        .await?;
    let entity = business_entity(conn).await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let base = Settings::read(conn).await?.site_address;
    let binaries = format!("{base}/apis/{SITE}/fhir/Binary");
    let mut resources = Vec::new();
    for (filed, record) in search.by.page(rows) {
        resources.push(if filed {
            filed::resource(conn, &record, (entity, &offset, &binaries)).await?
        } else {
            let kind = note::code(conn, &record).await?;
            resource(&record, &kind, entity, &offset)
        });
    }
    Ok(Some(resources))
}

/// `GET /fhir/DocumentReference/:uuid` (`FH7.132`).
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

/// `GET /fhir/DocumentReference` (`FH7.132`).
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
    bundle(conn, site, "DocumentReference", resources).await
}

#[cfg(test)]
mod tests {
    use super::search;

    #[test]
    fn a_search_for_a_kind_not_built_is_refused() {
        let of = |pairs: &[(&str, &str)]| {
            let pairs: Vec<(String, String)> = pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect();
            search(&pairs).is_ok()
        };
        assert!(of(&[("category", "clinical-note")]));
        assert!(of(&[]));
        assert!(of(&[("category", "http://loinc.org|42348-3")]));
        assert!(!of(&[("category", "clinical-note,42348-3")]));
        assert!(of(&[("category", "clinical-note"), ("type", "34109-9")]));
    }
}
