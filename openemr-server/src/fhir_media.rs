//! The FHIR `Media` resource (`fhir:FH7.187`–`FH7.189`), a patient's image or
//! video, as OpenEMR's `FhirMediaService` builds it from a filed document.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_files;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_binary::allowed;
use crate::fhir_encounter::{Asking, given, instant};
use crate::fhir_search::{ByPatient, bundle, by_patient_changed, full_uuid, not_a_uuid, refused};
use crate::oauth::{SITE, Settings};

/// The media types OpenEMR calls media.
const TYPES: [&str; 8] = [
    "application/dicom",
    "image/jpeg",
    "image/png",
    "image/gif",
    "image/bmp",
    "image/tiff",
    "video/mp4",
    "video/quicktime",
];

/// What else a search may ask: media types, and the starts of titles.
#[derive(Default)]
struct Search {
    by: ByPatient,
    types: Vec<Vec<String>>,
    titles: Vec<Vec<String>>,
}

/// The resource of a document (`FH7.188`); `binaries` is the base of the
/// files' URLs.
fn resource(record: &Map<String, Value>, binaries: &str, offset: &str) -> Value {
    let id = given(record, "uuid").unwrap_or_default();
    let mut content = json!({ "url": format!("{binaries}/{id}") });
    if let Some(kind) = given(record, "mimetype") {
        content["contentType"] = json!(kind);
    }
    if let Some(name) = given(record, "name") {
        content["title"] = json!(name);
    }
    let mut out = json!({
        "resourceType": "Media",
        "id": id,
        "meta": { "versionId": "1" },
        "status": "completed",
        "content": content,
    });
    if let Some(changed) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    if let Some(patient) = given(record, "puuid") {
        out["subject"] = json!({ "reference": format!("Patient/{patient}"), "type": "Patient" });
    }
    out
}

fn meets(search: &Search, record: &Map<String, Value>) -> bool {
    let kind = given(record, "mimetype").unwrap_or_default();
    let name = given(record, "name").unwrap_or_default().to_lowercase();
    TYPES.contains(&kind)
        && search.types.iter().all(|any| any.iter().any(|t| t == kind))
        && search.titles.iter().all(|any| {
            any.iter()
                .any(|start| name.starts_with(&start.to_lowercase()))
        })
}

async fn found(
    conn: &mut PgConnection,
    mut search: Search,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [
        Table::Documents,
        Table::PatientData,
        Table::Users,
        Table::FormEncounter,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.by.patients.push(vec![patient]);
    }
    let rows = fhir_files::search(conn, &search.by.ids, &search.by.patients).await?;
    let rows = search.by.changed(conn, rows, "date").await?;
    let mut shown = Vec::new();
    for row in rows.into_iter().filter(|row| meets(&search, row)) {
        // Staff have what their access to its categories and visit allows.
        if let Asking::Staff(username) = asking {
            let number = given(&row, "id").and_then(|n| n.parse().ok()).unwrap_or(0);
            if !allowed(conn, username, &row, number).await? {
                continue;
            }
        }
        shown.push(row);
    }
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let base = Settings::read(conn).await?.site_address;
    let binaries = format!("{base}/apis/{SITE}/fhir/Binary");
    Ok(search
        .by
        .page(shown)
        .iter()
        .map(|row| resource(row, &binaries, &offset))
        .collect())
}

/// `GET /fhir/Media/:uuid` (`FH7.187`).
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
    let search = Search {
        by: ByPatient::one(uuid),
        ..Search::default()
    };
    let mut resources = found(conn, search, asking).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/Media` (`FH7.187`).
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
    let mut search = Search::default();
    let mut rest = Vec::new();
    for (key, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()).into_owned() {
        let values: Vec<String> = value
            .split(',')
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .collect();
        match key.as_str() {
            "content-type" if !values.is_empty() => search.types.push(values),
            "title" if !values.is_empty() => search.titles.push(values),
            _ => rest.push((key, value)),
        }
    }
    search.by = match by_patient_changed(&rest) {
        Ok(by) => by,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, search, asking).await?;
    bundle(conn, site, "Media", resources).await
}

#[cfg(test)]
mod tests {
    use super::{Search, meets};
    use serde_json::json;

    #[test]
    fn only_images_and_videos_are_media() {
        let of = |kind: &str| json!({ "mimetype": kind, "name": "Synthetic.jpg" });
        let search = Search::default();
        for kind in ["image/jpeg", "video/mp4", "application/dicom"] {
            assert!(
                meets(&search, of(kind).as_object().expect("object")),
                "{kind}"
            );
        }
        for kind in ["text/plain", "application/pdf", ""] {
            assert!(
                !meets(&search, of(kind).as_object().expect("object")),
                "{kind}"
            );
        }
        let titled = Search {
            titles: vec![vec!["synth".to_owned()]],
            ..Search::default()
        };
        assert!(meets(&titled, of("image/png").as_object().expect("object")));
    }
}
