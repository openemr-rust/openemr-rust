//! The FHIR `Location` resource (`fhir:FH7.82`–`FH7.86`), as OpenEMR's
//! `FhirLocationService` builds it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_core::access::Wanted;
use openemr_db::fhir_locations::{self, PLACES, Place};
use openemr_db::prescriptions::business_entity;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_encounter::{Asking, coding, given};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, full_uuid, not_a_uuid, refused,
};

mod places;

/// What of homes the caller may see (`FH7.84`).
#[derive(Debug, Clone, Copy)]
struct Seen {
    patient_homes: bool,
    user_homes: bool,
}

impl Seen {
    /// Whether the address and numbers of a location of `place` are seen.
    const fn shown(self, place: Place) -> bool {
        match place {
            Place::PatientHome => self.patient_homes,
            Place::UserHome => self.user_homes,
            Place::Facility => true,
        }
    }
}

/// The resource (`FH7.83`) of a location of the kind `place`; `contacts` says
/// whether its address and numbers are sent.
fn resource(place: Place, record: &Map<String, Value>, contacts: bool, offset: &str) -> Value {
    let mut out = json!({
        "resourceType": "Location",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1" },
        "status": "active",
    });
    out["name"] = match (place, given(record, "name")) {
        (Place::Facility, Some(name)) => json!(name),
        (Place::Facility, None) => {
            let url = "http://hl7.org/fhir/StructureDefinition/data-absent-reason";
            json!({ "extension": [{ "valueCode": "unknown", "url": url }] })
        }
        _ => json!("Home Address"),
    };
    if let Some(changed) = given(record, "last_updated") {
        out["meta"]["lastUpdated"] = json!(format!("{}{offset}", changed.replacen(' ', "T", 1)));
    }
    if let Some(npi) = given(record, "npi") {
        out["identifier"] = json!([{ "system": "http://hl7.org/fhir/sid/us-npi", "value": npi }]);
    }
    if let Some(code) = given(record, "pos")
        && let code = format!("{code:0>2}")
        && let Some(name) = places::name(&code)
    {
        out["type"] = json!([{ "coding": [coding(places::SYSTEM, &code, Some(name))] }]);
    }
    if contacts {
        contact(&mut out, record);
    }
    out
}

/// The address and the ways to reach it.
fn contact(out: &mut Value, record: &Map<String, Value>) {
    let mut address = Map::new();
    if let Some(street) = given(record, "street") {
        address.insert("line".to_owned(), json!([street]));
    }
    for (key, member) in [
        ("city", "city"),
        ("state", "state"),
        ("postal_code", "postalCode"),
        ("country", "country"),
    ] {
        if let Some(value) = given(record, key) {
            address.insert(member.to_owned(), json!(value));
        }
    }
    if !address.is_empty() {
        address.insert("type".to_owned(), json!("physical"));
        out["address"] = Value::Object(address);
    }
    let telecom: Vec<Value> = ["phone", "fax", "email", "url"]
        .into_iter()
        .filter_map(|system| {
            let value = given(record, system)?;
            Some(json!({ "system": system, "value": value }))
        })
        .collect();
    if !telecom.is_empty() {
        out["telecom"] = Value::Array(telecom);
    }
}

/// A search: by id and page, and the name starts wanted.
#[derive(Debug, Default, PartialEq, Eq)]
struct Search {
    by: ByPatient,
    names: Vec<Vec<String>>,
    /// The columns each address parameter searches and the starts wanted
    /// (`FH7.324`).
    parts: Vec<(&'static [&'static str], Vec<String>)>,
}

/// The columns of `LocationService`'s locations each address parameter
/// searches (`FhirLocationService`).
const ADDRESSES: [(&str, &[&str]); 4] = [
    ("address", &["street", "city", "postal_code", "state"]),
    ("address-city", &["city"]),
    ("address-state", &["state"]),
    ("address-postalcode", &["postal_code"]),
];

/// The search of the parameters `pairs` (`FH7.82`, `FH7.86`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let (mut names, mut rest, mut parts) = (Vec::new(), Vec::new(), Vec::new());
    for (key, value) in pairs {
        if let Some((_, columns)) = ADDRESSES.iter().find(|(name, _)| name == key) {
            let starts: Vec<String> = value
                .split(',')
                .filter(|v| !v.is_empty())
                .map(str::to_lowercase)
                .collect();
            if !starts.is_empty() {
                parts.push((*columns, starts));
            }
            continue;
        }
        match key.as_str() {
            "name" => {
                let starts: Vec<String> = value
                    .split(',')
                    .filter(|v| !v.is_empty())
                    .map(str::to_lowercase)
                    .collect();
                if !starts.is_empty() {
                    names.push(starts);
                }
            }
            _ if key.starts_with("name:") || key.starts_with("address") => {
                return Err(Refused::NotBuilt);
            }
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    Ok(Search {
        by: by_patient_changed(&rest)?,
        names,
        parts,
    })
}

/// Whether `row` meets every address parameter of `search`.
fn meets(search: &Search, row: &Map<String, Value>) -> bool {
    search.parts.iter().all(|(columns, starts)| {
        columns.iter().any(|column| {
            given(row, column)
                .map(str::to_lowercase)
                .is_some_and(|value| starts.iter().any(|s| value.starts_with(s)))
        })
    })
}

async fn may(
    conn: &mut PgConnection,
    username: &str,
    section: &str,
    value: &str,
) -> Result<bool, openemr_db::Error> {
    openemr_db::access::check(conn, username, section, value, Wanted::Any).await
}

/// The locations of `search` that `asking` may see, one page of them; with
/// `homes`, of homes only those of these patients (`FH7.336`).
async fn found(
    conn: &mut PgConnection,
    search: Search,
    asking: Asking<'_>,
    homes: Option<&[String]>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [Table::PatientData, Table::Facility, Table::Users] {
        records::fill_missing_uuids(conn, table).await?;
    }
    fhir_locations::map_all(conn).await?;
    // A patient's context has its own home and the facilities (`FH7.84`).
    let (patient, seen) = match asking {
        Asking::Patient(patient) => (
            Some(patient),
            Seen {
                patient_homes: true,
                user_homes: false,
            },
        ),
        Asking::Staff(username) => (
            None,
            Seen {
                patient_homes: may(conn, username, "patients", "demo").await?,
                user_homes: may(conn, username, "admin", "users").await?,
            },
        ),
    };
    let mut rows = Vec::new();
    for place in PLACES {
        if (patient.is_some() || homes.is_some()) && place == Place::UserHome {
            continue;
        }
        for row in fhir_locations::search(conn, place, &search.by.ids, patient).await? {
            if place == Place::PatientHome
                && let Some(homes) = homes
                && !given(&row, "owner").is_some_and(|owner| homes.iter().any(|h| h == owner))
            {
                continue;
            }
            let name = match place {
                Place::Facility => given(&row, "name").map(str::to_lowercase),
                Place::PatientHome | Place::UserHome => Some("home address".to_owned()),
            };
            let named = search.names.iter().all(|starts| {
                name.as_ref()
                    .is_some_and(|n| starts.iter().any(|s| n.starts_with(s)))
            });
            // A home's address is searched only by one who may see it.
            let addressed = search.parts.is_empty() || (seen.shown(place) && meets(&search, &row));
            if named && addressed {
                rows.push((place, row));
            }
        }
    }
    // A patient's home on `patient_data.date`, the others on `last_updated`,
    // as OpenEMR's `LocationService` names them (`FH7.313`).
    let rows = search
        .by
        .changed_by(conn, rows, |(_, row)| {
            row.get("last_updated").and_then(Value::as_str)
        })
        .await?;
    let entity = business_entity(conn).await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(search
        .by
        .page(rows)
        .iter()
        .map(|(place, row)| managed(resource(*place, row, seen.shown(*place), &offset), entity))
        .collect())
}

fn managed(mut location: Value, entity: Option<Uuid>) -> Value {
    if let Some(entity) = entity {
        location["managingOrganization"] = json!({
            "reference": format!("Organization/{entity}"),
            "type": "Organization",
        });
    }
    location
}

/// `GET /fhir/Location/:uuid` (`FH7.82`).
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
        ..Search::default()
    };
    let mut resources = found(conn, by_id, asking, None).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/Location` (`FH7.82`).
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
    searched(conn, site, query.unwrap_or_default(), asking, None).await
}

/// The search `query`, of homes only those of the patients `homes`
/// (`FH7.336`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn of_patients(
    conn: &mut PgConnection,
    site: &str,
    query: &str,
    asking: Asking<'_>,
    homes: &[String],
) -> Result<Response, openemr_db::Error> {
    searched(conn, site, query, asking, Some(homes)).await
}

async fn searched(
    conn: &mut PgConnection,
    site: &str,
    query: &str,
    asking: Asking<'_>,
    homes: Option<&[String]>,
) -> Result<Response, openemr_db::Error> {
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect();
    let search = match search(&pairs) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, search, asking, homes).await?;
    bundle(conn, site, "Location", resources).await
}

#[cfg(test)]
mod tests {
    use super::{Place, meets, resource, search};
    use serde_json::json;

    #[test]
    fn a_home_without_leave_shows_no_address() {
        let record = json!({"uuid": "u", "street": "1 Synthetic Way", "phone": "555-0100"});
        let record = record.as_object().expect("object");
        let hidden = resource(Place::PatientHome, record, false, "+00:00");
        assert_eq!(hidden["name"], "Home Address");
        assert!(hidden.get("address").is_none() && hidden.get("telecom").is_none());
        let shown = resource(Place::PatientHome, record, true, "+00:00");
        assert_eq!(shown["address"]["type"], "physical");
        assert!(shown["address"].get("period").is_none());
        let office = json!({"name": "Clinic", "pos": "11"});
        let office = resource(
            Place::Facility,
            office.as_object().expect("object"),
            true,
            "",
        );
        assert_eq!(office["type"][0]["coding"][0]["display"], "Office");
    }

    #[test]
    fn an_address_is_found_by_the_start_of_a_part() {
        let row = json!({"street": "9 Synthetic Row", "city": "Testville", "postal_code": "04321"});
        let row = row.as_object().expect("object");
        let finds = |key: &str, value: &str| {
            meets(
                &search(&[(key.to_owned(), value.to_owned())]).expect("built"),
                row,
            )
        };
        assert!(finds("address", "9 synth"), "FH7.324");
        assert!(finds("address", "043"));
        assert!(!finds("address", "row"));
        assert!(finds("address-city", "x,test"));
        assert!(!finds("address-state", "test"));
        assert!(search(&[("address:contains".to_owned(), "x".to_owned())]).is_err());
    }
}
