//! `POST /fhir/Encounter` and `PUT /fhir/Encounter/:uuid` (`spec/fhir`
//! `FH7.287`–`FH7.290`): `FhirGenericRestController` (8.6.0), then
//! `FhirEncounterService` (`src/Services/FHIR/FhirEncounterService.php`)
//! and `EncounterService` (`src/Services/EncounterService.php`), as the
//! standard API writes an encounter.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::encounters;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::api_encounters::{Written, stored_change, stored_new};
use crate::fhir_encounter::{self, Asking};
use crate::fhir_generic_write::{
    attributed, checked, codings, db_date, fhir_address, first_code, member, outcome_internal,
    reference_uuid, safe_error, stored, string, uuid_text,
};
use crate::fhir_patient_write::{invalid, items};
use crate::fhir_write::outcome;

/// The members `FHIREncounter` has, with those of `FHIRDomainResource` and
/// `FHIRResource` (`FH7.287`).
const MEMBERS: [&str; 31] = [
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
    "statusHistory",
    "class",
    "classHistory",
    "type",
    "serviceType",
    "priority",
    "subject",
    "episodeOfCare",
    "basedOn",
    "participant",
    "appointment",
    "period",
    "length",
    "reasonCode",
    "reasonReference",
    "diagnosis",
    "account",
    "hospitalization",
    "location",
    "serviceProvider",
    "partOf",
];

/// The members whose constructor takes only a list (`FH7.287`).
const LISTS: [&str; 16] = [
    "identifier",
    "statusHistory",
    "classHistory",
    "type",
    "episodeOfCare",
    "basedOn",
    "participant",
    "appointment",
    "reasonCode",
    "reasonReference",
    "diagnosis",
    "account",
    "location",
    "contained",
    "extension",
    "modifierExtension",
];

/// What `parseFhirResource` reads (`FH7.288`): the encounter's fields, the
/// patient's uuid, and the performer's and referrer's.
#[derive(Debug, Default)]
struct Parsed {
    fields: Map<String, Value>,
    puuid: String,
    provider: Option<String>,
    referrer: Option<String>,
}

/// The performer and the referrer the participants name (`FH7.288`): a
/// referrer by its `REF` type, the performer by `PPRF`, else the first;
/// what is thrown for a reference that is not a practitioner's.
fn practitioners(
    participants: Option<&Value>,
    fhir: &str,
) -> Result<(Option<String>, Option<String>), String> {
    let (mut provider, mut referrer) = (None, None);
    for (index, participant) in items(participants).into_iter().enumerate() {
        let Some(reference) = string(member(Some(participant), "individual"), "reference") else {
            continue;
        };
        let Some(uuid) = reference_uuid(reference, "Practitioner", fhir).filter(|u| uuid_text(u))
        else {
            return Err(format!(
                "Encounter.participant[{index}].individual.reference is not a valid Practitioner reference"
            ));
        };
        let kinds: Vec<Option<&str>> = items(member(Some(participant), "type"))
            .into_iter()
            .map(|kind| first_code(Some(kind)))
            .collect();
        if kinds.contains(&Some("REF")) {
            referrer = Some(uuid);
        } else if kinds.contains(&Some("PPRF")) || provider.is_none() {
            provider = Some(uuid);
        }
    }
    Ok((provider, referrer))
}

/// `FhirEncounterService::parseFhirResource` (`FH7.288`); what it throws.
async fn parsed(
    conn: &mut PgConnection,
    body: &Value,
    fhir: &str,
) -> Result<Result<Parsed, String>, openemr_db::Error> {
    let at = |key: &str| member(Some(body), key);
    let mut out = Parsed {
        puuid: string(at("subject"), "reference")
            .and_then(|r| reference_uuid(r, "Patient", fhir))
            .filter(|u| !u.is_empty())
            .unwrap_or_default(),
        ..Parsed::default()
    };
    if let Some(code) = string(at("class"), "code") {
        out.fields.insert("class_code".into(), json!(code));
    }
    match db_date(member(at("period"), "start"), "Encounter.period.start") {
        Ok(Some(day)) => {
            let date = stored(conn, day, true).await?;
            out.fields.insert("date".into(), json!(date));
        }
        Ok(None) => {}
        Err(why) => return Ok(Err(why)),
    }
    match practitioners(at("participant"), fhir) {
        Ok((provider, referrer)) => (out.provider, out.referrer) = (provider, referrer),
        Err(why) => return Ok(Err(why)),
    }
    let reason = items(at("reasonCode")).first().copied();
    let display = codings(reason)
        .first()
        .and_then(|coding| string(Some(coding), "display"));
    if let Some(reason) = string(reason, "text").or(display) {
        out.fields.insert("reason".into(), json!(reason));
    }
    let organization = string(at("serviceProvider"), "reference")
        .and_then(|r| reference_uuid(r, "Organization", fhir))
        .filter(|u| uuid_text(u));
    if let Some(uuid) = organization {
        let id: Option<i64> =
            sqlx::query_scalar("SELECT id::bigint FROM facility WHERE uuid = $1::uuid")
                .bind(&uuid)
                .fetch_optional(&mut *conn)
                .await?;
        if let Some(id) = id.filter(|id| *id != 0) {
            out.fields.insert("facility_id".into(), json!(id));
        }
    }
    if let Some(code) = first_code(member(at("hospitalization"), "dischargeDisposition")) {
        out.fields
            .insert("discharge_disposition".into(), json!(code));
    }
    Ok(Ok(out))
}

/// The body checked and parsed, the author and group set and the
/// practitioners resolved (`FH7.289`); the `400` for what fails.
async fn read(
    conn: &mut PgConnection,
    user: &str,
    body: &Map<String, Value>,
) -> Result<Result<(String, Map<String, Value>), Response>, openemr_db::Error> {
    let refused = || safe_error(StatusCode::BAD_REQUEST, "invalid", "Invalid FHIR resource");
    if let Err(refused) = checked(body, ("Encounter", &MEMBERS, &LISTS)) {
        return Ok(Err(refused));
    }
    let fhir = fhir_address(conn).await?;
    let Ok(parsed) = parsed(conn, &Value::Object(body.clone()), &fhir).await? else {
        return Ok(Err(refused()));
    };
    let mut fields = parsed.fields;
    fields.insert("user".into(), json!(user));
    let group = encounters::group_of(conn, user).await?.unwrap_or_default();
    fields.insert("group".into(), json!(group));
    for (uuid, key) in [
        (parsed.provider, "provider_id"),
        (parsed.referrer, "referring_provider_id"),
    ] {
        let Some(uuid) = uuid else { continue };
        let Some(id) = attributed(conn, user, &uuid).await? else {
            return Ok(Err(refused()));
        };
        fields.insert(key.into(), json!(id));
    }
    Ok(Ok((parsed.puuid, fields)))
}

/// `getDefaultEncounterCategoryId`: the `office_visit` category, else 5.
async fn office_visit(conn: &mut PgConnection) -> Result<i64, openemr_db::Error> {
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT pc_catid::bigint FROM openemr_postcalendar_categories \
         WHERE pc_constant_id COLLATE openemr_ci = 'office_visit' ORDER BY pc_catid LIMIT 1",
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(found.filter(|id| *id > 0).unwrap_or(5))
}

/// `POST /fhir/Encounter` (`FH7.289`), by the user `user`: the encounter
/// as the standard API answers its create (`AP6.54`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    user: &str,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let (puuid, mut fields) = match read(conn, user, body).await? {
        Ok(read) => read,
        Err(refused) => return Ok(refused),
    };
    fields.insert("pc_catid".into(), json!(office_visit(conn).await?));
    if !fields.contains_key("provider_id") {
        let own: Option<i64> = sqlx::query_scalar(
            "SELECT id::bigint FROM users WHERE username = $1 ORDER BY id LIMIT 1",
        )
        .bind(user)
        .fetch_optional(&mut *conn)
        .await?;
        fields.insert("provider_id".into(), json!(own.unwrap_or_default()));
    }
    Ok(match stored_new(conn, user, &puuid, fields).await? {
        Written::Row(row) => (StatusCode::CREATED, Json(Value::Object(row))).into_response(),
        Written::Refused(messages) => invalid(&Value::Object(messages)),
        Written::Missing | Written::Failed => outcome_internal(),
    })
}

/// `PUT /fhir/Encounter/:uuid` (`FH7.290`), by the user `user`: the
/// encounter as `GET /fhir/Encounter/:uuid` reads it.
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
    let (puuid, fields) = match read(conn, user, body).await? {
        Ok(read) => read,
        Err(refused) => return Ok(refused),
    };
    match stored_change(conn, user, (&puuid, id), fields).await? {
        Written::Row(_) => fhir_encounter::one(conn, id, Asking::Staff(user)).await,
        Written::Missing => Ok((StatusCode::NOT_FOUND, Json(json!([]))).into_response()),
        Written::Refused(messages) => Ok(invalid(&Value::Object(messages))),
        Written::Failed => Ok(outcome_internal()),
    }
}

#[cfg(test)]
mod tests {
    use super::practitioners;
    use serde_json::json;

    const FHIR: &str = "https://emr.example/apis/default/fhir";
    const ONE: &str = "00000000-0000-4001-8900-000000009601";
    const TWO: &str = "00000000-0000-4001-8900-000000009602";

    fn typed(code: &str, uuid: &str) -> serde_json::Value {
        json!({ "type": [{ "coding": [{ "code": code }] }], "individual": { "reference": format!("Practitioner/{uuid}") } })
    }

    #[test]
    fn participants_give_the_performer_and_referrer() {
        let both = json!([typed("REF", ONE), typed("ATND", TWO)]);
        assert_eq!(
            practitioners(Some(&both), FHIR),
            Ok((Some(TWO.to_owned()), Some(ONE.to_owned())))
        );
        let primary = json!([typed("ATND", ONE), typed("PPRF", TWO)]);
        assert_eq!(
            practitioners(Some(&primary), FHIR),
            Ok((Some(TWO.to_owned()), None))
        );
        let first = json!([typed("ATND", ONE), typed("ATND", TWO)]);
        assert_eq!(
            practitioners(Some(&first), FHIR),
            Ok((Some(ONE.to_owned()), None))
        );
        let patient = json!([{ "individual": { "reference": format!("Patient/{ONE}") } }]);
        assert_eq!(
            practitioners(Some(&patient), FHIR),
            Err("Encounter.participant[0].individual.reference is not a valid Practitioner reference".to_owned())
        );
    }
}
