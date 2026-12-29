//! `POST /fhir/CareTeam` and `PUT /fhir/CareTeam/:uuid` (`spec/fhir`
//! `FH7.245`–`FH7.249`): `FhirGenericRestController` (8.6.0), then
//! `FhirCareTeamService` and `CareTeamService::saveCareTeam`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_care_team;
use crate::fhir_encounter::Asking;
use crate::fhir_generic_write::{
    checked, fhir_address, member, patient_uuid, reference_uuid, safe_error, string, uuid_text,
};
use crate::fhir_patient_write::{invalid, is_array, items, set};
use crate::fhir_write::outcome;

/// The members `FHIRCareTeam` has, with those of `FHIRDomainResource` and
/// `FHIRResource` (`FH7.245`).
const MEMBERS: [&str; 21] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "status",
    "category",
    "name",
    "subject",
    "encounter",
    "period",
    "participant",
    "reasonCode",
    "reasonReference",
    "managingOrganization",
    "telecom",
    "note",
];

/// The members whose constructor takes only a list (`FH7.245`).
const LISTS: [&str; 11] = [
    "identifier",
    "category",
    "participant",
    "reasonCode",
    "reasonReference",
    "managingOrganization",
    "telecom",
    "note",
    "contained",
    "extension",
    "modifierExtension",
];

/// The statuses a care team may have (`CARE_TEAM_STATII`).
const STATUSES: [&str; 5] = [
    "active",
    "inactive",
    "proposed",
    "suspended",
    "entered-in-error",
];

/// What `parseFhirResource` makes (`FH7.246`).
struct Parsed {
    puuid: Option<String>,
    status: String,
    name: String,
    /// Each member's practitioner uuid and role.
    members: Vec<(String, String)>,
}

/// The first item of a JSON list.
fn first(value: Option<&Value>) -> Option<&Value> {
    match value {
        Some(Value::Array(list)) => list.first(),
        _ => None,
    }
}

/// `FhirCareTeamService::parseFhirResource` (`FH7.246`); what it throws.
fn parsed(body: &Value, fhir: &str) -> Result<Parsed, String> {
    let at = |key: &str| set(Some(body), key);
    let puuid = string(at("subject"), "reference").and_then(|r| patient_uuid(r, fhir));
    let status = match at("status") {
        Some(Value::String(s)) if STATUSES.contains(&s.as_str()) => s.clone(),
        _ => "active".to_owned(),
    };
    let name = match at("name") {
        Some(Value::String(name)) => name.clone(),
        _ => String::new(),
    };
    let mut members = Vec::new();
    for participant in items(at("participant")).into_iter().filter(|p| is_array(p)) {
        let Some(reference) = string(member(Some(participant), "member"), "reference") else {
            continue;
        };
        let uuid = reference_uuid(reference, "Practitioner", fhir).filter(|u| uuid_text(u));
        let Some(uuid) = uuid else {
            return Err(
                "CareTeam.participant.member supports only Practitioner references on write"
                    .to_owned(),
            );
        };
        let role = first(member(Some(participant), "role"))
            .filter(|r| is_array(r))
            .and_then(|r| first(member(Some(r), "coding")))
            .filter(|c| is_array(c))
            .and_then(|c| member(Some(c), "code"));
        let role = match role {
            Some(Value::String(role)) => role.clone(),
            _ => String::new(),
        };
        members.push((uuid, role));
    }
    Ok(Parsed {
        puuid,
        status,
        name,
        members,
    })
}

/// The caller's user id (`authUserID`).
async fn caller_id(conn: &mut PgConnection, user: &str) -> Result<Option<i64>, openemr_db::Error> {
    Ok(
        sqlx::query_scalar("SELECT id::bigint FROM users WHERE username = $1")
            .bind(user)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// The members' user ids, or the refusal of one that names no user
/// (`FH7.247`).
async fn member_ids(
    conn: &mut PgConnection,
    members: Vec<(String, String)>,
) -> Result<Result<Vec<(i64, String)>, Response>, openemr_db::Error> {
    let mut out = Vec::new();
    for (uuid, role) in members {
        let id: Option<i64> =
            sqlx::query_scalar("SELECT id::bigint FROM users WHERE uuid = $1::uuid")
                .bind(&uuid)
                .fetch_optional(&mut *conn)
                .await?;
        let Some(id) = id else {
            let text = format!("Practitioner reference could not be resolved: {uuid}");
            return Ok(Err(invalid(&json!({ "participant": text }))));
        };
        out.push((id, role));
    }
    Ok(Ok(out))
}

/// `CareTeamService::saveCareTeam` (`FH7.247`, `FH7.248`): the team made
/// or changed, each member matched by user to an existing one and changed,
/// else added, and the others made inactive; the team's id.
async fn save(
    conn: &mut PgConnection,
    (pid, team, by): (i64, Option<i64>, Option<i64>),
    (name, status): (&str, &str),
    members: Vec<(i64, String)>,
) -> Result<i64, openemr_db::Error> {
    let team = if let Some(team) = team {
        sqlx::query(
            "UPDATE care_teams SET team_name = $1, status = $2, date_updated = LOCALTIMESTAMP(0), \
               updated_by = $3 WHERE id = $4",
        )
        .bind(name)
        .bind(status)
        .bind(by)
        .bind(team)
        .execute(&mut *conn)
        .await?;
        team
    } else {
        let uuid = openemr_db::password::comb_uuid();
        let team: i64 = sqlx::query_scalar(
            "INSERT INTO care_teams (uuid, pid, team_name, status, created_by, date_created) \
             VALUES ($1, $2, $3, $4, $5, LOCALTIMESTAMP(0)) RETURNING id::bigint",
        )
        .bind(uuid)
        .bind(pid)
        .bind(name)
        .bind(status)
        .bind(by)
        .fetch_one(&mut *conn)
        .await?;
        sqlx::query(
            "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, \
               document_drive, mapped, created) \
             VALUES ($1, 'care_teams', 'id', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
        )
        .bind(uuid)
        .execute(&mut *conn)
        .await?;
        team
    };
    let existing: Vec<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT id::bigint, user_id::bigint FROM care_team_member WHERE care_team_id = $1 ORDER BY id",
    )
    .bind(team)
    .fetch_all(&mut *conn)
    .await?;
    let mut left: Vec<Option<(i64, Option<i64>)>> = existing.into_iter().map(Some).collect();
    for (user, role) in members {
        // The last existing member of the user is the one matched.
        let matched = left
            .iter()
            .rposition(|m| m.is_some_and(|(_, u)| u == Some(user)));
        if let Some(at) = matched
            && let Some((id, _)) = left[at].take()
        {
            sqlx::query(
                "UPDATE care_team_member SET user_id = $1, contact_id = NULL, role = $2, \
                   facility_id = NULL, provider_since = NULL, status = 'active', note = '', \
                   updated_by = $3, date_updated = LOCALTIMESTAMP(0) WHERE id = $4",
            )
            .bind(user)
            .bind(role.trim())
            .bind(by)
            .bind(id)
            .execute(&mut *conn)
            .await?;
        } else {
            sqlx::query(
                "INSERT INTO care_team_member (care_team_id, user_id, contact_id, role, facility_id, \
                   provider_since, status, note, created_by, date_created) \
                 VALUES ($1, $2, NULL, $3, NULL, NULL, 'active', '', $4, LOCALTIMESTAMP(0))",
            )
            .bind(team)
            .bind(user)
            .bind(role.trim())
            .bind(by)
            .execute(&mut *conn)
            .await?;
        }
    }
    for (id, _) in left.into_iter().flatten() {
        sqlx::query(
            "UPDATE care_team_member SET status = 'inactive', updated_by = $1, \
               date_updated = LOCALTIMESTAMP(0) WHERE id = $2",
        )
        .bind(by)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    }
    Ok(team)
}

/// A team row: id, uuid, name, status, date, `pid`, patient uuid and the
/// status's title.
type Team = (
    i64,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
    String,
    Option<String>,
);

/// A member row, as `getCareTeamProviders` selects it.
type Provider = (
    Option<String>,
    Option<String>,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// The team as `CareTeamService::getAll` gives it back, which `POST`
/// answers (`FH7.247`).
async fn record(conn: &mut PgConnection, team: i64) -> Result<Value, openemr_db::Error> {
    let row: Team =
        sqlx::query_as(
            "SELECT t.id::bigint, t.uuid::text, t.team_name, t.status, \
               to_char(t.date_updated, 'YYYY-MM-DD HH24:MI:SS'), t.pid::bigint, p.uuid::text, lo.title \
             FROM care_teams t JOIN patient_data p ON p.pid = t.pid \
             LEFT JOIN list_options lo ON lo.option_id COLLATE openemr_ci = t.status \
               AND lo.list_id COLLATE openemr_ci = 'Care_Team_Status' \
             WHERE t.id = $1",
        )
        .bind(team)
        .fetch_one(&mut *conn)
        .await?;
    let providers: Vec<Provider> = sqlx::query_as(
        "SELECT DISTINCT u.uuid::text, u.fname, u.lname, m.role, r.title, u.physician_type, \
           y.codes, y.title, f.uuid::text, f.name, to_char(m.provider_since, 'YYYY-MM-DD'), \
           m.status, m.note \
         FROM care_team_member m JOIN users u ON m.user_id = u.id \
         LEFT JOIN facility f ON m.facility_id = f.id \
         LEFT JOIN list_options r ON r.option_id COLLATE openemr_ci = m.role \
           AND r.list_id COLLATE openemr_ci = 'care_team_roles' \
         LEFT JOIN list_options y ON y.option_id COLLATE openemr_ci = u.physician_type \
           AND y.list_id COLLATE openemr_ci = 'physician_type' \
         WHERE m.care_team_id = $1",
    )
    .bind(team)
    .fetch_all(&mut *conn)
    .await?;
    let providers: Vec<Value> = providers
        .into_iter()
        .map(|(uuid, fname, lname, role, role_title, kind, codes, kind_title, facility, facility_name, since, status, note)| {
            let codes = codes
                .filter(|c| !c.is_empty())
                .map(|c| c.strip_prefix("SNOMED-CT:").map_or(c.clone(), str::to_owned));
            json!({
                "provider_uuid": uuid,
                "provider_name": format!("{} {}", fname.unwrap_or_default(), lname.unwrap_or_default()),
                "role": role,
                "role_title": role_title.unwrap_or_else(|| role.clone()),
                "physician_type": kind.unwrap_or_default(),
                "physician_type_codes": codes.unwrap_or_default(),
                "physician_type_title": kind_title.unwrap_or_default(),
                "facility_uuid": facility,
                "facility_name": facility_name.unwrap_or_default(),
                "provider_since": since,
                "status": status,
                "note": note,
            })
        })
        .collect();
    let (id, uuid, name, status, date, pid, puuid, title) = row;
    Ok(json!({
        "id": id,
        "uuid": uuid,
        "team_name": name.unwrap_or_default(),
        "care_team_status": status.unwrap_or_else(|| "active".to_owned()),
        "date": date,
        "pid": pid,
        "puuid": puuid,
        "care_team_status_title": title,
        "cate_team_status_title": "",
        "providers": providers,
        "facilities": [],
        "contacts": [],
    }))
}

/// The body checked and parsed; the `400` for what fails.
async fn read(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Result<Parsed, Response>, openemr_db::Error> {
    if let Err(refused) = checked(body, ("CareTeam", &MEMBERS, &LISTS)) {
        return Ok(Err(refused));
    }
    let fhir = fhir_address(conn).await?;
    Ok(parsed(&Value::Object(body.clone()), &fhir)
        .map_err(|_| safe_error(StatusCode::BAD_REQUEST, "invalid", "Invalid FHIR resource")))
}

/// `POST /fhir/CareTeam` (`FH7.247`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    user: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let parsed = match read(conn, body).await? {
        Ok(parsed) => parsed,
        Err(refused) => return Ok(refused),
    };
    let Some(puuid) = parsed.puuid else {
        let text = "FHIR CareTeam requires a Patient subject reference";
        return Ok(invalid(&json!({ "subject": text })));
    };
    let pid: Option<i64> =
        sqlx::query_scalar("SELECT pid::bigint FROM patient_data WHERE uuid = $1::uuid")
            .bind(&puuid)
            .fetch_optional(&mut *conn)
            .await?;
    let Some(pid) = pid else {
        let text = format!("Patient reference could not be resolved: {puuid}");
        return Ok(invalid(&json!({ "subject": text })));
    };
    let members = match member_ids(conn, parsed.members).await? {
        Ok(members) => members,
        Err(refused) => return Ok(refused),
    };
    let by = caller_id(conn, user).await?;
    let team = save(
        conn,
        (pid, None, by),
        (&parsed.name, &parsed.status),
        members,
    )
    .await?;
    let made = record(conn, team).await?;
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

/// `PUT /fhir/CareTeam/:uuid` (`FH7.248`, `FH7.249`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn update(
    conn: &mut PgConnection,
    user: &str,
    id: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    match body.get("id") {
        None | Some(Value::Null) => {}
        Some(Value::String(same)) if same == id => {}
        Some(_) => {
            let text = "id in URL must match id in resource body";
            return Ok(outcome(StatusCode::BAD_REQUEST, "error", "invalid", text));
        }
    }
    let parsed = match read(conn, body).await? {
        Ok(parsed) => parsed,
        Err(refused) => return Ok(refused),
    };
    if !uuid_text(id) {
        return Ok(invalid(&json!({ "uuid": "invalid uuid format" })));
    }
    let row: Option<(i64, i64)> =
        sqlx::query_as("SELECT id::bigint, pid::bigint FROM care_teams WHERE uuid = $1::uuid")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
    let Some((team, pid)) = row else {
        return Ok(invalid(&json!({ "uuid": "CareTeam not found" })));
    };
    if let Some(puuid) = &parsed.puuid {
        let body_pid: Option<i64> =
            sqlx::query_scalar("SELECT pid::bigint FROM patient_data WHERE uuid = $1::uuid")
                .bind(puuid)
                .fetch_optional(&mut *conn)
                .await?;
        if body_pid != Some(pid) {
            let text = "CareTeam.subject does not match the stored care team's patient";
            return Ok(invalid(&json!({ "subject": text })));
        }
    }
    let members = match member_ids(conn, parsed.members).await? {
        Ok(members) => members,
        Err(refused) => return Ok(refused),
    };
    let by = caller_id(conn, user).await?;
    save(
        conn,
        (pid, Some(team), by),
        (&parsed.name, &parsed.status),
        members,
    )
    .await?;
    fhir_care_team::one(conn, id, Asking::Staff(user)).await
}

#[cfg(test)]
mod tests {
    use super::parsed;
    use serde_json::json;

    const FHIR: &str = "https://emr.example/apis/default/fhir";

    #[test]
    fn members_are_practitioners_with_a_role() {
        let body = json!({
            "status": "bogus",
            "name": 5,
            "participant": [
                "not an object",
                { "role": [{ "coding": [{ "code": "nurse" }] }] },
                { "member": { "reference": "Practitioner/00000000-0000-4001-8900-000000009601" },
                  "role": [{ "coding": [{ "code": "nurse" }] }] },
            ],
        });
        let read = parsed(&body, FHIR).expect("parsed");
        assert_eq!((read.status.as_str(), read.name.as_str()), ("active", ""));
        assert_eq!(
            read.members,
            vec![(
                "00000000-0000-4001-8900-000000009601".to_owned(),
                "nurse".to_owned()
            )]
        );
        let patient = json!({ "participant": [{ "member": { "reference": "Patient/00000000-0000-4000-8000-000000009801" } }] });
        assert!(parsed(&patient, FHIR).is_err());
    }
}
