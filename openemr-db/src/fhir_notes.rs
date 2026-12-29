//! Clinical notes as OpenEMR's `ClinicalNotesService::search` reads them
//! (`src/Services/ClinicalNotesService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::fhir_reports::require_code;
use crate::records::objects;

/// Every current note, with its author and, when it has one, the code of its
/// category.
const NOTES: &str = "SELECT n.uuid::text AS uuid, p.uuid::text AS puuid, e.uuid::text AS euuid, \
    e.sensitivity, n.code, n.codetext, n.description, c.notes AS category_code, \
    c.title AS category_title, to_char(n.date, 'YYYY-MM-DD') AS date, \
    to_char(n.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS last_update, \
    to_char(e.date, 'YYYY-MM-DD HH24:MI:SS') AS encounter_date, \
    CASE WHEN u.npi <> '' THEN u.uuid::text END AS author_uuid, \
    h.uuid::text AS facility_uuid \
  FROM form_clinical_notes n \
  JOIN forms f ON f.formdir COLLATE openemr_ci = 'clinical_notes' AND f.form_id = n.form_id AND f.pid = n.pid \
    AND f.deleted = 0 \
  JOIN patient_data p ON p.pid = f.pid \
  LEFT JOIN list_options c ON c.list_id COLLATE openemr_ci = 'Clinical_Note_Category' \
    AND c.option_id COLLATE openemr_ci = n.clinical_notes_category AND btrim(c.notes) <> '' \
  LEFT JOIN form_encounter e ON e.encounter = f.encounter AND e.pid = f.pid \
  LEFT JOIN LATERAL (SELECT uuid, npi, facility_id FROM users \
    WHERE users.username COLLATE openemr_ci = n.\"user\" AND users.username <> '' ORDER BY id LIMIT 1) u ON TRUE \
  LEFT JOIN facility h ON h.id = u.facility_id \
  WHERE coalesce(n.activity, 1) <> 0 AND n.uuid IS NOT NULL";

/// The codes of the categories that make a note a report, without their type.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn report_categories(conn: &mut PgConnection) -> Result<Vec<String>, Error> {
    let stored: Vec<String> = sqlx::query_scalar(
        "SELECT notes FROM list_options WHERE list_id COLLATE openemr_ci = 'Clinical_Note_Category' \
           AND btrim(notes) <> ''",
    )
    .fetch_all(conn)
    .await?;
    Ok(stored
        .iter()
        .map(|code| code.rsplit(':').next().unwrap_or(code).to_owned())
        .collect())
}

/// Whether every requested category is a clinical note category, as
/// `FhirDiagnosticReportClinicalNotesService::supportsCategory` asks (`FH7.128`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn supports_categories(
    conn: &mut PgConnection,
    categories: &[String],
) -> Result<bool, Error> {
    Ok(sqlx::query_scalar(
        "SELECT NOT EXISTS (SELECT 1 FROM unnest($1::text[]) AS wanted(code) \
           WHERE NOT EXISTS (SELECT 1 FROM list_options \
             WHERE list_id COLLATE openemr_ci = 'Clinical_Note_Category' \
               AND rtrim(notes) COLLATE openemr_ci = 'LOINC:' || rtrim(wanted.code)))",
    )
    .bind(categories)
    .fetch_one(conn)
    .await?)
}

/// Whether `code` is a note type's, as `ClinicalNotesService::isValidClinicalNoteCode`
/// asks: LOINC when it has no type, compared as MySQL compares text.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn is_note_type(conn: &mut PgConnection, code: &str) -> Result<bool, Error> {
    let code = if code.contains(':') {
        code.to_owned()
    } else {
        format!("LOINC:{code}")
    };
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM list_options WHERE list_id COLLATE openemr_ci = 'Clinical_Note_Type' \
           AND rtrim(notes) COLLATE openemr_ci = rtrim($1))",
    )
    .bind(code)
    .fetch_one(conn)
    .await?)
}

/// Which notes.
#[derive(Debug, Clone, Copy)]
pub enum Kind {
    /// Those whose category makes them a report, by note id.
    Reports,
    /// All the others, the latest first.
    Documents,
}

/// The notes of `kind` whose uuid is in every set of `ids` and whose patient is
/// in every set of `patients`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    kind: Kind,
    ids: &[Vec<Uuid>],
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    filtered(conn, kind, ids, patients, &[], Vec::new()).await
}

/// As [`search`], restricted to the requested category codes (when given)
/// and to notes matching every set of typed codes (`FH7.327`, `FH7.328`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn filtered(
    conn: &mut PgConnection,
    kind: Kind,
    ids: &[Vec<Uuid>],
    patients: &[Vec<Uuid>],
    categories: &[String],
    codes: Vec<Vec<String>>,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = NOTES.to_owned();
    query.push_str(match kind {
        Kind::Reports => " AND c.option_id IS NOT NULL",
        Kind::Documents => " AND c.option_id IS NULL",
    });
    for set in ids {
        within(&mut query, &mut binds, &["n.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    if !categories.is_empty() {
        let wanted = categories
            .iter()
            .map(|code| format!("LOINC:{code}"))
            .collect();
        require_code(&mut query, &mut binds, "c.notes", wanted);
    }
    for set in codes {
        require_code(&mut query, &mut binds, "n.code", set);
    }
    query.push_str(match kind {
        Kind::Reports => " ORDER BY n.id, f.id",
        Kind::Documents => " ORDER BY n.date DESC NULLS LAST, n.id DESC, f.id",
    });
    let mut rows = objects(conn, query, binds).await?;
    // Two forms of one number would repeat the note.
    rows.dedup_by(|later, first| later.get("uuid") == first.get("uuid"));
    Ok(rows)
}
