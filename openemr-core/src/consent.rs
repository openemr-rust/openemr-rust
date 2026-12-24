//! The consent page's choices and what a user's answer grants
//! (`AC4.107`, `AC4.110`): OpenEMR 8.6.0's `ScopePermissionParser` and
//! `ScopeConsentResolver`, checked against them by
//! `tests/consent_parity.rs`.

use std::collections::BTreeMap;

use crate::scope::{Groups, Scope};

/// The actions in the order OpenEMR writes them in a granted scope.
const ACTION_ORDER: [char; 5] = ['c', 'r', 'u', 'd', 's'];

/// Labels of the categories OpenEMR knows (`RESTRICTION_LABELS`).
const RESTRICTION_LABELS: [(&str, &str); 10] = [
    (
        "http://hl7.org/fhir/us/core/CodeSystem/condition-category|health-concern",
        "Health Concerns",
    ),
    (
        "http://terminology.hl7.org/CodeSystem/condition-category|encounter-diagnosis",
        "Encounter Diagnoses",
    ),
    (
        "http://terminology.hl7.org/CodeSystem/condition-category|problem-list-item",
        "Problem List Items",
    ),
    (
        "http://terminology.hl7.org/CodeSystem/observation-category|clinical-test",
        "Clinical Test",
    ),
    (
        "http://terminology.hl7.org/CodeSystem/observation-category|laboratory",
        "Laboratory",
    ),
    (
        "http://terminology.hl7.org/CodeSystem/observation-category|social-history",
        "Social History",
    ),
    (
        "http://hl7.org/fhir/us/core/CodeSystem/us-core-category|sdoh",
        "Social Determinants of Health (SDOH)",
    ),
    (
        "http://terminology.hl7.org/CodeSystem/observation-category|survey",
        "Survey",
    ),
    (
        "http://terminology.hl7.org/CodeSystem/observation-category|vital-signs",
        "Vital Signs",
    ),
    (
        "http://hl7.org/fhir/us/core/CodeSystem/us-core-documentreference-category|clinical-note",
        "Clinical Notes",
    ),
];

/// The categories offered for an unrestricted request of these resources
/// (`ONC_REQUIRED_RESTRICTIONS`), in OpenEMR's order.
fn required_restrictions(resource: &str) -> &'static [&'static str] {
    match resource {
        "Condition" => &[
            "http://terminology.hl7.org/CodeSystem/condition-category|encounter-diagnosis",
            "http://terminology.hl7.org/CodeSystem/condition-category|problem-list-item",
            "http://hl7.org/fhir/us/core/CodeSystem/condition-category|health-concern",
        ],
        "Observation" => &[
            "http://terminology.hl7.org/CodeSystem/observation-category|clinical-test",
            "http://terminology.hl7.org/CodeSystem/observation-category|laboratory",
            "http://terminology.hl7.org/CodeSystem/observation-category|social-history",
            "http://hl7.org/fhir/us/core/CodeSystem/us-core-category|sdoh",
            "http://terminology.hl7.org/CodeSystem/observation-category|survey",
            "http://terminology.hl7.org/CodeSystem/observation-category|vital-signs",
        ],
        _ => &[],
    }
}

/// A category's label, or the category itself.
#[must_use]
pub fn restriction_label(value: &str) -> &str {
    RESTRICTION_LABELS
        .iter()
        .find(|(k, _)| *k == value)
        .map_or(value, |(_, label)| label)
}

/// The label of an action (`ACTION_LABELS`).
#[must_use]
pub fn action_label(action: char) -> &'static str {
    match action {
        'c' => "Create",
        'r' => "Read/View",
        'u' => "Update/Modify",
        'd' => "Delete",
        's' => "Search",
        _ => "",
    }
}

/// What a resource's records are, in English (to translate), and the
/// sentence a `user` or `system` context adds
/// (`ServerScopeListEntity::lookupDescriptionForResourceScope`).
#[must_use]
#[allow(
    clippy::match_same_arms,
    reason = "one arm per resource, as OpenEMR's table"
)]
pub fn resource_description(resource: &str, context: &str) -> (&'static str, Option<&'static str>) {
    let base = match resource {
        "AllergyIntolerance" => "allergies/adverse reactions",
        "Appointment" => "appointments",
        "Observation" => "observations including laboratory,vitals, and social history records",
        "CarePlan" => "care plan information including treatment information and notes",
        "CareTeam" => {
            "care team information including practitioners, organizations, persons, and related individuals"
        }
        "Condition" => "conditions including health concerns, problems, and encounter diagnoses",
        "Device" => "implantable medical device records",
        "DiagnosticReport" => {
            "diagnostic reports including laboratory,cardiology,radiology, and pathology reports"
        }
        "DocumentReference" => "clinical and non-clinical documents",
        "Encounter" => "encounter information",
        "Goal" => "intended objective(s) for a patient, group, or organizational care",
        "Immunization" => "immunization history",
        "MedicationRequest" => {
            "planned and prescribed medication history including self-reported medications"
        }
        "Medication" => "drug information related to planned and prescribed medication history",
        "Organization" => "companies, facilities, insurances, and other organizations",
        "Patient" => {
            "patient basic demographics including names,communication preferences,race,ethnicity,birth sex,previous names and other administrative information"
        }
        "Practitioner" => {
            "practitioner role for a practitioner (including speciality, location, contact information)"
        }
        "PractitionerRole" => {
            "practitioner role for a practitioner (including speciality, location, contact information)"
        }
        "Procedure" => "procedures",
        "Location" => "locations associated with a patient, provider, or organization",
        "Provenance" => {
            "provenance information (including person(s) responsible for the information, author organizations, and transmitter organizations)"
        }
        "ValueSet" => "value set records",
        "allergy" => "allergies/adverse reactions",
        "appointment" => "appointments",
        "background_service" => {
            "background service entries (list, inspect, and execute scheduled jobs)"
        }
        "dental_issue" => "dental issues",
        "document" => "clinical and non-clinical documents",
        "drug" => "drug information related to planned and prescribed medication history",
        "employer" => "employer information",
        "encounter" => "encounter information",
        "facility" => "companies, facilities, insurances, and other organizations",
        "immunization" => "immunization history",
        "insurance" => {
            "insurance information including coverage, policy, and subscriber information"
        }
        "insurance_company" => {
            "insurance company information including name, contact information, and address"
        }
        "insurance_type" => {
            "insurance type information including name, contact information, and address"
        }
        "list" => "lists including problem lists, medication lists, and allergy lists",
        "medical_problem" => {
            "medical problems including health concerns, problems, and encounter diagnoses"
        }
        "medication" => "drug information related to planned and prescribed medication history",
        "message" => {
            "messages including patient messages, clinical messages, and administrative messages"
        }
        "patient" => {
            "patient basic demographics including names,communication preferences,race,ethnicity,birth sex,previous names and other administrative information"
        }
        "practitioner" => {
            "practitioner role for a practitioner (including speciality, location, contact information)"
        }
        "prescription" => "prescriptions including medication, dosage, and instructions",
        "procedure" => "procedures",
        "product" => "product information including name, description, and manufacturer",
        "soap_note" => {
            "SOAP notes including subjective, objective, assessment, and plan information"
        }
        "surgery" => "surgery information including procedure, date, and location",
        "transaction" => {
            "transactions including referrals, billing, legal, patient and physician requests"
        }
        "user" => "user information including user name, email, and roles",
        "version" => {
            "version information including version number, release date, and release notes"
        }
        "vital" => "vital signs including height, weight, blood pressure, and heart rate",
        _ => "medical records for this resource type",
    };
    let added = match context {
        "user" => Some(
            "Application is requesting access to all patient data for this resource you have access to",
        ),
        "system" => {
            Some("Application is requesting access to all data in entire system for this resource")
        }
        _ => None,
    };
    (base, added)
}

/// The English description, as OpenEMR composes it.
#[must_use]
pub fn resource_description_text(resource: &str, context: &str) -> String {
    match resource_description(resource, context) {
        (base, Some(added)) => format!("{base}. {added}"),
        (base, None) => base.to_owned(),
    }
}

/// PHP's `urldecode`: `+` is a space, `%XX` a byte.
fn url_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..=i + 2])
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                if let Some(byte) = hex {
                    out.push(byte);
                    i += 3;
                    continue;
                }
                out.push(b'%');
            }
            byte => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The category a scope's query names, when it names only that
/// (`ScopeConsentResolver::categoryConstraint`).
#[must_use]
pub fn category_constraint(query: &str) -> Option<String> {
    if query.contains('&') {
        return None;
    }
    let (key, value) = query.split_once('=').unwrap_or((query, ""));
    (url_decode(key) == "category")
        .then(|| url_decode(value))
        .filter(|v| !v.is_empty())
}

/// What a scope that makes no card allows, in English (to translate), when
/// OpenEMR has words for it (`ScopeRepository::lookupDescriptionForScope`,
/// `AC4.161`).
#[must_use]
pub fn scope_description(scope: &str) -> Option<&'static str> {
    Some(match scope {
        "openid" => "Permission to retrieve information about the current logged-in user",
        "fhirUser" => {
            "Identity Information - Permission to retrieve information about the current logged-in user"
        }
        "online_access" => {
            "Request ability to access data while the current logged-in user remains logged in"
        }
        "offline_access" => {
            "Request ability to access data even when the current logged-in user has logged out"
        }
        "launch" => {
            "Permission to obtain information from the EHR for the current session context when app is launched from an EHR."
        }
        "launch/patient" => {
            "When launching outside the EHR, ask for a patient to be selected at launch time."
        }
        "api:oemr" => "Permission to use the OpenEMR standard api.",
        "api:fhir" => "Permission to use the OpenEMR FHIR api",
        "api:port" => "Permission to use the OpenEMR apis from inside the patient portal",
        _ => return operation_description(&Scope::parse(scope).ok()?),
    })
}

/// `lookupDescriptionForResourceOperation`, for the operations the server
/// knows (`AC4.157`).
fn operation_description(scope: &Scope) -> Option<&'static str> {
    Some(match (scope.operation()?, scope.resource()?) {
        ("$export", "*") => "Permission to export the entire system dataset that is exportable",
        ("$export", "Patient") => "Permission to export Patient Compartment resources",
        ("$export", "Group") => {
            "Permission to export Patient Compartment resources connected to a Patient Group"
        }
        ("$bulkdata-status", "*") => "Permission to check the job status of a bulkdata export",
        ("$docref", "DocumentReference") => {
            "Create a Clinical Summary of Care Document (CCD) or retrieve the most current CCD"
        }
        ("$swap-insurance", "insurance") => {
            "Permission to swap the insurance position for a patient (such as primary and secondary insurance)"
        }
        ("$run", "background_service") => {
            "Permission to trigger execution of a named background service"
        }
        _ => return None,
    })
}

fn query_of(scope: &str) -> Option<&str> {
    scope.split_once('?').map(|(_, q)| q)
}

/// Whether the consent page can show the scope's constraint: none, or
/// only a category.
#[must_use]
pub fn has_supported_constraint(scope: &str) -> bool {
    query_of(scope).is_none_or(|q| category_constraint(q).is_some())
}

/// The requested scopes the client's registration grants, in order
/// (`filterToClientRegistration`).
#[must_use]
pub fn filter_to_registration(scopes: &[String], registered: &Groups) -> Vec<String> {
    scopes
        .iter()
        .filter(|s| Scope::parse(s).is_ok_and(|p| registered.grants(&p)))
        .cloned()
        .collect()
}

/// A category offered on a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restriction {
    /// Its label.
    pub label: String,
    /// The category.
    pub value: String,
    /// Ticked to begin with.
    pub selected: bool,
    /// The actions it was requested with.
    pub actions: Vec<char>,
}

/// A resource's card on the consent page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// The resource.
    pub name: String,
    /// Its English description.
    pub description: String,
    /// `patient`, `user` or `system`.
    pub context: String,
    /// `v1` or `v2`.
    pub version: String,
    /// Each of `c r u d s`, and whether it was requested.
    pub actions: Vec<(char, bool)>,
    /// The categories offered, in the order found.
    pub restrictions: Vec<Restriction>,
    /// Whether it offers categories.
    pub has_restrictions: bool,
    /// Whether no category was requested.
    pub is_unrestricted: bool,
    /// The categories the request named.
    pub requested_restrictions: Vec<String>,
}

struct Parsed<'a> {
    context: &'a str,
    resource: &'a str,
    actions: Vec<char>,
    restriction: Option<String>,
    version: &'static str,
    operation: bool,
}

/// `ScopePermissionParser::parseScopeString`.
fn parse_scope_string(scope: &str) -> Option<Parsed<'_>> {
    let (context, rest) = scope.split_once('/')?;
    if !matches!(context, "patient" | "user" | "system") {
        return None;
    }
    let (resource, tail) = rest.split_once('.')?;
    if resource.is_empty() {
        return None;
    }
    let parsed = |actions: Vec<char>, restriction, version, operation| Parsed {
        context,
        resource,
        actions,
        restriction,
        version,
        operation,
    };
    match tail {
        "read" => return Some(parsed(vec!['r', 's'], None, "v1", false)),
        "write" => return Some(parsed(vec!['c', 'u', 'd'], None, "v1", false)),
        _ => {}
    }
    let (head, query) = match tail.split_once('?') {
        Some((h, q)) if !q.is_empty() => (h, Some(q)),
        Some(_) => return None,
        None => (tail, None),
    };
    if !head.is_empty() && head.chars().all(|c| "cruds".contains(c)) {
        let restriction = match query {
            Some(q) if q != "0" => Some(category_constraint(q)?),
            _ => None,
        };
        return Some(parsed(head.chars().collect(), restriction, "v2", false));
    }
    if head.len() > 1 && head.starts_with('$') {
        return Some(parsed(vec!['r'], None, "v2", true));
    }
    None
}

const NOT_CARDS: [&str; 9] = [
    "openid",
    "fhirUser",
    "online_access",
    "offline_access",
    "launch",
    "launch/patient",
    "api:oemr",
    "api:fhir",
    "api:port",
];

/// The cards for `scopes`, keyed `<context>-<resource>` in byte order
/// (`ScopePermissionParser::parseScopes`).
#[must_use]
pub fn cards(scopes: &[String]) -> BTreeMap<String, Card> {
    let mut cards: BTreeMap<String, Card> = BTreeMap::new();
    let mut unrestricted: Vec<(String, String)> = Vec::new();
    for scope in scopes {
        let Some(parsed) = parse_scope_string(scope) else {
            continue;
        };
        if parsed.resource == "0" || NOT_CARDS.contains(&scope.as_str()) || parsed.operation {
            continue;
        }
        let key = format!("{}-{}", parsed.context, parsed.resource);
        let card = cards.entry(key.clone()).or_insert_with(|| Card {
            name: parsed.resource.to_owned(),
            description: resource_description_text(parsed.resource, parsed.context),
            context: parsed.context.to_owned(),
            version: parsed.version.to_owned(),
            actions: ACTION_ORDER.iter().map(|a| (*a, false)).collect(),
            restrictions: Vec::new(),
            has_restrictions: false,
            is_unrestricted: true,
            requested_restrictions: Vec::new(),
        });
        for action in &parsed.actions {
            if let Some(slot) = card.actions.iter_mut().find(|(a, _)| a == action) {
                slot.1 = true;
            }
        }
        if let Some(value) = parsed.restriction {
            card.is_unrestricted = false;
            card.has_restrictions = true;
            if !card.requested_restrictions.contains(&value) {
                card.requested_restrictions.push(value.clone());
            }
            if !card.restrictions.iter().any(|r| r.value == value) {
                card.restrictions.push(Restriction {
                    label: restriction_label(&value).to_owned(),
                    value,
                    selected: true,
                    actions: parsed.actions.clone(),
                });
            }
        } else if !unrestricted.iter().any(|(k, _)| *k == key) {
            unrestricted.push((key, parsed.resource.to_owned()));
        }
    }
    for (key, resource) in unrestricted {
        let required = required_restrictions(&resource);
        if required.is_empty() {
            continue;
        }
        let Some(card) = cards.get_mut(&key) else {
            continue;
        };
        card.has_restrictions = true;
        let enabled: Vec<char> = card
            .actions
            .iter()
            .filter(|(_, on)| *on)
            .map(|(a, _)| *a)
            .collect();
        for value in required {
            if !card.restrictions.iter().any(|r| r.value == *value) {
                card.restrictions.push(Restriction {
                    label: restriction_label(value).to_owned(),
                    value: (*value).to_owned(),
                    selected: true,
                    actions: enabled.clone(),
                });
            }
        }
    }
    cards
}

/// A card's answer: the actions and categories left ticked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    /// `grant[<key>][actions][]`.
    pub actions: Vec<String>,
    /// `grant[<key>][categories][]`.
    pub categories: Vec<String>,
}

fn requested_actions(scope: &Scope) -> Vec<char> {
    let p = scope.permissions();
    [
        ('c', p.create),
        ('r', p.read),
        ('u', p.update),
        ('d', p.delete),
        ('s', p.search),
    ]
    .into_iter()
    .filter(|(_, on)| *on)
    .map(|(a, _)| a)
    .collect()
}

/// What the answer grants, each a narrowing of a requested scope
/// (`ScopeConsentResolver::resolve`): `plain` are the `scope[...]`
/// values posted, `answers` the cards' answers by key.
#[must_use]
pub fn resolve(
    requested: &[String],
    cards: &BTreeMap<String, Card>,
    plain: &[String],
    answers: &BTreeMap<String, Answer>,
) -> Vec<String> {
    let mut granted: Vec<String> = Vec::new();
    for scope in requested {
        if !has_supported_constraint(scope) {
            continue;
        }
        let Ok(entity) = Scope::parse(scope) else {
            continue;
        };
        let key = format!(
            "{}-{}",
            entity.context(),
            entity.resource().unwrap_or_default()
        );
        let card = cards.get(&key).filter(|_| entity.is_resource_permission());
        if plain.contains(scope) {
            granted.push(scope.clone());
            continue;
        }
        let (Some(card), Some(answer)) = (card, answers.get(&key)) else {
            continue;
        };
        let wanted = requested_actions(&entity);
        let approved: Vec<char> = wanted
            .iter()
            .copied()
            .filter(|a| {
                answer
                    .actions
                    .iter()
                    .any(|x| x.len() == 1 && x.starts_with(*a))
            })
            .collect();
        if approved.is_empty() {
            continue;
        }
        let offered: Vec<String> = card.restrictions.iter().map(|r| r.value.clone()).collect();
        let approved_categories: Vec<&String> = offered
            .iter()
            .filter(|c| answer.categories.contains(c))
            .collect();
        let full = approved.len() == wanted.len();
        let ordered: String = ACTION_ORDER
            .iter()
            .filter(|a| approved.contains(a))
            .collect();
        let base = format!(
            "{}/{}.{ordered}",
            entity.context(),
            entity.resource().unwrap_or_default()
        );
        if let Some(query) = query_of(scope) {
            let Some(category) = category_constraint(query) else {
                continue;
            };
            if offered.contains(&category) && approved_categories.contains(&&category) {
                granted.push(if full {
                    scope.clone()
                } else {
                    format!("{base}?{query}")
                });
            }
        } else if offered.is_empty() || approved_categories.len() == offered.len() {
            granted.push(if full { scope.clone() } else { base });
        } else {
            granted.extend(
                approved_categories
                    .iter()
                    .map(|c| format!("{base}?category={c}")),
            );
        }
    }
    let mut unique = Vec::with_capacity(granted.len());
    for scope in granted {
        if !unique.contains(&scope) {
            unique.push(scope);
        }
    }
    unique
}
