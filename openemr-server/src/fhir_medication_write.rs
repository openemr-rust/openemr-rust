//! `POST /fhir/Medication` and `PUT /fhir/Medication/:uuid` (`spec/fhir`
//! `FH7.258`–`FH7.261`): `FhirGenericRestController` (8.6.0), then
//! `FhirMedicationService` and `DrugService`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::Asking;
use crate::fhir_generic_write::{
    checked, codings, first_code, member, openemr_code, string, uuid_text,
};
use crate::fhir_medication;
use crate::fhir_patient_write::{invalid, set};
use crate::fhir_write::outcome;

/// `RxNorm`'s code system.
const RXNORM: &str = "http://www.nlm.nih.gov/research/umls/rxnorm";

/// The members `FHIRMedication` has, with those of `FHIRDomainResource`
/// and `FHIRResource` (`FH7.258`).
const MEMBERS: [&str; 16] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "code",
    "status",
    "manufacturer",
    "form",
    "amount",
    "ingredient",
    "batch",
];

/// The members whose constructor takes only a list (`FH7.258`).
const LISTS: [&str; 5] = [
    "identifier",
    "ingredient",
    "contained",
    "extension",
    "modifierExtension",
];

/// The NCI form codes OpenEMR stores, and the `drug_form` option of each.
const FORMS: [(&str, &str); 11] = [
    ("C60928", "1"),
    ("C42998", "2"),
    ("C25158", "3"),
    ("C42986", "4"),
    ("C48544", "5"),
    ("C28254", "6"),
    ("C44278", "7"),
    ("C42944", "8"),
    ("C48491", "9"),
    ("C28944", "10"),
    ("C42966", "11"),
];

/// The drug's fields (`FH7.259`): `active`, `drug_code`, `name` and
/// `form`; or the refusal of a code no system OpenEMR knows names.
#[derive(Default)]
struct Drug {
    active: Option<i16>,
    code: Option<String>,
    name: Option<String>,
    form: Option<&'static str>,
    refused: bool,
}

/// `FhirMedicationService::parseFhirResource` (`FH7.259`).
fn parsed(body: &Value) -> Drug {
    let at = |key: &str| set(Some(body), key);
    let mut drug = Drug::default();
    if let Some(Value::String(status)) = at("status")
        && !status.is_empty()
    {
        drug.active = Some(i16::from(status == "active"));
    }
    let concept = at("code");
    let all = codings(concept);
    let mut display = None;
    let mut coded = false;
    for coding in &all {
        let code = string(Some(coding), "code");
        if display.is_none() {
            display = string(Some(coding), "display");
        }
        coded |= code.is_some();
        if drug.code.is_none()
            && member(Some(coding), "system") == Some(&json!(RXNORM))
            && let Some(code) = code
        {
            drug.code = Some(openemr_code(RXNORM, &json!(code)));
        }
    }
    if drug.code.is_none() {
        drug.code = all.iter().find_map(|coding| {
            let code = string(Some(coding), "code")?;
            let system = match member(Some(coding), "system") {
                Some(Value::String(system)) if !system.is_empty() => system.as_str(),
                _ => return None,
            };
            Some(openemr_code(system, &json!(code))).filter(|stored| stored.contains(':'))
        });
    }
    drug.refused = coded && drug.code.is_none();
    drug.name = display
        .or_else(|| string(concept, "text"))
        .map(str::to_owned);
    drug.form = first_code(at("form")).and_then(|code| {
        FORMS
            .iter()
            .find(|(nci, _)| *nci == code)
            .map(|(_, form)| *form)
    });
    drug
}

/// The body checked and read; the refusal of a code (`FH7.259`).
fn read(body: &Map<String, Value>) -> Result<Drug, Response> {
    checked(body, ("Medication", &MEMBERS, &LISTS))?;
    let drug = parsed(&Value::Object(body.clone()));
    if drug.refused {
        let text = "Medication.code.coding carries no system OpenEMR recognises, so the code cannot be stored without misattributing it";
        return Err(invalid(&json!({ "code": text })));
    }
    Ok(drug)
}

/// `POST /fhir/Medication` (`FH7.260`): a drug, answered with its id and
/// uuid.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    let drug = match read(body) {
        Ok(drug) => drug,
        Err(refused) => return Ok(refused),
    };
    let Some(name) = drug.name.filter(|name| !name.is_empty()) else {
        return Ok(invalid(&json!({ "name": "A medication name is required" })));
    };
    let uuid = openemr_db::password::comb_uuid();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO drugs (uuid, name, active, drug_code, form) \
         VALUES ($1, $2, coalesce($3, 1), $4, coalesce($5, '0')) RETURNING drug_id::bigint",
    )
    .bind(uuid)
    .bind(&name)
    .bind(drug.active)
    .bind(drug.code)
    .bind(drug.form)
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, \
           document_drive, mapped, created) \
         VALUES ($1, 'drugs', 'drug_id', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
    )
    .bind(uuid)
    .execute(&mut *conn)
    .await?;
    let made = json!({ "drug_id": id, "uuid": uuid.to_string() });
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

/// `PUT /fhir/Medication/:uuid` (`FH7.261`): the drug changed, answered as
/// `GET` reads it.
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
    let drug = match read(body) {
        Ok(drug) => drug,
        Err(refused) => return Ok(refused),
    };
    let known = uuid_text(id)
        && sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM drugs WHERE uuid = $1::uuid)",
        )
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    if !known {
        let messages = json!({ "uuid": { "invalid or nonexisting value": format!("value {id}") } });
        return Ok(invalid(&messages));
    }
    if drug.active.is_none() && drug.code.is_none() && drug.name.is_none() && drug.form.is_none() {
        return Ok(invalid(
            &json!({ "data": "No recognized fields to update" }),
        ));
    }
    sqlx::query(
        "UPDATE drugs SET active = coalesce($1, active), drug_code = coalesce($2, drug_code), \
           name = coalesce($3, name), form = coalesce($4, form) WHERE uuid = $5::uuid",
    )
    .bind(drug.active)
    .bind(drug.code)
    .bind(drug.name)
    .bind(drug.form)
    .bind(id)
    .execute(&mut *conn)
    .await?;
    fhir_medication::one(conn, id, Asking::Staff(user)).await
}

#[cfg(test)]
mod tests {
    use super::parsed;
    use serde_json::json;

    #[test]
    fn a_drug_takes_its_rxnorm_code_and_name() {
        let drug = parsed(&json!({
            "status": "inactive",
            "code": { "coding": [
                { "system": "http://hl7.org/fhir/sid/ndc", "code": "0000-1", "display": "Salve" },
                { "system": "http://www.nlm.nih.gov/research/umls/rxnorm", "code": "197361" },
            ] },
            "form": { "coding": [{ "code": "C28944" }] },
        }));
        assert_eq!(drug.active, Some(0));
        assert_eq!(drug.code.as_deref(), Some("RXCUI:197361"));
        assert_eq!(drug.name.as_deref(), Some("Salve"));
        assert_eq!(drug.form, Some("10"));
        let ndc = parsed(
            &json!({ "code": { "coding": [{ "system": "http://hl7.org/fhir/sid/ndc", "code": "0000-1" }] } }),
        );
        assert_eq!(ndc.code.as_deref(), Some("NDC:0000-1"));
        let unknown =
            parsed(&json!({ "code": { "coding": [{ "system": "http://x", "code": "1" }] } }));
        assert!(unknown.refused);
    }
}
