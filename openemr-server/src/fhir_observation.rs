//! The FHIR `Observation` resource for vital signs (`fhir:FH7.59`–`FH7.64`),
//! as OpenEMR's `FhirObservationVitalsService` builds it from the vitals the
//! standard API also answers.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::fhir_files;
use openemr_db::fhir_preferences::{self, Kind};
use openemr_db::fhir_vitals::{self, Source};
use openemr_db::records::{self, Table};
use openemr_db::vitals::{self, By};
use openemr_db::{fhir_history, fhir_labs, fhir_observation_forms, fhir_social};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use openemr_db::login::global;

use crate::fhir_encounter::{Asking, given, instant, may_see};
use crate::fhir_search::{
    ByPatient, Refused, bundle, by_patient_changed, dates, full_uuid, not_a_uuid, on, refused,
};

mod average;
mod directive;
mod form;
mod lab;
mod preference;
mod resource;
mod smoking;
mod social;

use resource::{CODES, resource};

/// The code searched for as the observation that carries it.
fn base_code(code: &str) -> &str {
    match code {
        "8480-6" | "8462-4" => "85354-9",
        "3151-8" | "3150-0" => "59408-5",
        other => other,
    }
}

/// The categories built.
const BUILT: [&str; 11] = [
    "vital-signs",
    "laboratory",
    "social-history",
    "exam",
    "imaging",
    "procedure",
    "therapy",
    "treatment-intervention-preference",
    "care-experience-preference",
    "survey",
    "observation-adi-documentation",
];

/// A search: by id and patient, the categories and codes wanted, and the
/// days.
#[derive(Debug, Default, PartialEq, Eq)]
struct Search {
    by: ByPatient,
    categories: Vec<Vec<String>>,
    codes: Vec<Vec<String>>,
    /// The first `code`'s whole value after its last `|`, by which OpenEMR
    /// chooses the services to ask when no category is named (`FH7.329`).
    routed: Option<String>,
    /// An empty `code` or `category`, which OpenEMR finds nothing for.
    nothing: bool,
    days: Vec<Vec<(openemr_db::patients::Born, String, String)>>,
}

/// The values of one parameter, any system before a `|` dropped.
fn tokens(value: &str) -> Vec<&str> {
    value
        .split(',')
        .filter(|v| !v.is_empty())
        .map(|v| v.rsplit('|').next().unwrap_or(v))
        .collect()
}

/// The search of the parameters `pairs` (`FH7.61`, `FH7.64`, `FH7.329`).
fn search(pairs: &[(String, String)]) -> Result<Search, Refused> {
    let (mut categories, mut codes, mut routed) = (Vec::new(), Vec::new(), None);
    let mut nothing = false;
    let (mut days, mut rest) = (Vec::new(), Vec::new());
    for (key, value) in pairs {
        let values = tokens(value);
        let owned = || values.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        match key.as_str() {
            "category" if !values.is_empty() => {
                if values.iter().any(|v| !BUILT.contains(v)) {
                    return Err(Refused::NotBuilt);
                }
                categories.push(owned());
            }
            "code" if !values.is_empty() => {
                routed.get_or_insert_with(|| crate::fhir_report::routed_by(value));
                codes.push(owned());
            }
            "date" if !values.is_empty() => days.push(dates("date", &values)?),
            "category:not" | "code:not" | "date:missing" => return Err(Refused::NotBuilt),
            "category" | "code" => nothing = true,
            "date" => {}
            _ => rest.push((key.clone(), value.clone())),
        }
    }
    let by = by_patient_changed(&rest)?;
    Ok(Search {
        by,
        categories,
        codes,
        routed,
        nothing,
        days,
    })
}

/// Whether OpenEMR asks the service of a kind whose codes `supports`: with a
/// category named, every service is asked (each passing over what is not its
/// category); without, only those that support the first code's whole value,
/// the laboratory and form services supporting any (`FH7.329`).
fn asks(search: &Search, supports: impl Fn(&str) -> bool) -> bool {
    !search.categories.is_empty() || search.routed.as_deref().is_none_or(supports)
}

/// Any code, as the laboratory and form services support it.
const fn any(_: &str) -> bool {
    true
}

/// Whether the search and scopes limited to `only` take in `category`.
fn takes(search: &Search, only: Option<&[String]>, category: &str) -> bool {
    let named = search
        .categories
        .iter()
        .all(|set| set.iter().any(|c| c == category));
    let reached = only.is_none_or(|only| only.iter().any(|c| tokens(c) == [category]));
    named && reached
}

/// The forms to read: the observation's, each named patient's, or all.
async fn forms(
    conn: &mut PgConnection,
    search: &Search,
) -> Result<Vec<Map<String, Value>>, openemr_db::Error> {
    let metric = matches!(
        global(conn, "units_of_measurement", "1").await?.as_str(),
        "2" | "4"
    );
    let mut rows = Vec::new();
    if let Some(ids) = search.by.ids.first() {
        for id in ids {
            if let Some((form, _)) = fhir_vitals::observation(conn, Source::Vitals, *id).await? {
                rows.extend(vitals::rows(conn, By::Uuid(form)).await?);
            }
        }
    } else if let Some(patients) = search.by.patients.last() {
        for patient in patients {
            rows.extend(vitals::rows(conn, By::Patient(*patient)).await?);
        }
    } else {
        rows = vitals::rows(conn, By::All).await?;
    }
    Ok(vitals::records(rows, metric))
}

/// Whether the record, of a vitals form or a result, is one the search wants
/// by patient and day, and by when it last changed, its `changed` column
/// being the one OpenEMR's service for it names (`FH7.313`).
fn wanted(search: &Search, record: &Map<String, Value>, (date, changed): (&str, &str)) -> bool {
    let patient = given(record, "puuid").and_then(full_uuid);
    let theirs = |set: &Vec<Uuid>| patient.is_some_and(|p| set.contains(&p));
    let day = given(record, date).and_then(|d| d.get(..10));
    search.by.patients.iter().all(theirs)
        && search
            .days
            .iter()
            .all(|periods| day.is_some_and(|day| on(day, periods)))
        && (changed.is_empty() || search.by.changed_at(given(record, changed)))
}

/// Whether `asking` may see a vitals form's encounter (`FH7.62`).
async fn permitted(
    conn: &mut PgConnection,
    record: &Map<String, Value>,
    asking: Asking<'_>,
) -> Result<bool, openemr_db::Error> {
    let Asking::Staff(username) = asking else {
        return Ok(true);
    };
    let Some(encounter) = given(record, "euuid").and_then(full_uuid) else {
        return Ok(true);
    };
    let mut marked = Map::new();
    if let Some(sensitivity) = fhir_vitals::sensitivity(conn, encounter).await? {
        marked.insert("sensitivity".to_owned(), Value::String(sensitivity));
    }
    may_see(conn, username, &marked).await
}

/// The vital sign observations of `search` that `asking` may see.
async fn vital_signs(
    conn: &mut PgConnection,
    search: &Search,
    asking: Asking<'_>,
    offset: &str,
) -> Result<Vec<Value>, openemr_db::Error> {
    let mut out = Vec::new();
    for record in forms(conn, search).await? {
        let Some(form) = given(&record, "uuid").and_then(full_uuid) else {
            continue;
        };
        if !wanted(search, &record, ("date", "last_updated"))
            || !permitted(conn, &record, asking).await?
        {
            continue;
        }
        let ids = fhir_vitals::observation_ids(conn, Source::Vitals, form, &CODES).await?;
        for (code, id) in CODES.iter().zip(&ids) {
            let named = search
                .codes
                .iter()
                .all(|set| set.iter().any(|c| base_code(c) == *code));
            if named && search.by.ids.iter().all(|set| set.contains(id)) {
                out.push(resource(code, *id, &ids, &record, &|time| {
                    instant(time, offset)
                }));
            }
        }
    }
    Ok(out)
}

/// The average blood pressures of `search`, the latest begun first
/// (`FH7.155`).
async fn averaged(
    conn: &mut PgConnection,
    search: &Search,
    asking: Asking<'_>,
    offset: &str,
) -> Result<Vec<Value>, openemr_db::Error> {
    if !coded(search, average::CODE) {
        return Ok(Vec::new());
    }
    let named = (&search.by.patients[..], &search.by.ids[..]);
    let mut made = average::made(conn, named, asking, offset).await?;
    // An average changed with its latest reading, its `meta.lastUpdated`.
    made.retain(|(began, resource)| {
        let day = began.get(..10);
        let changed = resource
            .pointer("/meta/lastUpdated")
            .and_then(Value::as_str);
        search
            .days
            .iter()
            .all(|periods| day.is_some_and(|day| on(day, periods)))
            && search.by.changed_at(changed)
    });
    made.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(made.into_iter().map(|(_, resource)| resource).collect())
}

/// The laboratory observations of `search` that `asking` may see (`FH7.65`).
async fn laboratory(
    conn: &mut PgConnection,
    search: &Search,
    asking: Asking<'_>,
    offset: &str,
) -> Result<Vec<Value>, openemr_db::Error> {
    let rows = fhir_labs::search(conn, &search.by.ids, &search.by.patients).await?;
    let mut out = Vec::new();
    for record in rows {
        let code = given(&record, "result_code");
        let named = search
            .codes
            .iter()
            .all(|set| set.iter().any(|c| Some(c.as_str()) == code));
        if !named || !wanted(search, &record, ("report_date", "report_date")) {
            continue;
        }
        if let Asking::Staff(username) = asking
            && !may_see(conn, username, &record).await?
        {
            continue;
        }
        out.push(lab::resource(conn, &record, offset).await?);
    }
    Ok(out)
}

/// The histories to read: the observation's, or those of the patients named.
async fn histories(
    conn: &mut PgConnection,
    search: &Search,
) -> Result<Vec<Map<String, Value>>, openemr_db::Error> {
    let Some(ids) = search.by.ids.first() else {
        return fhir_history::tobacco(conn, None, &search.by.patients).await;
    };
    let mut rows = Vec::new();
    for id in ids {
        if let Some((history, _)) = fhir_vitals::observation(conn, Source::History, *id).await? {
            rows.extend(fhir_history::tobacco(conn, Some(history), &search.by.patients).await?);
        }
    }
    Ok(rows)
}

/// The smoking observations of `search` (`FH7.69`).
async fn smoked(
    conn: &mut PgConnection,
    search: &Search,
    offset: &str,
) -> Result<Vec<Value>, openemr_db::Error> {
    let mut out = Vec::new();
    for record in histories(conn, search).await? {
        let Some(history) = given(&record, "uuid").and_then(full_uuid) else {
            continue;
        };
        if !wanted(search, &record, ("date", "date")) {
            continue;
        }
        let ids =
            fhir_vitals::observation_ids(conn, Source::History, history, &smoking::CODES).await?;
        for (code, id) in smoking::CODES.iter().zip(&ids) {
            let named = search.codes.iter().all(|set| set.iter().any(|c| c == code));
            if named && search.by.ids.iter().all(|set| set.contains(id)) {
                out.extend(smoking::resource(&record, code, &id.to_string(), offset));
            }
        }
    }
    Ok(out)
}

/// The observation form entries of `search` that may be seen (`FH7.142`).
async fn entered(
    conn: &mut PgConnection,
    search: &Search,
    (asking, only): (Asking<'_>, Option<&[String]>),
    offset: &str,
) -> Result<Vec<Value>, openemr_db::Error> {
    let rows = fhir_observation_forms::search(conn, &search.by.ids, &search.by.patients).await?;
    let mut out = Vec::new();
    for record in rows {
        let stored = given(&record, "code").unwrap_or_default();
        let code = stored.rsplit(':').next().unwrap_or(stored);
        let named = search.codes.iter().all(|set| set.iter().any(|c| c == code));
        if !named
            || !takes(search, only, form::category(&record))
            || !wanted(search, &record, ("date", "date"))
        {
            continue;
        }
        if let Asking::Staff(username) = asking
            && !may_see(conn, username, &record).await?
        {
            continue;
        }
        out.push(form::resource(conn, &record, offset).await?);
    }
    Ok(out)
}

/// The stated preferences of `search` (`FH7.145`).
async fn preferred(
    conn: &mut PgConnection,
    search: &Search,
    only: Option<&[String]>,
    offset: &str,
) -> Result<Vec<Value>, openemr_db::Error> {
    let mut out = Vec::new();
    for kind in [Kind::Treatment, Kind::CareExperience] {
        if !takes(search, only, preference::category(kind)) {
            continue;
        }
        let (ids, patients) = (&search.by.ids, &search.by.patients);
        for record in fhir_preferences::search(conn, kind, ids, patients).await? {
            let code = given(&record, "code").unwrap_or_default();
            let named = search.codes.iter().all(|set| set.iter().any(|c| c == code));
            if named && wanted(search, &record, ("date", "date")) {
                out.push(preference::resource(kind, &record, offset));
            }
        }
    }
    Ok(out)
}

/// Whether the search's codes take in `code`.
fn coded(search: &Search, code: &str) -> bool {
    search.codes.iter().all(|set| set.iter().any(|c| c == code))
}

/// The records of `source` whose observations `ids` first names, as one more
/// set to be in; none when no id is named. A record whose observations have
/// no id yet cannot be asked for by one.
async fn sources(
    conn: &mut PgConnection,
    source: Source,
    ids: &[Vec<Uuid>],
) -> Result<Vec<Vec<Uuid>>, openemr_db::Error> {
    let Some(ids) = ids.first() else {
        return Ok(Vec::new());
    };
    let mut records = Vec::new();
    for id in ids {
        if let Some((record, _)) = fhir_vitals::observation(conn, source, *id).await? {
            records.push(record);
        }
    }
    Ok(vec![records])
}

/// The occupations of `search` (`FH7.148`).
async fn worked(
    conn: &mut PgConnection,
    search: &Search,
    offset: &str,
) -> Result<Vec<Value>, openemr_db::Error> {
    if !coded(search, social::OCCUPATION) {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for record in fhir_social::occupations(conn, &search.by.ids, &search.by.patients).await? {
        let id = given(&record, "uuid").and_then(full_uuid);
        let named = id.is_some_and(|id| search.by.ids.iter().all(|set| set.contains(&id)));
        if named && wanted(search, &record, ("date", "last_update")) {
            out.push(social::occupation(&record, offset));
        }
    }
    Ok(out)
}

/// The pregnancy observations of `search` that `asking` may see (`FH7.151`).
async fn screened(
    conn: &mut PgConnection,
    search: &Search,
    asking: Asking<'_>,
    offset: &str,
) -> Result<Vec<Value>, openemr_db::Error> {
    let mut out = Vec::new();
    let histories = sources(conn, Source::Screening, &search.by.ids).await?;
    for record in fhir_social::pregnancies(conn, &histories, &search.by.patients).await? {
        let Some(history) = given(&record, "uuid").and_then(full_uuid) else {
            continue;
        };
        if !wanted(search, &record, ("date", "last_update")) {
            continue;
        }
        if let Asking::Staff(username) = asking
            && !may_see(conn, username, &record).await?
        {
            continue;
        }
        let codes = social::PREGNANCY;
        let ids = fhir_vitals::observation_ids(conn, Source::Screening, history, &codes).await?;
        for (code, id) in codes.iter().zip(&ids) {
            if coded(search, code) && search.by.ids.iter().all(|set| set.contains(id)) {
                out.extend(social::pregnancy(&record, (code, &id.to_string()), offset));
            }
        }
    }
    Ok(out)
}

/// The advance directives on file of `search` that `asking` may see
/// (`FH7.153`).
async fn directed(
    conn: &mut PgConnection,
    search: &Search,
    asking: Asking<'_>,
    offset: &str,
) -> Result<Vec<Value>, openemr_db::Error> {
    let mut out = Vec::new();
    for record in fhir_files::search(conn, &search.by.ids, &search.by.patients).await? {
        if !directive::code(&record).is_some_and(|code| coded(search, code))
            // **As OpenEMR does**, a directive is found whenever it changed
            // (`FH7.317`).
            || !wanted(search, &record, ("effective", ""))
        {
            continue;
        }
        if let Asking::Staff(username) = asking
            && !may_see(conn, username, &record).await?
        {
            continue;
        }
        out.extend(directive::resource(&record, offset));
    }
    Ok(out)
}

/// The sexual orientations of `search` (`FH7.148`).
async fn oriented(
    conn: &mut PgConnection,
    search: &Search,
    offset: &str,
) -> Result<Vec<Value>, openemr_db::Error> {
    if !coded(search, social::ORIENTATION) {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    // The record is the patient.
    let mut patients = sources(conn, Source::Patient, &search.by.ids).await?;
    patients.extend_from_slice(&search.by.patients);
    for record in fhir_social::orientations(conn, &patients).await? {
        let Some(patient) = given(&record, "uuid").and_then(full_uuid) else {
            continue;
        };
        if !wanted(search, &record, ("date", "last_update")) {
            continue;
        }
        let codes = [social::ORIENTATION];
        let ids = fhir_vitals::observation_ids(conn, Source::Patient, patient, &codes).await?;
        for id in ids {
            if search.by.ids.iter().all(|set| set.contains(&id)) {
                out.push(social::orientation(&record, &id.to_string(), offset));
            }
        }
    }
    Ok(out)
}

/// The resources of `search` that `asking` may see, one page of them.
async fn found(
    conn: &mut PgConnection,
    mut search: Search,
    asking: Asking<'_>,
    only: Option<&[String]>,
) -> Result<Vec<Value>, openemr_db::Error> {
    for table in [
        Table::FormVitals,
        Table::PatientData,
        Table::Users,
        Table::FormEncounter,
        Table::ProcedureOrders,
        Table::ProcedureReports,
        Table::ProcedureResults,
        Table::HistoryData,
        Table::FormObservation,
        Table::TreatmentPreferences,
        Table::CarePreferences,
        Table::Employers,
        Table::ScreeningHistories,
        Table::Documents,
    ] {
        records::fill_missing_uuids(conn, table).await?;
    }
    if search.nothing {
        return Ok(Vec::new());
    }
    if let Asking::Patient(patient) = asking {
        search.by.patients.push(vec![patient]);
    }
    search.by.localize(conn).await?;
    let (offset, _) = openemr_db::patients::offset(conn).await?;
    let mut out = Vec::new();
    let social = takes(&search, only, "social-history");
    if social && asks(&search, |c| smoking::CODES.contains(&c)) {
        out = smoked(conn, &search, &offset).await?;
    }
    if takes(&search, only, "vital-signs")
        && asks(&search, |c| {
            CODES.contains(&base_code(c)) || c == average::CODE
        })
    {
        out.extend(vital_signs(conn, &search, asking, &offset).await?);
        out.extend(averaged(conn, &search, asking, &offset).await?);
    }
    if takes(&search, only, "laboratory") && asks(&search, any) {
        out.extend(laboratory(conn, &search, asking, &offset).await?);
    }
    if asks(&search, any) {
        out.extend(entered(conn, &search, (asking, only), &offset).await?);
    }
    if social && asks(&search, |c| social::PREGNANCY.contains(&c)) {
        out.extend(screened(conn, &search, asking, &offset).await?);
    }
    if social && asks(&search, |c| c == social::ORIENTATION) {
        out.extend(oriented(conn, &search, &offset).await?);
    }
    if social && asks(&search, |c| c == social::OCCUPATION) {
        out.extend(worked(conn, &search, &offset).await?);
    }
    if takes(&search, only, directive::CATEGORY) && asks(&search, directive::known) {
        out.extend(directed(conn, &search, asking, &offset).await?);
    }
    if asks(&search, preference::known) {
        out.extend(preferred(conn, &search, only, &offset).await?);
    }
    Ok(search.by.page(out))
}

/// `GET /fhir/Observation/:uuid` (`FH7.61`).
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
        by: ByPatient::one(uuid),
        ..Search::default()
    };
    let mut resources = found(conn, by_id, asking, only).await?;
    Ok(resources.pop().map_or_else(
        || (StatusCode::NOT_FOUND, Json(json!([]))).into_response(),
        |resource| Json(resource).into_response(),
    ))
}

/// `GET /fhir/Observation` (`FH7.61`).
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
    let search = match search(&pairs) {
        Ok(search) => search,
        Err(why) => return Ok(refused(&why)),
    };
    let resources = found(conn, search, asking, only).await?;
    bundle(conn, site, "Observation", resources).await
}

#[cfg(test)]
mod tests {
    use super::{Refused, any, asks, search, takes};

    fn pairs(query: &str) -> Vec<(String, String)> {
        form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect()
    }

    #[test]
    fn a_search_must_name_what_is_built() {
        for query in ["category=sdoh", "category=vital-signs,disability-status"] {
            assert_eq!(search(&pairs(query)), Err(Refused::NotBuilt), "{query}");
        }
        for query in [
            "category=laboratory&code=2345-7",
            "category=social-history",
            "category=survey",
            "category=observation-adi-documentation",
            "patient=9a0e0000-0000-4000-8000-0000000000ba",
            "code=8480-6",
            "code=96607-7",
            "",
            "code=2345-7",
        ] {
            assert!(search(&pairs(query)).is_ok(), "{query}");
        }
    }

    #[test]
    fn a_code_without_a_category_asks_the_services_supporting_it_whole() {
        let vital = |c: &str| c == "8310-5";
        let one = search(&pairs("code=http://loinc.org|8310-5")).expect("search");
        assert!(asks(&one, vital));
        let two = search(&pairs("code=8310-5,2345-7")).expect("search");
        assert!(!asks(&two, vital));
        assert!(asks(&two, any));
        let named = search(&pairs("category=vital-signs&code=8310-5,2345-7")).expect("search");
        assert!(asks(&named, vital));
        assert!(asks(&search(&pairs("")).expect("search"), vital));
    }

    #[test]
    fn a_scope_for_other_categories_reaches_nothing_else() {
        let of = |c: &str| vec![format!("http://x/CodeSystem/observation-category|{c}")];
        let both = search(&pairs("category=laboratory,vital-signs")).expect("search");
        assert!(takes(&both, None, "vital-signs"));
        assert!(takes(&both, Some(&of("laboratory")), "laboratory"));
        assert!(!takes(&both, Some(&of("laboratory")), "vital-signs"));
        assert!(!takes(&both, Some(&[]), "laboratory"));
    }
}
