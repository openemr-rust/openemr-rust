//! A clinical note as a `DiagnosticReport` (`fhir:FH7.128`–`FH7.131`), as
//! OpenEMR's `FhirDiagnosticReportClinicalNotesService` builds it.

use base64::Engine as _;
use openemr_db::codes;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::reference;
use crate::fhir_allergy::{a_coding, parsed};
use crate::fhir_encounter::{coding, given, instant};

const PROFILE: &str =
    "http://hl7.org/fhir/us/core/StructureDefinition/us-core-diagnosticreport-note";

/// The note's codes, else unknown.
pub(crate) async fn code(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
) -> Result<Value, openemr_db::Error> {
    let mut codings = Vec::new();
    for (system, code, full) in parsed(given(record, "code").unwrap_or_default()) {
        let described = codes::lookup_description(conn, full).await?;
        let display = Some(described.as_str())
            .filter(|d| !d.is_empty())
            .or_else(|| given(record, "codetext"));
        codings.push(a_coding(system, code, display));
    }
    if codings.is_empty() {
        let system = "http://terminology.hl7.org/CodeSystem/v3-NullFlavor";
        codings.push(coding(system, "UNK", Some("unknown")));
    }
    Ok(json!({ "coding": codings }))
}

/// The author, their facility, or the primary business entity.
fn author(record: &Map<String, Value>, entity: Option<Uuid>) -> Option<Value> {
    if let Some(author) = given(record, "author_uuid") {
        return Some(reference("Practitioner", author));
    }
    given(record, "facility_uuid")
        .map(str::to_owned)
        .or_else(|| entity.map(|e| e.to_string()))
        .map(|id| reference("Organization", &id))
}

/// The note's text, as it was written.
pub(crate) fn text(record: &Map<String, Value>) -> Value {
    match given(record, "description") {
        Some(written) => json!({
            "contentType": "text/plain",
            "data": base64::engine::general_purpose::STANDARD.encode(written),
        }),
        None => json!({ "extension": [{
            "valueCode": "unknown",
            "url": "http://hl7.org/fhir/StructureDefinition/data-absent-reason",
        }] }),
    }
}

/// The resource of a note report (`FH7.129`).
pub(super) async fn resource(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
    entity: Option<Uuid>,
    offset: &str,
) -> Result<Value, openemr_db::Error> {
    let profiles = ["", "|3.1.1", "|7.0.0", "|8.0.0"].map(|v| format!("{PROFILE}{v}"));
    let stored = given(record, "category_code").unwrap_or_default();
    let category = stored.rsplit(':').next().unwrap_or(stored);
    let named = given(record, "category_title");
    let mut out = json!({
        "resourceType": "DiagnosticReport",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1", "profile": profiles },
        "status": "final",
        "category": [{ "coding": [coding("http://loinc.org", category, named)] }],
        "code": code(conn, record).await?,
        "presentedForm": [text(record)],
    });
    if let Some(changed) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    if let Some(date) = given(record, "date") {
        let date = instant(&format!("{date} 00:00:00"), offset);
        out["effectiveDateTime"] = json!(date);
        out["issued"] = json!(date);
    }
    for (key, member, to) in [
        ("puuid", "subject", "Patient"),
        ("euuid", "encounter", "Encounter"),
    ] {
        if let Some(id) = given(record, key) {
            out[member] = reference(to, id);
        }
    }
    if let Some(author) = author(record, entity) {
        out["performer"] = json!([author]);
        out["resultsInterpreter"] = json!([author]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{author, text};
    use serde_json::json;

    #[test]
    fn an_unwritten_author_is_the_organization_and_text_is_kept() {
        let bare = serde_json::Map::new();
        assert!(author(&bare, None).is_none());
        let note = json!({"description": "Synthetic é"});
        let note = note.as_object().expect("object");
        assert_eq!(text(note)["data"], "U3ludGhldGljIMOp");
    }
}
