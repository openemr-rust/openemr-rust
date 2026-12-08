//! A filed document as a `DocumentReference` (`fhir:FH7.136`, `FH7.137`), as
//! OpenEMR's `FhirPatientDocumentReferenceService` builds it.

use openemr_db::{codes, fhir_files};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::reference;
use crate::fhir_allergy::{a_coding, parsed};
use crate::fhir_encounter::{coding, given, instant};

/// A category the document is filed in: its name, with any codes it has.
async fn category(
    conn: &mut PgConnection,
    filed: &Map<String, Value>,
) -> Result<Option<Value>, openemr_db::Error> {
    let mut out = json!({});
    let mut codings = Vec::new();
    for (system, code, full) in parsed(given(filed, "codes").unwrap_or_default()) {
        let Some(system) = system else {
            continue;
        };
        let described = codes::lookup_description(conn, full).await?;
        let display = Some(described.as_str()).filter(|d| !d.is_empty());
        codings.push(a_coding(Some(system), code, display));
    }
    if !codings.is_empty() {
        out["coding"] = Value::Array(codings);
    }
    if let Some(name) = given(filed, "name") {
        out["text"] = json!(name);
    }
    Ok(out
        .as_object()
        .is_some_and(|o| !o.is_empty())
        .then_some(out))
}

/// Every category, else unknown.
async fn categories(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
) -> Result<Vec<Value>, openemr_db::Error> {
    let number = given(record, "id").unwrap_or_default();
    let mut out = Vec::new();
    for filed in fhir_files::categories(conn, number).await? {
        out.extend(category(conn, &filed).await?);
    }
    if out.is_empty() {
        let absent = "http://terminology.hl7.org/CodeSystem/data-absent-reason";
        out.push(json!({ "coding": [coding(absent, "unknown", Some("Unknown"))] }));
    }
    Ok(out)
}

/// Where the file is, what it is, and its name.
fn content(record: &Map<String, Value>, binaries: &str) -> Value {
    let id = given(record, "uuid").unwrap_or_default();
    let mut attachment = json!({ "url": format!("{binaries}/{id}") });
    let mut out = json!({});
    if let Some(mimetype) = given(record, "mimetype") {
        attachment["contentType"] = json!(mimetype);
        let formats = "http://ihe.net/fhir/ValueSet/IHE.FormatCode.codesystem";
        let sufficient = "urn:ihe:iti:xds:2017:mimeTypeSufficient";
        out["format"] = coding(formats, sufficient, Some("mimeType Sufficient"));
    }
    if let Some(name) = given(record, "name") {
        attachment["title"] = json!(name);
    }
    out["attachment"] = attachment;
    out
}

const DIRECTIVE: &str =
    "http://hl7.org/fhir/us/core/StructureDefinition/us-core-adi-documentreference";

/// What an advance directive says besides (`FH7.140`): its profile, category
/// and kind, and who verified it.
async fn directive(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
    offset: &str,
    out: &mut Value,
) -> Result<(), openemr_db::Error> {
    let Some(code) = given(record, "directive") else {
        return Ok(());
    };
    let loinc = "http://loinc.org";
    let profiles = ["", "|3.1.1", "|7.0.0", "|8.0.0"].map(|v| format!("{DIRECTIVE}{v}"));
    out["meta"]["profile"] = json!(profiles);
    let id = given(record, "uuid").unwrap_or_default();
    out["identifier"] = json!([{
        "system": "urn:ietf:rfc:3986",
        "value": format!("urn:uuid:{id}"),
    }]);
    let named = Some("Advance healthcare directives");
    out["category"] = json!([{ "coding": [coding(loinc, "42348-3", named)] }]);
    let described = codes::lookup_description(conn, &format!("LOINC:{code}")).await?;
    let display = Some(described.as_str()).filter(|d| !d.is_empty());
    out["type"] = json!({ "coding": [coding(loinc, code, display)] });
    if let Some(who) = given(record, "authenticator_uuid")
        && let Some(when) = given(record, "reviewed")
    {
        out["authenticator"] = reference("Practitioner", who);
        out["extension"] = json!([{
            "url": "http://hl7.org/fhir/us/core/StructureDefinition/us-core-authentication-time",
            "valueDateTime": instant(when, offset),
        }]);
    }
    Ok(())
}

/// The resource of a filed document (`FH7.137`), its file under `binaries`.
pub(super) async fn resource(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
    (entity, offset, binaries): (Option<Uuid>, &str, &str),
) -> Result<Value, openemr_db::Error> {
    let absent = "http://terminology.hl7.org/CodeSystem/v3-NullFlavor";
    let mut out = json!({
        "resourceType": "DocumentReference",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1" },
        "identifier": [{ "value": given(record, "uuid") }],
        "status": "current",
        "type": { "coding": [coding(absent, "UNK", Some("unknown"))] },
        "category": categories(conn, record).await?,
        "content": [content(record, binaries)],
    });
    if let Some(changed) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    if let Some(date) = given(record, "date") {
        out["date"] = json!(instant(date, offset));
    }
    if let Some(patient) = given(record, "puuid") {
        out["subject"] = reference("Patient", patient);
    }
    let custodian = entity.map(|e| reference("Organization", &e.to_string()));
    let author = given(record, "author_uuid")
        .map(|id| reference("Practitioner", id))
        .or_else(|| custodian.clone());
    if let Some(author) = author {
        out["author"] = json!([author]);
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
    directive(conn, record, offset, &mut out).await?;
    Ok(out)
}
