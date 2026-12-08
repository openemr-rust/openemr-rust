//! The FHIR `DocumentReference` resource for clinical notes
//! (`fhir:FH7.132`–`FH7.135`), as OpenEMR's
//! `DocumentReference/FhirClinicalNotesService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_notes::{self, Kind};
use openemr_db::prescriptions::business_entity;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_encounter::{Asking, coding, given, instant};
use crate::fhir_report::note;
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient, dates, full_uuid, not_a_uuid, on, refused,
};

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

/// A search: by id and patient, and the days.
#[derive(Debug, Default)]
struct Search {
    by: ByPatient,
    days: Vec<Vec<(openemr_db::patients::Born, String, String)>>,
}

/// The search of the parameters `pairs` (`FH7.132`, `FH7.135`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let (mut days, mut rest) = (Vec::new(), Vec::new());
    let mut notes = false;
    for (key, value) in pairs {
        let values: Vec<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
        match key.as_str() {
            "category" if !values.is_empty() => {
                if values
                    .iter()
                    .any(|v| v.rsplit('|').next() != Some("clinical-note"))
                {
                    return Err(Refused::NotBuilt);
                }
                notes = true;
            }
            "category" => {}
            "date" => {
                if !values.is_empty() {
                    days.push(dates("date", &values)?);
                }
            }
            "type" => return Err(Refused::NotBuilt),
            _ if key.contains(':') => return Err(Refused::NotBuilt),
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    let by = by_patient(&rest)?;
    if !notes && by.ids.is_empty() {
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
    let mut notes =
        fhir_notes::search(conn, Kind::Documents, &search.by.ids, &search.by.patients).await?;
    notes.retain(|record| {
        let day = given(record, "date");
        search
            .days
            .iter()
            .all(|periods| day.is_some_and(|day| on(day, periods)))
    });
    let entity = business_entity(conn).await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let mut resources = Vec::new();
    for record in search.by.page(notes) {
        let kind = note::code(conn, &record).await?;
        resources.push(resource(&record, &kind, entity, &offset));
    }
    Ok(resources)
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
        days: Vec::new(),
    };
    let mut resources = found(conn, by_id, asking).await?;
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
    let resources = found(conn, search, asking).await?;
    bundle(conn, site, "DocumentReference", resources).await
}

#[cfg(test)]
mod tests {
    use super::search;

    #[test]
    fn a_search_that_could_mean_filed_documents_is_refused() {
        let of = |pairs: &[(&str, &str)]| {
            let pairs: Vec<(String, String)> = pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect();
            search(&pairs).is_ok()
        };
        assert!(of(&[("category", "clinical-note")]));
        assert!(!of(&[]));
        assert!(!of(&[("category", "clinical-note,advance-directive")]));
        assert!(!of(&[("category", "clinical-note"), ("type", "34109-9")]));
    }
}
