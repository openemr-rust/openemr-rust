//! `GET /fhir/Binary/:id`: the file of a patient's filed document
//! (`fhir:FH7.138`), as OpenEMR's `FhirDocumentRestController` serves it.

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use openemr_db::records::{self, Table};
use openemr_db::site_keys::SiteKeys;
use openemr_db::{access, documents, export_jobs, fhir_files};
use serde_json::{Map, Value};
use sqlx::PgConnection;

use crate::api_documents::{content, download};
use crate::fhir_encounter::{Asking, given, may_see};
use crate::fhir_search::full_uuid;

/// An answer with no body, as OpenEMR's.
fn nothing(status: StatusCode) -> Response {
    let html = (header::CONTENT_TYPE, "text/html;charset=utf-8");
    (status, [html], "").into_response()
}

/// Whether staff may have the file: every category it is filed in, and its
/// encounter's sensitivity.
pub(crate) async fn allowed(
    conn: &mut PgConnection,
    username: &str,
    record: &Map<String, Value>,
    number: i64,
) -> Result<bool, openemr_db::Error> {
    for spec in documents::access_specs(conn, number).await? {
        if !access::check_aco_spec(conn, username, &spec, &[]).await? {
            return Ok(false);
        }
    }
    may_see(conn, username, record).await
}

/// The file of the document `id`, when `asking` may have it.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn one(
    conn: &mut PgConnection,
    keys: &SiteKeys,
    id: &str,
    asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    let Some(uuid) = full_uuid(id) else {
        return Ok(nothing(StatusCode::NOT_FOUND));
    };
    for table in [Table::Documents, Table::PatientData] {
        records::fill_missing_uuids(conn, table).await?;
    }
    let patients = match asking {
        Asking::Patient(patient) => vec![vec![patient]],
        Asking::Staff(_) => Vec::new(),
    };
    if let Asking::Staff(username) = asking
        && let Some(number) = export_jobs::file(conn, uuid).await?
    {
        return exported(conn, keys, username, number).await;
    }
    let found = fhir_files::search(conn, &[vec![uuid]], &patients).await?;
    let Some(record) = found.first() else {
        return Ok(nothing(StatusCode::NOT_FOUND));
    };
    let Some(number) = given(record, "id").and_then(|n| n.parse::<i64>().ok()) else {
        return Ok(nothing(StatusCode::NOT_FOUND));
    };
    if let Asking::Staff(username) = asking
        && !allowed(conn, username, record, number).await?
    {
        return Ok(nothing(StatusCode::UNAUTHORIZED));
    }
    served(conn, keys, number).await
}

/// A bulk data export's file (`FH7.341`), to one with the access of the
/// category exports are filed in.
async fn exported(
    conn: &mut PgConnection,
    keys: &SiteKeys,
    username: &str,
    number: i64,
) -> Result<Response, openemr_db::Error> {
    if !allowed(conn, username, &Map::new(), number).await? {
        return Ok(nothing(StatusCode::UNAUTHORIZED));
    }
    served(conn, keys, number).await
}

/// The file of the document numbered `number`, which the caller may have.
async fn served(
    conn: &mut PgConnection,
    keys: &SiteKeys,
    number: i64,
) -> Result<Response, openemr_db::Error> {
    let Some(stored) = documents::stored(conn, number).await? else {
        return Ok(nothing(StatusCode::NOT_FOUND));
    };
    if stored.couch {
        return Ok(nothing(StatusCode::NOT_IMPLEMENTED));
    }
    let Ok(Some(content)) = content(conn, keys, &stored).await else {
        return Ok(nothing(StatusCode::NOT_FOUND));
    };
    let (name, mimetype) = (stored.name.as_deref(), stored.mimetype.as_deref());
    Ok(download(name, mimetype, content))
}
