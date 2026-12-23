//! `POST /fhir/Observation` and `PUT /fhir/Observation/:uuid` (`spec/fhir`
//! `FH7.291`–`FH7.293`): `FhirGenericRestController` (8.6.0), then
//! `FhirObservationService::getWriteServiceForResource`
//! (`src/Services/FHIR/FhirObservationService.php`), which sends a write
//! to the service its category and code name, and refuses every one but
//! vital signs.

use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value, json};

use crate::fhir_generic_write::{checked, codings, member, string};
use crate::fhir_patient_write::{invalid, items};
use crate::fhir_vitals_write;
use crate::fhir_write::outcome;

/// The members `FHIRObservation` has, with those of `FHIRDomainResource`
/// and `FHIRResource` (`FH7.291`).
const MEMBERS: [&str; 45] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "basedOn",
    "partOf",
    "status",
    "category",
    "code",
    "subject",
    "focus",
    "encounter",
    "effectiveDateTime",
    "effectivePeriod",
    "effectiveTiming",
    "effectiveInstant",
    "issued",
    "performer",
    "valueQuantity",
    "valueCodeableConcept",
    "valueString",
    "valueBoolean",
    "valueInteger",
    "valueRange",
    "valueRatio",
    "valueSampledData",
    "valueTime",
    "valueDateTime",
    "valuePeriod",
    "dataAbsentReason",
    "interpretation",
    "note",
    "bodySite",
    "method",
    "specimen",
    "device",
    "referenceRange",
    "hasMember",
    "derivedFrom",
    "component",
];

/// The members whose constructor takes only a list (`FH7.291`).
const LISTS: [&str; 15] = [
    "identifier",
    "basedOn",
    "partOf",
    "category",
    "focus",
    "performer",
    "interpretation",
    "note",
    "referenceRange",
    "hasMember",
    "derivedFrom",
    "component",
    "contained",
    "extension",
    "modifierExtension",
];

/// The codes a service stores: some, or any.
enum Codes {
    Some(&'static [&'static str]),
    Any,
}

/// One of `FhirObservationService`'s services, in the order it is given
/// them: its categories, its codes, and why it refuses a write (`None` for
/// the one that writes).
struct Store {
    categories: &'static [&'static str],
    codes: Codes,
    refusal: Option<&'static str>,
}

/// The services, in `FhirObservationService::__construct`'s order.
const STORES: [Store; 10] = [
    Store {
        categories: &["social-history"],
        codes: Codes::Some(&["72166-2", "401201003"]),
        refusal: Some(
            "social history observations are a view over the patient history record; write them through that record",
        ),
    },
    Store {
        categories: &["vital-signs"],
        codes: Codes::Some(&[
            "85353-1", "9279-1", "8867-4", "2708-6", "59408-5", "8310-5", "8327-9", "8302-2",
            "9843-4", "29463-7", "39156-5", "85354-9", "8289-1", "59576-9", "77606-2", "96607-7",
            "8480-6", "8462-4", "3151-8", "3150-0",
        ]),
        refusal: None,
    },
    Store {
        categories: &["laboratory"],
        codes: Codes::Any,
        refusal: Some(
            "laboratory results are written through their procedure order; Observation write for laboratory is not implemented yet",
        ),
    },
    Store {
        categories: &[
            "survey",
            "exam",
            "social-history",
            "vital-signs",
            "imaging",
            "laboratory",
            "procedure",
            "therapy",
        ],
        codes: Codes::Any,
        refusal: Some(
            "observation form results are written through their form; Observation write for this category is not implemented yet",
        ),
    },
    Store {
        categories: &["survey", "sdoh", "social-history"],
        codes: Codes::Some(&[
            "82810-3",
            "86645-9",
            "733423003",
            "Z59.41",
            "Z59.819",
            "713458007",
            "Z59.82",
            "Z59.12",
            "706892001",
            "Z65.8",
            "1184702004",
            "Z59.86",
            "105412007",
            "Z59.86",
            "Z60.8",
            "Z60.9",
        ]),
        refusal: Some(
            "SDOH observations are a view over the patient history record; write them through that record",
        ),
    },
    Store {
        categories: &["social-history"],
        codes: Codes::Some(&["76690-7"]),
        refusal: Some(
            "patient-derived observations are a view over patient demographics; write them through Patient",
        ),
    },
    Store {
        categories: &["social-history"],
        codes: Codes::Some(&["11341-5", "86188-0"]),
        refusal: Some(
            "employer-derived observations are a view over employer demographics; write them through Patient",
        ),
    },
    Store {
        categories: &["observation-adi-documentation"],
        codes: Codes::Some(&["75320-2", "75787-2", "78823-2", "42348-3"]),
        refusal: Some(
            "advance directive observations are written through their document; Observation write is not implemented for them",
        ),
    },
    Store {
        categories: &["treatment-intervention-preference"],
        codes: Codes::Some(&[
            "75773-2", "81329-5", "81330-3", "81331-1", "81332-9", "81333-7", "81336-0", "81337-8",
            "81376-6", "81378-2",
        ]),
        refusal: Some(
            "treatment intervention preferences are not writable through Observation yet",
        ),
    },
    Store {
        categories: &["care-experience-preference"],
        codes: Codes::Some(&[
            "95541-9", "81364-2", "81365-9", "103980-9", "81338-6", "81342-8", "81343-6",
            "81362-6", "81363-4",
        ]),
        refusal: Some("care experience preferences are not writable through Observation yet"),
    },
];

/// The codes of a concept's codings that are text, not empty.
fn codes_of(concept: Option<&Value>) -> Vec<&str> {
    codings(concept)
        .into_iter()
        .filter_map(|coding| string(Some(coding), "code"))
        .collect()
}

/// `getWriteServiceForResource` (`FH7.292`): the store that takes the
/// body, or the messages refusing it.
fn routed(body: &Value) -> Result<(), Value> {
    let codes = codes_of(member(Some(body), "code"));
    if codes.is_empty() {
        return Err(json!({ "code": "Observation.code is required (FHIR R4 1..1)" }));
    }
    let categories: Vec<&str> = items(member(Some(body), "category"))
        .into_iter()
        .filter(|concept| concept.is_object() || concept.is_array())
        .flat_map(|concept| codes_of(Some(concept)))
        .collect();
    if categories.is_empty() {
        return Err(
            json!({ "category": "Observation.category is required to route a write; it decides which store the code belongs to" }),
        );
    }
    let named = codes.join("\", \"");
    let matched = STORES.iter().find(|store| {
        categories.iter().any(|c| store.categories.contains(c))
            && match store.codes {
                Codes::Any => true,
                Codes::Some(known) => codes.iter().any(|c| known.contains(c)),
            }
    });
    let Some(store) = matched else {
        let text = format!(
            "Observation.code \"{named}\" is not a code OpenEMR stores under category \"{}\"",
            categories.join("\", \"")
        );
        return Err(json!({ "code": text }));
    };
    if let Some(reason) = store.refusal {
        return Err(
            json!({ "code": format!("Observation.code \"{named}\" cannot be written: {reason}") }),
        );
    }
    let _ = store;
    Ok(())
}

/// `POST /fhir/Observation` and `PUT /fhir/Observation/:uuid` (`id`)
/// (`FH7.292`), by the user `user`: OpenEMR's refusals, else the vital
/// sign written (`FH7.293`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn write(
    conn: &mut sqlx::PgConnection,
    user: &str,
    id: Option<&str>,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    if let Some(id) = id {
        match body.get("id") {
            None | Some(Value::Null) => {}
            Some(Value::String(same)) if same == id => {}
            Some(_) => {
                let text = "id in URL must match id in resource body";
                return Ok(outcome(StatusCode::BAD_REQUEST, "error", "invalid", text));
            }
        }
    }
    if let Err(refused) = checked(body, ("Observation", &MEMBERS, &LISTS)) {
        return Ok(refused);
    }
    if let Err(messages) = routed(&Value::Object(body.clone())) {
        return Ok(invalid(&messages));
    }
    match id {
        None => fhir_vitals_write::create(conn, user, body).await,
        Some(id) => fhir_vitals_write::update(conn, user, id, body).await,
    }
}

#[cfg(test)]
mod tests {
    use super::routed;
    use serde_json::json;

    fn body(category: &str, code: &str) -> serde_json::Value {
        json!({ "category": [{ "coding": [{ "code": category }] }], "code": { "coding": [{ "code": code }] } })
    }

    #[test]
    fn writes_go_to_the_first_store_of_their_category_and_code() {
        assert!(routed(&body("vital-signs", "8867-4")).is_ok());
        let refused = |category, code| {
            routed(&body(category, code))
                .err()
                .map(|m| m["code"].as_str().unwrap_or_default().to_owned())
        };
        assert!(
            refused("vital-signs", "2345-7")
                .is_some_and(|m| m.contains("observation form results"))
        );
        assert!(
            refused("social-history", "11341-5")
                .is_some_and(|m| m.contains("observation form results"))
        );
        assert!(refused("sdoh", "Z59.41").is_some_and(|m| m.contains("SDOH observations")));
        assert!(refused("nope", "1").is_some_and(|m| m.contains("is not a code OpenEMR stores under category \"nope\"")));
        let none = routed(&json!({ "code": { "coding": [{ "code": "1" }] } }));
        assert!(none.is_err_and(|m| m.get("category").is_some()));
    }
}
