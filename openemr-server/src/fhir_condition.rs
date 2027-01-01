//! The FHIR `Condition` resource (`fhir:FH7.36`–`FH7.42`), as OpenEMR's
//! `FhirConditionService` and its three services build it.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_conditions::{self, Kind};
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_encounter::{Asking, coding, given, instant, may_see};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, date_time, full_uuid, not_a_uuid, refused,
};
use crate::fhir_token::{Token, coded, tokens};

const PROFILE: &str = "http://hl7.org/fhir/us/core/StructureDefinition/us-core-condition";
const KINDS: [Kind; 3] = [Kind::Diagnosis, Kind::Problem, Kind::Concern];

/// The category's code and display.
const fn category(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Diagnosis => ("encounter-diagnosis", "Encounter Diagnosis"),
        Kind::Problem => ("problem-list-item", "Problem List Item"),
        Kind::Concern => ("health-concern", "Health Concern"),
    }
}

/// The US Core profiles a condition of `kind` claims.
fn profiles(kind: Kind) -> Vec<String> {
    let versions = |name: &str, versions: &[&str]| {
        versions
            .iter()
            .map(|v| match *v {
                "" => name.to_owned(),
                v => format!("{name}|{v}"),
            })
            .collect::<Vec<_>>()
    };
    if kind == Kind::Diagnosis {
        let name = format!("{PROFILE}-encounter-diagnosis");
        return versions(&name, &["", "6.1.0", "7.0.0", "8.0.0"]);
    }
    let mut all = versions(PROFILE, &["", "3.1.1"]);
    let name = format!("{PROFILE}-problems-health-concerns");
    all.extend(versions(&name, &["", "3.1.1", "6.1.0", "7.0.0", "8.0.0"]));
    all
}

/// The code system of an OpenEMR code type, for those with a FHIR one.
pub(crate) fn system(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "SNOMED-CT" | "SNOMED" | "SNOMED-PR" => "http://snomed.info/sct",
        "ICD10" => "http://hl7.org/fhir/sid/icd-10-cm",
        "ICD9" | "ICD9-CM" => "http://hl7.org/fhir/sid/icd-9-cm",
        "LOINC" => "http://loinc.org",
        "RXNORM" | "RXCUI" => "http://www.nlm.nih.gov/research/umls/rxnorm",
        "CPT4" | "CPT" => "http://www.ama-assn.org/go/cpt",
        "NDC" => "http://hl7.org/fhir/sid/ndc",
        "NCI-CONCEPT-ID" => "http://ncicb.nci.nih.gov/xml/owl/EVS/Thesaurus.owl",
        _ => return None,
    })
}

/// The title as text, with the codes of `TYPE:code;TYPE:code` (`FH7.40`).
fn code(record: &Map<String, Value>) -> Value {
    let codings: Vec<Value> = given(record, "diagnosis")
        .unwrap_or_default()
        .split(';')
        .filter_map(|one| {
            let (kind, code) = one.trim().split_once(':')?;
            let system = system(kind)?;
            (!code.is_empty()).then(|| json!({ "system": system, "code": code }))
        })
        .collect();
    let mut out = Map::new();
    if !codings.is_empty() {
        out.insert("coding".to_owned(), Value::Array(codings));
    }
    if let Some(title) = given(record, "title") {
        out.insert("text".to_owned(), json!(title));
    }
    Value::Object(out)
}

/// A status as a concept, its display the code's words capitalised.
fn status(system: &str, code: &str) -> Value {
    let display: Vec<String> = code
        .split('-')
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(letters).collect()
            })
        })
        .collect();
    let system = format!("http://terminology.hl7.org/CodeSystem/{system}");
    json!({ "coding": [coding(&system, code, Some(&display.join(" ")))] })
}

fn clinical(record: &Map<String, Value>) -> &'static str {
    let number = |key| given(record, key).and_then(|v| v.parse::<i64>().ok());
    if number("resolved") == Some(1) {
        "resolved"
    } else if given(record, "ended").is_some() {
        "inactive"
    } else if number("outcome") == Some(1) {
        "resolved"
    } else if number("occurrence").is_some_and(|n| n > 1) {
        "recurrence"
    } else {
        "active"
    }
}

fn concept(system: &str, code: &str, display: &str) -> Value {
    json!({ "coding": [coding(system, code, Some(display))], "text": display })
}

/// The categories: the kind's, and a health concern's subtype.
fn categories(kind: Kind, record: &Map<String, Value>) -> Vec<Value> {
    let system = if kind == Kind::Concern {
        "http://hl7.org/fhir/us/core/CodeSystem/condition-category"
    } else {
        "http://terminology.hl7.org/CodeSystem/condition-category"
    };
    let (code, display) = category(kind);
    let mut out = vec![concept(system, code, display)];
    if let (Some(subtype), Some(title)) = (given(record, "subtype"), given(record, "subtype_title"))
    {
        let observation = [
            "social-history",
            "vital-signs",
            "imaging",
            "laboratory",
            "procedure",
            "survey",
            "exam",
            "therapy",
            "activity",
        ];
        let system = if observation.contains(&subtype) {
            "http://terminology.hl7.org/CodeSystem/observation-category"
        } else {
            "http://hl7.org/fhir/us/core/CodeSystem/us-core-category"
        };
        out.push(concept(system, subtype, title));
    }
    out
}

/// The dates (`FH7.37`), `offset` the database session's.
fn dates(out: &mut Value, record: &Map<String, Value>, offset: &str) {
    let at = |key| given(record, key).map(|v| instant(v, offset));
    if let Some(updated) = at("last_update") {
        out["meta"]["lastUpdated"] = json!(updated);
    }
    if let Some(linked) = at("linked") {
        out["extension"] = json!([{
            "url": "http://hl7.org/fhir/StructureDefinition/condition-assertedDate",
            "valueDateTime": linked,
        }]);
    }
    if let Some(recorded) = at("linked").or_else(|| at("begdate")) {
        out["recordedDate"] = json!(recorded);
    }
    if let Some(onset) = at("begdate") {
        out["onsetDateTime"] = json!(onset);
    }
    if let Some(abated) = at("enddate") {
        out["abatementDateTime"] = json!(abated);
    }
}

/// The resource of a condition of `kind` (`FH7.37`).
fn resource(kind: Kind, record: &Map<String, Value>, offset: &str) -> Value {
    let verification = given(record, "verification").unwrap_or(if kind == Kind::Diagnosis {
        "confirmed"
    } else {
        "unconfirmed"
    });
    let mut out = json!({
        "resourceType": "Condition",
        "id": given(record, "uuid"),
        "meta": { "versionId": "1", "profile": profiles(kind) },
        "clinicalStatus": status("condition-clinical", clinical(record)),
        "verificationStatus": status("condition-ver-status", verification),
        "category": categories(kind, record),
        "code": code(record),
    });
    for (key, member, to) in [
        ("puuid", "subject", "Patient"),
        ("encounter_uuid", "encounter", "Encounter"),
        ("recorder_uuid", "recorder", "Practitioner"),
    ] {
        if let Some(id) = given(record, key) {
            out[member] = json!({ "reference": format!("{to}/{id}") });
        }
    }
    if let Some(note) = given(record, "comments") {
        out["note"] = json!([{ "text": note }]);
    }
    dates(&mut out, record, offset);
    out
}

/// A search: the sets each condition's uuid, patient and category must be
/// in, and the page.
#[derive(Debug, Default, PartialEq, Eq)]
struct Search {
    ids: Vec<Vec<Uuid>>,
    patients: Vec<Vec<Uuid>>,
    categories: Vec<Vec<String>>,
    limit: usize,
    offset: usize,
    narrowed: Narrowed,
}

/// What a condition must be, as it is sent (`FH7.349`): each must hold.
#[derive(Debug, Default, PartialEq, Eq)]
struct Narrowed {
    /// The member, and the values it must have one of.
    coded: Vec<(&'static str, Vec<Token>)>,
    encounters: Vec<Vec<Uuid>>,
    /// The onset's periods.
    onset: ByPatient,
}

impl Narrowed {
    /// Take the parameter `name`; false when it is none of these.
    fn take(&mut self, name: &str, value: &str, values: &[&str]) -> Result<bool, Refused> {
        match name {
            "code" => self.coded.push(("code", tokens(values))),
            "clinical-status" => self.coded.push(("clinicalStatus", tokens(values))),
            "verification-status" => self.coded.push(("verificationStatus", tokens(values))),
            "onset-date" => self.onset.changed.extend(date_time("onset-date", value)?),
            "encounter" => self.encounters.push(
                values
                    .iter()
                    .filter_map(|v| full_uuid(v.strip_prefix("Encounter/").unwrap_or(v)))
                    .collect(),
            ),
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn holds(&self, resource: &Value) -> bool {
        let encounter = resource["encounter"]["reference"]
            .as_str()
            .and_then(|r| full_uuid(r.strip_prefix("Encounter/")?));
        self.coded
            .iter()
            .all(|(member, asked)| coded(&resource[*member], asked))
            && self
                .encounters
                .iter()
                .all(|asked| encounter.is_some_and(|e| asked.contains(&e)))
    }
}

/// Whether a condition of `kind`, with `subtype`, is of one of the `wanted`
/// categories (`FH7.38`, `FH7.41`).
fn wanted(wanted: &[String], kind: Kind, subtype: Option<&str>) -> bool {
    let named = |code: &str| wanted.iter().any(|w| w == code);
    if kind == Kind::Concern {
        let subtypes: Vec<&String> = wanted
            .iter()
            .filter(|w| KINDS.iter().all(|k| category(*k).0 != w.as_str()))
            .collect();
        if !subtypes.is_empty() {
            return subtypes.iter().any(|w| Some(w.as_str()) == subtype);
        }
    }
    named(category(kind).0)
}

/// Whether the caller's scopes, limited to the categories `only`, reach a
/// condition of `kind` with `subtype` (`FH7.43`): any one category is
/// enough.
fn allowed(only: Option<&[String]>, kind: Kind, subtype: Option<&str>) -> bool {
    only.is_none_or(|only| {
        only.iter().any(|category| {
            let code = category.rsplit('|').next().unwrap_or(category);
            wanted(&[code.to_owned()], kind, subtype)
        })
    })
}

/// The search of the parameters `pairs` (`FH7.38`, `FH7.42`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let mut search = Search::default();
    let mut nothing = false;
    for (key, value) in pairs {
        let (name, modifier) = match key.split_once(':') {
            Some((name, modifier)) => (name, Some(modifier)),
            None => (key.as_str(), None),
        };
        if ["_lastUpdated", "_sort", "_revinclude"].contains(&name) {
            return Err(Refused::NotBuilt);
        }
        let values: Vec<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
        if values.is_empty() {
            continue;
        }
        let narrows = search.narrowed.take(name, value, &values)?;
        if modifier.is_some() && (narrows || ["_id", "patient", "category"].contains(&name)) {
            return Err(Refused::NotBuilt);
        }
        if narrows {
            continue;
        }
        match name {
            "_count" => search.limit = value.parse().unwrap_or(0),
            "_offset" => search.offset = value.parse().unwrap_or(0),
            "_id" => search
                .ids
                .push(values.iter().filter_map(|v| full_uuid(v)).collect()),
            "patient" => search.patients.push(
                values
                    .iter()
                    .filter_map(|v| full_uuid(v.strip_prefix("Patient/").unwrap_or(v)))
                    .collect(),
            ),
            "category" => search.categories.push(
                values
                    .iter()
                    .map(|v| v.rsplit('|').next().unwrap_or(v).to_owned())
                    .collect(),
            ),
            _ => nothing = true,
        }
    }
    if nothing {
        search.ids.push(Vec::new());
    }
    Ok(search)
}

/// The conditions of `search` that `asking` may see (`FH7.39`).
async fn visible(
    conn: &mut PgConnection,
    mut search: Search,
    asking: Asking<'_>,
    only: Option<&[String]>,
) -> Result<Vec<(Kind, Map<String, Value>)>, openemr_db::Error> {
    for table in [
        Table::Lists,
        Table::PatientData,
        Table::Users,
        Table::FormEncounter,
        Table::IssueEncounter,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if let Asking::Patient(patient) = asking {
        search.patients.push(vec![patient]);
    }
    let mut found = Vec::new();
    for kind in KINDS {
        for row in fhir_conditions::of_kind(conn, kind, &search.ids, &search.patients).await? {
            let subtype = given(&row, "subtype");
            if !search.categories.iter().all(|c| wanted(c, kind, subtype))
                || !allowed(only, kind, subtype)
            {
                continue;
            }
            if let Asking::Staff(username) = asking
                && !may_see(conn, username, &row).await?
            {
                continue;
            }
            found.push((kind, row));
        }
    }
    Ok(found)
}

/// `GET /fhir/Condition/:uuid` (`FH7.38`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn one(
    conn: &mut PgConnection,
    id: &str,
    asking: Asking<'_>,
    only: Option<&[String]>,
) -> Result<Response, openemr_db::Error> {
    let Some(uuid) = full_uuid(id) else {
        return Ok(not_a_uuid());
    };
    let by_id = Search {
        ids: vec![vec![uuid]],
        ..Search::default()
    };
    let rows = visible(conn, by_id, asking, only).await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(rows.first().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |(kind, record)| Json(resource(*kind, record, &offset)).into_response(),
    ))
}

/// The medical problem `uuid` as a problem list item, as
/// `FhirServiceBase::update` answers a change (`FH7.223`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn written(
    conn: &mut PgConnection,
    uuid: Uuid,
) -> Result<Response, openemr_db::Error> {
    records::fill_missing_uuids(conn, Table::Lists).await?;
    let row = fhir_conditions::medical_problem(conn, uuid).await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    Ok(row.map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |record| Json(resource(Kind::Problem, &record, &offset)).into_response(),
    ))
}

/// `GET /fhir/Condition` (`FH7.38`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn list(
    conn: &mut PgConnection,
    site: &str,
    query: Option<&str>,
    asking: Asking<'_>,
    only: Option<&[String]>,
) -> Result<Response, openemr_db::Error> {
    let pairs: Vec<(String, String)> = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    // Every kind on `lists.modifydate`, as OpenEMR's services name it (`FH7.313`).
    let (stamps, rest): (Vec<_>, Vec<_>) =
        pairs.into_iter().partition(|(k, _)| k == "_lastUpdated");
    let (changed, mut search) = match (by_patient_changed(&stamps), search(&rest)) {
        (Ok(changed), Ok(search)) => (changed, search),
        (Err(why), _) | (_, Err(why)) => return Ok(refused(&why)),
    };
    let (limit, skip) = (search.limit, search.offset);
    let narrowed = std::mem::take(&mut search.narrowed);
    let rows = visible(conn, search, asking, only).await?;
    let rows = changed
        .changed_by(conn, rows, |(_, record)| {
            record.get("modifydate").and_then(serde_json::Value::as_str)
        })
        .await?;
    let rows = narrowed
        .onset
        .changed_by(conn, rows, |(_, record)| {
            record.get("begdate").and_then(serde_json::Value::as_str)
        })
        .await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let found = rows
        .iter()
        .map(|(kind, record)| resource(*kind, record, &offset))
        .filter(|resource| narrowed.holds(resource));
    let resources = if limit > 0 {
        found.skip(skip).take(limit).collect()
    } else {
        found.collect()
    };
    bundle(conn, site, "Condition", resources).await
}

#[cfg(test)]
mod tests {
    use super::{Kind, Refused, clinical, code, search, wanted};
    use serde_json::json;

    #[test]
    fn a_code_of_an_unknown_system_is_left_to_the_title() {
        let record = json!({"title": "T", "diagnosis": "ICD10:E11.9;LOCAL:1;SNOMED-CT:2;bad"});
        let out = code(record.as_object().expect("object"));
        assert_eq!(out["text"], "T");
        assert_eq!(out["coding"].as_array().map(Vec::len), Some(2));
        assert_eq!(out["coding"][0]["code"], "E11.9");
    }

    #[test]
    fn a_resolved_link_outweighs_an_end_date() {
        for (record, expected) in [
            (json!({"resolved": "1", "ended": "1"}), "resolved"),
            (json!({"ended": "1", "outcome": "1"}), "inactive"),
            (json!({"occurrence": "2"}), "recurrence"),
            (json!({"occurrence": "1"}), "active"),
        ] {
            assert_eq!(clinical(record.as_object().expect("object")), expected);
        }
    }

    #[test]
    fn a_category_selects_its_kind_or_subtype() {
        let of = |codes: &[&str]| codes.iter().map(|c| (*c).to_owned()).collect::<Vec<_>>();
        assert!(wanted(&of(&["health-concern"]), Kind::Concern, None));
        assert!(wanted(&of(&["sdoh"]), Kind::Concern, Some("sdoh")));
        assert!(!wanted(
            &of(&["health-concern", "sdoh"]),
            Kind::Concern,
            None
        ));
        assert!(!wanted(&of(&["bogus"]), Kind::Problem, None));
        assert_eq!(
            search(&[("code:text".to_owned(), "x".to_owned())]),
            Err(Refused::NotBuilt)
        );
    }
}
