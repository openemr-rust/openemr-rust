//! `POST /fhir/PractitionerRole` and `PUT /fhir/PractitionerRole/:uuid`
//! (`spec/fhir` `FH7.250`–`FH7.253`): `FhirGenericRestController` (8.6.0),
//! then `FhirPractitionerRoleService` and `PractitionerRoleService`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::Asking;
use crate::fhir_generic_write::{
    checked, fhir_address, first_code, reference_uuid, string, uuid_text,
};
use crate::fhir_patient_write::{invalid, items, set};
use crate::fhir_role;
use crate::fhir_write::outcome;

/// The members `FHIRPractitionerRole` has, with those of
/// `FHIRDomainResource` and `FHIRResource` (`FH7.250`).
const MEMBERS: [&str; 22] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "active",
    "period",
    "practitioner",
    "organization",
    "code",
    "specialty",
    "location",
    "healthcareService",
    "telecom",
    "availableTime",
    "notAvailable",
    "availabilityExceptions",
    "endpoint",
];

/// The members whose constructor takes only a list (`FH7.250`).
const LISTS: [&str; 12] = [
    "identifier",
    "code",
    "specialty",
    "location",
    "healthcareService",
    "telecom",
    "availableTime",
    "notAvailable",
    "endpoint",
    "contained",
    "extension",
    "modifierExtension",
];

/// What `parseFhirResource` makes (`FH7.251`).
struct Parsed {
    practitioner: Option<String>,
    organization: Option<String>,
    role: Option<String>,
    specialty: Option<String>,
}

/// The uuid of a reference of `kind`, when it is one.
fn reference_of(reference: Option<&Value>, kind: &str, fhir: &str) -> Option<String> {
    string(reference, "reference")
        .and_then(|r| reference_uuid(r, kind, fhir))
        .filter(|uuid| uuid_text(uuid))
}

/// `FhirPractitionerRoleService::parseFhirResource` (`FH7.251`).
fn parsed(body: &Value, fhir: &str) -> Parsed {
    let at = |key: &str| set(Some(body), key);
    let first_concept = |key: &str| first_code(items(at(key)).first().copied()).map(str::to_owned);
    Parsed {
        practitioner: reference_of(at("practitioner"), "Practitioner", fhir),
        organization: reference_of(at("organization"), "Organization", fhir),
        role: first_concept("code"),
        specialty: first_concept("specialty"),
    }
}

/// `validateSuppliedCodes` (`FH7.252`): a code its list lacks, refused; one
/// it has in another case, as the list writes it, by which it is read back.
async fn codes_refused(
    conn: &mut PgConnection,
    parsed: &mut Parsed,
) -> Result<Option<Response>, openemr_db::Error> {
    let checks = [
        (
            &mut parsed.role,
            "us-core-provider-role",
            "code",
            "PractitionerRole.code",
        ),
        (
            &mut parsed.specialty,
            "us-core-provider-specialty",
            "specialty",
            "PractitionerRole.specialty",
        ),
    ];
    for (code, list, field, label) in checks {
        let Some(code) = code else { continue };
        let known: Option<String> = sqlx::query_scalar(
            "SELECT option_id FROM list_options WHERE list_id COLLATE openemr_ci = $1 \
             AND option_id = $2 COLLATE openemr_ci ORDER BY option_id <> $2 LIMIT 1",
        )
        .bind(list)
        .bind(code.as_str())
        .fetch_optional(&mut *conn)
        .await?;
        let Some(known) = known else {
            let text = format!("{label} is not an option of the {list} list");
            return Ok(Some(invalid(&json!({ field: text }))));
        };
        *code = known;
    }
    Ok(None)
}

/// A row of `facility_user_ids` with a new uuid, recorded in
/// `uuid_registry`; the uuid.
async fn insert_row(
    conn: &mut PgConnection,
    (user, facility): (i64, i64),
    (field, value): (&str, &str),
) -> Result<uuid::Uuid, openemr_db::Error> {
    let uuid = openemr_db::password::comb_uuid();
    sqlx::query(
        "INSERT INTO facility_user_ids (uuid, uid, facility_id, field_id, field_value) \
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(uuid)
    .bind(user)
    .bind(facility)
    .bind(field)
    .bind(value)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, \
           document_drive, mapped, created) \
         VALUES ($1, 'facility_user_ids', 'id', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
    )
    .bind(uuid)
    .execute(&mut *conn)
    .await?;
    Ok(uuid)
}

/// The body checked and parsed.
async fn read(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Result<Parsed, Response>, openemr_db::Error> {
    if let Err(refused) = checked(body, ("PractitionerRole", &MEMBERS, &LISTS)) {
        return Ok(Err(refused));
    }
    let fhir = fhir_address(conn).await?;
    Ok(Ok(parsed(&Value::Object(body.clone()), &fhir)))
}

/// The id of the row of `table` whose uuid is `uuid`.
async fn id_of(
    conn: &mut PgConnection,
    table: &str,
    uuid: &str,
) -> Result<Option<i64>, openemr_db::Error> {
    // Safe: the table is one of two constants.
    let sql = format!("SELECT id::bigint FROM {table} WHERE uuid = $1::uuid");
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(uuid)
        .fetch_optional(&mut *conn)
        .await?)
}

/// `POST /fhir/PractitionerRole` (`FH7.252`): the practitioner placed at
/// the facility, answered with the role's uuid.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let mut parsed = match read(conn, body).await? {
        Ok(parsed) => parsed,
        Err(refused) => return Ok(refused),
    };
    let Some(practitioner) = parsed.practitioner.as_deref() else {
        let text = "FHIR PractitionerRole requires a Practitioner reference";
        return Ok(invalid(&json!({ "practitioner": text })));
    };
    let Some(user) = id_of(conn, "users", practitioner).await? else {
        let text = format!("Practitioner reference could not be resolved: {practitioner}");
        return Ok(invalid(&json!({ "practitioner": text })));
    };
    let Some(organization) = parsed.organization.as_deref() else {
        let text = "FHIR PractitionerRole requires an Organization reference";
        return Ok(invalid(&json!({ "organization": text })));
    };
    let Some(facility) = id_of(conn, "facility", organization).await? else {
        let text = format!("Organization reference could not be resolved: {organization}");
        return Ok(invalid(&json!({ "organization": text })));
    };
    if user == 0 {
        let text = "A resolvable practitioner reference is required";
        return Ok(invalid(&json!({ "practitioner": text })));
    }
    if facility == 0 {
        let text = "A resolvable organization (facility) reference is required";
        return Ok(invalid(&json!({ "organization": text })));
    }
    if let Some(refused) = codes_refused(conn, &mut parsed).await? {
        return Ok(refused);
    }
    let existing: Option<i64> = sqlx::query_scalar(
        "SELECT id::bigint FROM facility_user_ids \
         WHERE uid = $1 AND facility_id = $2 AND field_id COLLATE openemr_ci = 'provider_id' LIMIT 1",
    )
    .bind(user)
    .bind(facility)
    .fetch_optional(&mut *conn)
    .await?;
    if existing.is_some() {
        let text = "A PractitionerRole already exists for this practitioner/facility pair";
        return Ok(invalid(&json!({ "role": text })));
    }
    let uuid = insert_row(conn, (user, facility), ("provider_id", &user.to_string())).await?;
    for (field, value) in [
        ("role_code", &parsed.role),
        ("specialty_code", &parsed.specialty),
    ] {
        if let Some(value) = value {
            insert_row(conn, (user, facility), (field, value)).await?;
        }
    }
    let made = json!({ "uuid": uuid.to_string() });
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

/// `PUT /fhir/PractitionerRole/:uuid` (`FH7.253`): its role and
/// specialty set, answered as `GET` reads it.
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
    let mut parsed = match read(conn, body).await? {
        Ok(parsed) => parsed,
        Err(refused) => return Ok(refused),
    };
    if !uuid_text(id) {
        return Ok(invalid(&json!({ "uuid": "invalid uuid format" })));
    }
    let marker: Option<(Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT uid::bigint, facility_id::bigint FROM facility_user_ids \
         WHERE uuid = $1::uuid AND field_id COLLATE openemr_ci = 'provider_id'",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((uid, facility)) = marker else {
        return Ok(invalid(&json!({ "uuid": "PractitionerRole not found" })));
    };
    let (uid, facility) = (uid.unwrap_or_default(), facility.unwrap_or_default());
    if let Some(refused) = codes_refused(conn, &mut parsed).await? {
        return Ok(refused);
    }
    for (field, value) in [
        ("role_code", &parsed.role),
        ("specialty_code", &parsed.specialty),
    ] {
        let Some(value) = value else { continue };
        let changed = sqlx::query(
            "UPDATE facility_user_ids SET field_value = $1 \
             WHERE uid = $2 AND facility_id = $3 AND field_id COLLATE openemr_ci = $4",
        )
        .bind(value)
        .bind(uid)
        .bind(facility)
        .bind(field)
        .execute(&mut *conn)
        .await?;
        if changed.rows_affected() == 0 {
            insert_row(conn, (uid, facility), (field, value)).await?;
        }
    }
    fhir_role::one(conn, id, Asking::Staff(user)).await
}

#[cfg(test)]
mod tests {
    use super::parsed;
    use serde_json::json;

    const FHIR: &str = "https://emr.example/apis/default/fhir";

    #[test]
    fn a_role_names_a_practitioner_a_facility_and_codes() {
        let body = json!({
            "practitioner": { "reference": "Practitioner/00000000-0000-4001-8900-000000009601" },
            "organization": { "reference": "Organization/nope" },
            "code": [{ "coding": [{ "code": "102L00000X" }] }],
            "specialty": [{ "coding": [] }],
        });
        let read = parsed(&body, FHIR);
        assert_eq!(
            read.practitioner.as_deref(),
            Some("00000000-0000-4001-8900-000000009601")
        );
        assert_eq!(read.organization, None);
        assert_eq!(read.role.as_deref(), Some("102L00000X"));
        assert_eq!(read.specialty, None);
    }
}
