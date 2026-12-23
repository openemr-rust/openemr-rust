//! The FHIR `QuestionnaireResponse` resource (`fhir:FH7.193`–`FH7.195`), as
//! OpenEMR's `FhirQuestionnaireResponseFormService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_responses::{self, Search};
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_encounter::{Asking, given, instant, may_see};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient, date_time, full_uuid, not_a_uuid, refused,
};
use crate::oauth::{SITE, Settings};

/// A reference to a caregiver, which a response may name as its source.
fn caregiver(stored: &Value) -> bool {
    stored
        .pointer("/source/reference")
        .and_then(Value::as_str)
        .and_then(|reference| reference.strip_prefix("RelatedPerson/"))
        .is_some_and(|id| Uuid::parse_str(id).is_ok())
}

fn reference(kind: &str, id: &str) -> Value {
    json!({ "reference": format!("{kind}/{id}"), "type": kind })
}

/// The resource of a response (`FH7.194`); `base` is the FHIR base URL.
fn resource(record: &Map<String, Value>, base: &str, offset: &str) -> Value {
    let mut out = given(record, "questionnaire_response")
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    out["resourceType"] = json!("QuestionnaireResponse");
    out["id"] = json!(given(record, "uuid"));
    out["meta"] = json!({ "versionId": given(record, "version").unwrap_or("1") });
    if let Some(changed) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    let name = given(record, "questionnaire_name");
    if out.get("_questionnaire").is_none()
        && let Some(name) = name
    {
        let url = "http://hl7.org/fhir/StructureDefinition/display";
        out["_questionnaire"] = json!({ "extension": [{ "valueString": name, "url": url }] });
    }
    // The questionnaire as a repository entry can be read, else as it was named.
    if let Some(id) = given(record, "quuid").or_else(|| given(record, "questionnaire_id")) {
        out["questionnaire"] = json!(format!("{base}/Questionnaire/{id}"));
    }
    if let Some(visit) = given(record, "euuid") {
        out["encounter"] = reference("Encounter", visit);
    }
    if let Some(patient) = given(record, "puuid") {
        out["subject"] = reference("Patient", patient);
        let stored = out.clone();
        if let Some(who) = given(record, "creator_uuid") {
            out["source"] = reference("Practitioner", who);
        } else if given(record, "creator").is_none() && !caregiver(&stored) {
            out["source"] = reference("Patient", patient);
        }
    }
    if let Some(authored) = given(record, "create_time") {
        out["authored"] = json!(instant(authored, offset));
    }
    out["status"] = json!(match given(record, "status") {
        Some(kind @ ("completed" | "amended" | "entered-in-error" | "stopped")) => kind,
        Some(_) => "in-progress",
        None => out["status"].as_str().unwrap_or("in-progress"),
    });
    out
}

/// What to read, and how it is paged.
type Wanted = (Search, ByPatient);

/// The search of `pairs` (`FH7.193`).
fn search(pairs: &[(String, String)]) -> Result<Wanted, Refused> {
    let mut wanted = Search::default();
    let (mut rest, mut authored) = (Vec::new(), Vec::new());
    for (key, value) in pairs {
        match key.as_str() {
            _ if value.is_empty() => {}
            // OpenEMR does not know `_lastUpdated` here and ignores it (`FH7.314`).
            _ if key == "_lastUpdated" || key.starts_with("_lastUpdated:") => {}
            "authored" => authored.extend(date_time("authored", value)?),
            _ if key.starts_with("authored:") => return Err(Refused::NotBuilt),
            "questionnaire" => wanted.questionnaires.push(
                value
                    .split(',')
                    .filter_map(|v| full_uuid(v.rsplit('/').next().unwrap_or(v)))
                    .collect(),
            ),
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    let mut by = by_patient(&rest)?;
    by.dated = authored;
    wanted.ids.clone_from(&by.ids);
    wanted.patients.clone_from(&by.patients);
    Ok((wanted, by))
}

async fn found(
    conn: &mut PgConnection,
    (mut wanted, by): Wanted,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [
        Table::QuestionnaireResponse,
        Table::QuestionnaireRepository,
        Table::PatientData,
        Table::FormEncounter,
        Table::Users,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        wanted.patients.push(vec![patient]);
    }
    let rows = fhir_responses::search(conn, &wanted).await?;
    let rows = by.dated(conn, rows, "create_time").await?;
    let mut shown = Vec::new();
    for row in rows {
        // A visit's sensitivity hides what was answered during it.
        if let Asking::Staff(username) = asking
            && !may_see(conn, username, &row).await?
        {
            continue;
        }
        shown.push(row);
    }
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let base = format!(
        "{}/apis/{SITE}/fhir",
        Settings::read(conn).await?.site_address
    );
    Ok(by
        .page(shown)
        .iter()
        .map(|row| resource(row, &base, &offset))
        .collect())
}

/// `GET /fhir/QuestionnaireResponse/:uuid` (`FH7.193`).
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
    let wanted = Search {
        ids: vec![vec![uuid]],
        ..Search::default()
    };
    let mut resources = found(conn, (wanted, ByPatient::one(uuid)), asking).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!({ "error": "Not Found" }))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/QuestionnaireResponse` (`FH7.193`).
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
    let wanted = match search(&pairs) {
        Ok(wanted) => wanted,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, wanted, asking).await?;
    bundle(conn, site, "QuestionnaireResponse", resources).await
}

#[cfg(test)]
mod tests {
    use super::{caregiver, resource};
    use serde_json::json;

    #[test]
    fn a_response_has_its_status_and_a_source() {
        let record = json!({
            "uuid": "x", "puuid": "p", "status": "incomplete", "questionnaire_response": "not json",
        });
        let out = resource(
            record.as_object().expect("object"),
            "https://e/fhir",
            "+00:00",
        );
        assert_eq!(out["status"], "in-progress");
        assert_eq!(out["source"]["reference"], "Patient/p");
        let by_staff = json!({ "uuid": "x", "puuid": "p", "creator": "1", "creator_uuid": "u" });
        let out = resource(
            by_staff.as_object().expect("object"),
            "https://e/fhir",
            "+00:00",
        );
        assert_eq!(out["source"]["reference"], "Practitioner/u");
    }

    #[test]
    fn only_a_caregiver_with_an_id_is_one() {
        let id = "00000000-0000-4000-8000-000000000001";
        assert!(caregiver(
            &json!({ "source": { "reference": format!("RelatedPerson/{id}") } })
        ));
        assert!(!caregiver(
            &json!({ "source": { "reference": "RelatedPerson/nope" } })
        ));
        assert!(!caregiver(&json!({})));
    }
}
