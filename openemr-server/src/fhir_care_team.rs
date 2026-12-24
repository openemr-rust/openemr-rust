//! The FHIR `CareTeam` resource (`fhir:FH7.105`–`FH7.108`), as OpenEMR's
//! `FhirCareTeamService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::codes;
use openemr_db::fhir_care_teams::{self, Members};
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::{Asking, coding, given, instant};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, full_uuid, not_a_uuid, refused,
};

const SNOMED: &str = "http://snomed.info/sct";

/// OpenEMR's code for a team role (`getRoleMappings`).
fn role_code(role: &str) -> Option<&'static str> {
    Some(match role.to_lowercase().as_str() {
        "physician" => "158965000",
        "attending" => "309343006",
        "consulting" => "309345004",
        "nurse" => "224535009",
        "nurse_practitioner" => "224571005",
        "physician_assistant" => "449161006",
        "therapist" => "224538006",
        "social_worker" => "106328005",
        "case_manager" => "768832004",
        "primary_care" => "446050000",
        "specialist" => "69280009",
        "pharmacist" => "46255001",
        "dietitian" => "159033005",
        "mental_health" => "224597008",
        "care_coordinator" => "768820003",
        "patient_navigator" => "768821004",
        "caregiver" => "133932002",
        _ => return None,
    })
}

fn concept(code: &str, display: Option<&str>) -> Value {
    json!({ "coding": [coding(SNOMED, code, display)] })
}

/// A user's role: the physician type, else the team role, else any health
/// professional; with the team role's name when the code says another
/// (`FH7.107`).
fn role(member: &Map<String, Value>) -> Value {
    let title = given(member, "role_title");
    let (code, display) = if let Some(typed) = given(member, "type_codes") {
        let code = typed.strip_prefix("SNOMED-CT:").unwrap_or(typed);
        let display = given(member, "type_title").or(title);
        (code, display.or(Some("Healthcare professional")))
    } else if let Some(code) = given(member, "role").and_then(role_code) {
        (code, title)
    } else {
        ("223366009", title.or(Some("Healthcare professional")))
    };
    let mut out = concept(code, display);
    if let Some(title) = title
        && display != Some(title)
    {
        out["text"] = json!(title);
    }
    out
}

fn reference(kind: &str, id: &str) -> Value {
    json!({ "reference": format!("{kind}/{id}"), "type": kind })
}

fn user(member: &Map<String, Value>) -> Option<Value> {
    let mut out = json!({
        "role": [role(member)],
        "member": reference("Practitioner", given(member, "uuid")?),
    });
    if let Some(facility) = given(member, "facility_uuid") {
        out["onBehalfOf"] = reference("Organization", facility);
    }
    if let Some(since) = given(member, "since") {
        out["period"] = json!({ "start": since });
    }
    Some(out)
}

/// A related person: the team role, an informal carer when none is named.
fn person(member: &Map<String, Value>) -> Option<Value> {
    let mut out = json!({ "member": reference("RelatedPerson", given(member, "uuid")?) });
    let code = match given(member, "role") {
        Some(role) => role_code(role),
        None => Some("407542009"),
    };
    if let Some(code) = code {
        out["role"] = json!([concept(code, given(member, "role_title"))]);
    }
    Some(out)
}

/// A member's facility, by its taxonomy when that is a code.
async fn facility(
    conn: &mut PgConnection,
    facility: &Map<String, Value>,
) -> Result<Option<Value>, openemr_db::Error> {
    let Some(id) = given(facility, "uuid") else {
        return Ok(None);
    };
    let code = given(facility, "taxonomy")
        .map(|t| t.strip_prefix("SNOMED-CT:").unwrap_or(t))
        .filter(|t| t.bytes().all(|b| b.is_ascii_digit()))
        .unwrap_or("43741000");
    let described = codes::lookup_description(conn, &format!("SNOMED-CT:{code}")).await?;
    let display = Some(described.as_str())
        .filter(|d| !d.is_empty())
        .unwrap_or("Healthcare facility");
    Ok(Some(json!({
        "role": [concept(code, Some(display))],
        "member": reference("Organization", id),
    })))
}

/// The participants (`FH7.106`).
async fn participants(
    conn: &mut PgConnection,
    members: &Members,
) -> Result<Vec<Value>, openemr_db::Error> {
    let mut out: Vec<Value> = members.users.iter().filter_map(user).collect();
    for held in &members.facilities {
        out.extend(facility(conn, held).await?);
    }
    out.extend(members.people.iter().filter_map(person));
    Ok(out)
}

fn status(team: &Map<String, Value>) -> &'static str {
    match given(team, "status") {
        Some("proposed") => "proposed",
        Some("suspended") => "suspended",
        Some("inactive") => "inactive",
        Some("entered-in-error") => "entered-in-error",
        _ => "active",
    }
}

/// The resource of a team (`FH7.106`), with its `participants`.
fn resource(team: &Map<String, Value>, participants: Vec<Value>, offset: &str) -> Value {
    let mut out = json!({
        "resourceType": "CareTeam",
        "id": given(team, "uuid"),
        "meta": {
            "versionId": "1",
            "profile": ["http://hl7.org/fhir/us/core/StructureDefinition/us-core-careteam"],
        },
        "status": status(team),
    });
    if let Some(changed) = given(team, "date_updated") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    if let Some(name) = given(team, "team_name") {
        out["name"] = json!(name);
    }
    if let Some(patient) = given(team, "puuid") {
        out["subject"] = reference("Patient", patient);
    }
    if !participants.is_empty() {
        out["participant"] = Value::Array(participants);
    }
    out
}

/// A search: by id and patient, and the statuses.
#[derive(Debug, Default)]
struct Search {
    by: ByPatient,
    statuses: Vec<Vec<String>>,
}

/// The search of the parameters `pairs` (`FH7.105`, `FH7.108`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let (mut statuses, mut rest) = (Vec::new(), Vec::new());
    for (key, value) in pairs {
        if key == "status" {
            let wanted: Vec<String> = value
                .split(',')
                .filter(|v| !v.is_empty())
                .map(|v| v.rsplit('|').next().unwrap_or(v).to_owned())
                .collect();
            if !wanted.is_empty() {
                statuses.push(wanted);
            }
        } else if key.starts_with("status:") {
            return Err(Refused::NotBuilt);
        } else {
            rest.push((key.clone(), value.clone()));
        }
    }
    Ok(Search {
        by: by_patient_changed(&rest)?,
        statuses,
    })
}

/// The resources of `search` that `asking` may see, one page of them.
async fn found(
    conn: &mut PgConnection,
    mut search: Search,
    asking: Asking<'_>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [
        Table::CareTeams,
        Table::PatientData,
        Table::Users,
        Table::Facility,
        Table::Person,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.by.patients.push(vec![patient]);
    }
    let mut teams = fhir_care_teams::search(conn, &search.by.ids, &search.by.patients).await?;
    teams.retain(|team| {
        search
            .statuses
            .iter()
            .all(|set| set.iter().any(|s| s == status(team)))
    });
    let teams = search.by.changed(conn, teams, "date_updated").await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let mut resources = Vec::new();
    for team in search.by.page(teams) {
        let number = given(&team, "id").unwrap_or_default();
        let members = fhir_care_teams::members(conn, number).await?;
        let participants = participants(conn, &members).await?;
        resources.push(resource(&team, participants, &offset));
    }
    Ok(resources)
}

/// `GET /fhir/CareTeam/:uuid` (`FH7.105`).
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
        statuses: Vec::new(),
    };
    let mut resources = found(conn, by_id, asking).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/CareTeam` (`FH7.105`).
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
    bundle(conn, site, "CareTeam", resources).await
}

#[cfg(test)]
mod tests {
    use super::{person, role, role_code};
    use serde_json::json;

    /// `getRoleMappings` of OpenEMR 8.6.0, entry for entry.
    #[test]
    fn each_team_role_has_openemrs_code() {
        for (name, code) in [
            ("physician", "158965000"),
            ("attending", "309343006"),
            ("consulting", "309345004"),
            ("nurse", "224535009"),
            ("nurse_practitioner", "224571005"),
            ("physician_assistant", "449161006"),
            ("therapist", "224538006"),
            ("social_worker", "106328005"),
            ("case_manager", "768832004"),
            ("primary_care", "446050000"),
            ("specialist", "69280009"),
            ("pharmacist", "46255001"),
            ("dietitian", "159033005"),
            ("mental_health", "224597008"),
            ("care_coordinator", "768820003"),
            ("patient_navigator", "768821004"),
            ("Caregiver", "133932002"),
        ] {
            assert_eq!(role_code(name), Some(code), "{name}");
        }
        assert_eq!(role_code("friend"), None);
        // A user of another role is some health professional; a related person
        // is never called one: an informal carer, or nothing.
        let user = json!({ "role": "friend" });
        let user = role(user.as_object().expect("object"));
        assert_eq!(user["coding"][0]["code"], "223366009");
        let related = |member: serde_json::Value| {
            person(member.as_object().expect("object"))
                .map(|p| p["role"][0]["coding"][0]["code"].clone())
        };
        assert_eq!(related(json!({ "uuid": "u" })), Some(json!("407542009")));
        assert_eq!(
            related(json!({ "uuid": "u", "role": "caregiver" })),
            Some(json!("133932002"))
        );
        assert_eq!(
            related(json!({ "uuid": "u", "role": "friend" })),
            Some(json!(null))
        );
        assert_eq!(related(json!({ "role": "caregiver" })), None);
    }

    #[test]
    fn the_team_role_is_named_beside_the_specialty() {
        let member = json!({
            "role": "primary_care_provider", "role_title": "Primary Care Provider",
            "type_codes": "SNOMED-CT:405279007", "type_title": "Attending physician",
        });
        let out = role(member.as_object().expect("object"));
        assert_eq!(out["coding"][0]["code"], "405279007");
        assert_eq!(out["text"], "Primary Care Provider");
        let plain = json!({"role": "nurse", "role_title": "Nurse"});
        let out = role(plain.as_object().expect("object"));
        assert_eq!(out["coding"][0]["code"], "224535009");
        assert!(out.get("text").is_none());
    }
}
