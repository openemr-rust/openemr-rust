//! The FHIR `PractitionerRole` resource (`fhir:FH7.175`–`FH7.177`), what a
//! practitioner does at a facility, as OpenEMR's
//! `FhirPractitionerRoleService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::records::{self, Table};
use openemr_db::{fhir_locations, fhir_roles};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::fhir_encounter::{Asking, coding, given, instant};
use crate::fhir_search::{ByPatient, bundle, by_patient_changed, full_uuid, not_a_uuid, refused};

/// What to read: the ids and paging, practitioners and specialties.
#[derive(Default)]
struct Search {
    by: ByPatient,
    practitioners: Vec<Vec<uuid::Uuid>>,
    specialties: Vec<Vec<String>>,
}

/// A provider taxonomy code with its title.
fn taxonomy(record: &Map<String, Value>, code: &str, title: &str) -> Option<Value> {
    let code = given(record, code)?;
    let title = given(record, title);
    let system = "http://nucc.org/provider-taxonomy";
    let mut concept = json!({ "coding": [coding(system, code, title)] });
    if let Some(title) = title {
        concept["text"] = json!(title);
    }
    Some(json!([concept]))
}

/// The resource of a role (`FH7.176`).
fn resource(record: &Map<String, Value>, offset: &str) -> Value {
    let mut out = json!({
        "resourceType": "PractitionerRole",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1" },
    });
    if let Some(changed) = given(record, "last_update") {
        out["meta"]["lastUpdated"] = json!(instant(changed, offset));
    }
    // Said only of someone who no longer works here.
    if given(record, "active").is_none() {
        out["active"] = json!(false);
    }
    for (member, kind, id, name) in [
        ("practitioner", "Practitioner", "uuuid", "user_name"),
        ("organization", "Organization", "fuuid", "facility_name"),
    ] {
        if let Some(id) = given(record, id) {
            out[member] = json!({ "reference": format!("{kind}/{id}") });
            if let Some(name) = given(record, name) {
                out[member]["display"] = json!(name);
            }
        }
    }
    if let Some(code) = taxonomy(record, "role_code", "role_title") {
        out["code"] = code;
    }
    if let Some(specialty) = taxonomy(record, "specialty_code", "specialty_title") {
        out["specialty"] = specialty;
    }
    if let Some(place) = given(record, "luuid") {
        out["location"] = json!([{ "reference": format!("Location/{place}"), "type": "Location" }]);
    }
    let telecom: Vec<Value> = [
        ("phonew1", "phone"),
        ("fax", "fax"),
        ("email", "email"),
        ("url", "url"),
    ]
    .iter()
    .filter_map(|(column, system)| {
        given(record, column)
            .map(|value| json!({ "system": system, "value": value, "use": "work" }))
    })
    .collect();
    if !telecom.is_empty() {
        out["telecom"] = Value::Array(telecom);
    }
    out
}

async fn found(conn: &mut PgConnection, search: &Search) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [Table::FacilityUserIds, Table::Users, Table::Facility] {
        records::fill_missing_uuids(conn, table).await?;
    }
    fhir_locations::map_all(conn).await?;
    let rows = fhir_roles::search(
        conn,
        &search.by.ids,
        &search.practitioners,
        &search.specialties,
    )
    .await?;
    let rows = search.by.changed(conn, rows, "role_last_updated").await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(search
        .by
        .page(rows)
        .iter()
        .map(|row| resource(row, &offset))
        .collect())
}

/// `GET /fhir/PractitionerRole/:uuid` (`FH7.175`): a directory entry, for any
/// caller the route allows.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn one(
    conn: &mut PgConnection,
    id: &str,
    _asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    let Some(uuid) = full_uuid(id) else {
        return Ok(not_a_uuid());
    };
    let by_id = Search {
        by: ByPatient::one(uuid),
        ..Search::default()
    };
    let mut resources = found(conn, &by_id).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/PractitionerRole` (`FH7.175`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn list(
    conn: &mut PgConnection,
    site: &str,
    query: Option<&str>,
    _asking: Asking<'_>,
) -> Result<Response, openemr_db::Error> {
    let mut search = Search::default();
    let mut rest: Vec<(String, String)> = Vec::new();
    for (key, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()).into_owned() {
        let values = value.split(',').filter(|v| !v.is_empty());
        match key.as_str() {
            "practitioner" if !value.is_empty() => search.practitioners.push(
                values
                    .filter_map(|v| full_uuid(v.strip_prefix("Practitioner/").unwrap_or(v)))
                    .collect(),
            ),
            "specialty" if !value.is_empty() => {
                search.specialties.push(values.map(str::to_owned).collect());
            }
            // A patient is no property of a role: it finds nothing.
            "patient" => rest.push(("unknown".to_owned(), value)),
            _ => rest.push((key, value)),
        }
    }
    search.by = match by_patient_changed(&rest) {
        Ok(by) => by,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, &search).await?;
    bundle(conn, site, "PractitionerRole", resources).await
}

#[cfg(test)]
mod tests {
    use super::resource;
    use serde_json::json;

    #[test]
    fn an_e_mail_needs_no_fax_and_a_leaver_is_inactive() {
        let record = json!({ "uuid": "x", "email": "synthetic@example.org" });
        let out = resource(record.as_object().expect("object"), "+00:00");
        assert_eq!(out["telecom"][0]["system"], "email");
        assert_eq!(out["active"], false);
    }
}
