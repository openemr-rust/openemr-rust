//! Patients' filed documents as OpenEMR's `DocumentService::search` reads them
//! (`src/Services/DocumentService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::{Bind, objects};

/// A document of a patient, neither deleted nor expired.
const FILES: &str = "SELECT d.id::text AS id, d.uuid::text AS uuid, p.uuid::text AS puuid, \
    d.name, d.mimetype, e.uuid::text AS euuid, e.sensitivity, \
    to_char(d.date, 'YYYY-MM-DD HH24:MI:SS') AS date, \
    to_char(coalesce(d.docdate::timestamp, d.date), 'YYYY-MM-DD HH24:MI:SS') AS effective, \
    to_char(d.revision, 'YYYY-MM-DD HH24:MI:SS') AS last_update, \
    to_char(e.date, 'YYYY-MM-DD HH24:MI:SS') AS encounter_date, \
    CASE WHEN u.npi <> '' THEN u.uuid::text END AS author_uuid, a.code AS directive, \
    CASE WHEN a.code IS NOT NULL AND p.ad_reviewed >= d.revision::timestamp AND v.npi <> '' \
      THEN v.uuid::text END AS authenticator_uuid, \
    to_char(p.ad_reviewed, 'YYYY-MM-DD HH24:MI:SS') AS reviewed \
  FROM documents d \
  JOIN patient_data p ON p.pid = d.foreign_id \
  LEFT JOIN form_encounter e ON e.encounter = d.encounter_id AND e.pid = d.foreign_id \
  LEFT JOIN users u ON u.id = d.owner \
  LEFT JOIN users v ON v.id = p.advance_directive_user_authenticator \
  LEFT JOIN LATERAL (SELECT split_part(c.codes, ':', 2) AS code \
    FROM categories_to_documents l JOIN categories c ON c.id = l.category_id \
    WHERE l.document_id = d.id AND c.codes IN ('LOINC:42348-3', 'LOINC:64298-3', \
      'LOINC:84095-9', 'LOINC:86533-7', 'LOINC:104144-1') \
    ORDER BY c.codes = 'LOINC:42348-3', c.id LIMIT 1) a ON TRUE \
  WHERE d.deleted = 0 AND (d.date_expires IS NULL OR d.date_expires > LOCALTIMESTAMP) \
    AND d.uuid IS NOT NULL";

const CATEGORIES: &str = "SELECT c.name, c.codes \
  FROM categories_to_documents l JOIN categories c ON c.id = l.category_id \
  WHERE l.document_id::text = $1 ORDER BY c.id";

/// The documents whose uuid is in every set of `ids` and whose patient is in
/// every set of `patients`: by document id, then the advance directives, the
/// latest first.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    ids: &[Vec<Uuid>],
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = FILES.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["d.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(
        " ORDER BY a.code IS NOT NULL, \
         CASE WHEN a.code IS NOT NULL THEN d.date END DESC NULLS LAST, d.id",
    );
    objects(conn, query, binds).await
}

/// The categories the document numbered `document` is filed in.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn categories(
    conn: &mut PgConnection,
    document: &str,
) -> Result<Vec<Map<String, Value>>, Error> {
    let of = vec![Bind::Text(document.to_owned())];
    objects(conn, CATEGORIES.to_owned(), of).await
}
