//! `POST /fhir/Condition` and `PUT /fhir/Condition/:uuid` (`spec/fhir`
//! `FH7.218`–`FH7.224`): `FhirGenericRestController` (8.6.0), then
//! `FhirConditionService::parseFhirResource` and `ConditionService`.

use std::fmt::Write as _;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::conditions::{self, Issue};
use openemr_db::encounters;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::server_error;
use crate::api_conditions::{chains, patient_of};
use crate::api_validate::validate;
use crate::fhir_condition;
use crate::fhir_patient_write::{empty, invalid, is_array, items, set, text, validated};
use crate::fhir_write::outcome;
use crate::oauth::Settings;

/// The members `FHIRCondition` has, with those of `FHIRDomainResource`
/// and `FHIRResource` (`FH7.218`).
const MEMBERS: [&str; 33] = [
    "id",
    "meta",
    "implicitRules",
    "language",
    "text",
    "contained",
    "extension",
    "modifierExtension",
    "identifier",
    "clinicalStatus",
    "verificationStatus",
    "category",
    "severity",
    "code",
    "bodySite",
    "subject",
    "encounter",
    "onsetDateTime",
    "onsetAge",
    "onsetPeriod",
    "onsetRange",
    "onsetString",
    "abatementDateTime",
    "abatementAge",
    "abatementPeriod",
    "abatementRange",
    "abatementString",
    "recordedDate",
    "recorder",
    "asserter",
    "stage",
    "evidence",
    "note",
];

/// The members whose constructor takes only a list (`FH7.218`).
const LISTS: [&str; 9] = [
    "identifier",
    "category",
    "bodySite",
    "stage",
    "evidence",
    "note",
    "contained",
    "extension",
    "modifierExtension",
];

/// The resource types R4 defines, as the generated classes name them
/// (`src/FHIR/R4/FHIRDomainResource/`).
const RESOURCES: [&str; 143] = [
    "Account",
    "ActivityDefinition",
    "AdverseEvent",
    "AllergyIntolerance",
    "Appointment",
    "AppointmentResponse",
    "AuditEvent",
    "Basic",
    "BiologicallyDerivedProduct",
    "BodyStructure",
    "CapabilityStatement",
    "CarePlan",
    "CareTeam",
    "CatalogEntry",
    "ChargeItem",
    "ChargeItemDefinition",
    "Claim",
    "ClaimResponse",
    "ClinicalImpression",
    "CodeSystem",
    "Communication",
    "CommunicationRequest",
    "CompartmentDefinition",
    "Composition",
    "ConceptMap",
    "Condition",
    "Consent",
    "Contract",
    "Coverage",
    "CoverageEligibilityRequest",
    "CoverageEligibilityResponse",
    "DetectedIssue",
    "Device",
    "DeviceDefinition",
    "DeviceMetric",
    "DeviceRequest",
    "DeviceUseStatement",
    "DiagnosticReport",
    "DocumentManifest",
    "DocumentReference",
    "EffectEvidenceSynthesis",
    "Encounter",
    "Endpoint",
    "EnrollmentRequest",
    "EnrollmentResponse",
    "EpisodeOfCare",
    "EventDefinition",
    "Evidence",
    "EvidenceVariable",
    "ExampleScenario",
    "ExplanationOfBenefit",
    "FamilyMemberHistory",
    "Flag",
    "Goal",
    "GraphDefinition",
    "Group",
    "GuidanceResponse",
    "HealthcareService",
    "ImagingStudy",
    "Immunization",
    "ImmunizationEvaluation",
    "ImmunizationRecommendation",
    "ImplementationGuide",
    "InsurancePlan",
    "Invoice",
    "Library",
    "Linkage",
    "List",
    "Location",
    "Measure",
    "MeasureReport",
    "Media",
    "Medication",
    "MedicationAdministration",
    "MedicationDispense",
    "MedicationKnowledge",
    "MedicationRequest",
    "MedicationStatement",
    "MedicinalProduct",
    "MedicinalProductAuthorization",
    "MedicinalProductContraindication",
    "MedicinalProductIndication",
    "MedicinalProductIngredient",
    "MedicinalProductInteraction",
    "MedicinalProductManufactured",
    "MedicinalProductPackaged",
    "MedicinalProductPharmaceutical",
    "MedicinalProductUndesirableEffect",
    "MessageDefinition",
    "MessageHeader",
    "MolecularSequence",
    "NamingSystem",
    "NutritionOrder",
    "Observation",
    "ObservationDefinition",
    "OperationDefinition",
    "OperationOutcome",
    "Organization",
    "OrganizationAffiliation",
    "Patient",
    "PaymentNotice",
    "PaymentReconciliation",
    "Person",
    "PlanDefinition",
    "Practitioner",
    "PractitionerRole",
    "Procedure",
    "Provenance",
    "Questionnaire",
    "QuestionnaireResponse",
    "RelatedPerson",
    "RequestGroup",
    "ResearchDefinition",
    "ResearchElementDefinition",
    "ResearchStudy",
    "ResearchSubject",
    "RiskAssessment",
    "RiskEvidenceSynthesis",
    "Schedule",
    "SearchParameter",
    "ServiceRequest",
    "Slot",
    "Specimen",
    "SpecimenDefinition",
    "StructureDefinition",
    "StructureMap",
    "Subscription",
    "Substance",
    "SubstanceNucleicAcid",
    "SubstancePolymer",
    "SubstanceProtein",
    "SubstanceReferenceInformation",
    "SubstanceSourceMaterial",
    "SubstanceSpecification",
    "SupplyDelivery",
    "SupplyRequest",
    "Task",
    "TerminologyCapabilities",
    "TestReport",
    "TestScript",
    "ValueSet",
    "VerificationResult",
    "VisionPrescription",
];

/// The `lists` columns `parseFhirResource` may fill, in its order.
const COLUMNS: [&str; 9] = [
    "subtype",
    "title",
    "diagnosis",
    "outcome",
    "occurrence",
    "verification",
    "begdate",
    "enddate",
    "comments",
];

/// The incident number OpenEMR logs a failed write under: six random
/// bytes in hexadecimal (`bin2hex(random_bytes(6))`).
fn incident() -> String {
    Uuid::new_v4().as_bytes()[..6]
        .iter()
        .fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

/// `respondWithSafeError` (`FH7.220`, `FH7.224`).
fn safe_error(status: StatusCode, code: &str, text: &str) -> Response {
    let text = format!(
        "{text}: see server logs for details (incident {})",
        incident()
    );
    outcome(status, "error", code, &text)
}

/// `FhirValidationService::validate`, then `deserializeFhirResource`'s
/// type check (`FH7.218`).
fn checked(body: &Map<String, Value>) -> Result<(), Response> {
    if let Some(Value::String(kind)) = body.get("resourceType")
        && kind != "Condition"
        && RESOURCES.contains(&kind.as_str())
    {
        let text = "resourceType must be Condition";
        return Err(outcome(StatusCode::BAD_REQUEST, "error", "invalid", text));
    }
    validated(body, ("Condition", &MEMBERS, &LISTS))
}

/// `FhirPayloadReader::get` of an object's member.
fn member<'a>(fragment: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    set(fragment, key)
}

/// `FhirPayloadReader::getString`: a member that is text, not empty.
fn string<'a>(fragment: Option<&'a Value>, key: &str) -> Option<&'a str> {
    match member(fragment, key) {
        Some(Value::String(text)) if !text.is_empty() => Some(text),
        _ => None,
    }
}

/// `FhirPayloadReader::codings`: the codings that are arrays.
fn codings(concept: Option<&Value>) -> Vec<&Value> {
    match member(concept, "coding") {
        Some(coding) if is_array(coding) => items(Some(coding))
            .into_iter()
            .filter(|c| is_array(c))
            .collect(),
        _ => Vec::new(),
    }
}

/// `FhirPayloadReader::firstCodingCode`.
fn first_code(concept: Option<&Value>) -> Option<&str> {
    codings(concept)
        .first()
        .and_then(|c| string(Some(c), "code"))
}

/// `CodeTypesService::getCodeTypeForSystemUrl`.
fn code_type(system: &str) -> Option<&'static str> {
    Some(match system {
        "http://snomed.info/sct" => "SNOMED-CT",
        "http://nucc.org/provider-taxonomy" => "NUCC",
        "http://loinc.org" => "LOINC",
        "http://www.nlm.nih.gov/research/umls/rxnorm" => "RXCUI",
        "http://hl7.org/fhir/sid/ndc" => "NDC",
        "http://ncicb.nci.nih.gov/xml/owl/EVS/Thesaurus.owl" => "NCI-CONCEPT-ID",
        "http://www.ama-assn.org/go/cpt" => "CPT4",
        "http://hl7.org/fhir/sid/icd-10" | "http://hl7.org/fhir/sid/icd-10-cm" => "ICD10",
        "http://hl7.org/fhir/sid/icd-9-cm" => "ICD9",
        "http://terminology.hl7.org/CodeSystem/data-absent-reason" => "DataAbsentReason",
        "http://terminology.hl7.org/CodeSystem/role-code" => "RoleCode",
        "http://terminology.hl7.org/CodeSystem/v3-ParticipationType" => "ParticipationFunction",
        "https://www.cdc.gov/nhsn/cdaportal/terminology/codesystem/hsloc.html" => "HSOC",
        _ => return None,
    })
}

/// `CodeTypesService::getOpenEMRCodeForSystemAndCode` of a scalar code.
fn openemr_code(system: &str, code: &Value) -> String {
    let written = text(Some(code));
    let Some(kind) = code_type(system) else {
        return written;
    };
    if empty(Some(code)) {
        String::new()
    } else if written.split(':').count() == 2 {
        written
    } else {
        format!("{kind}:{written}")
    }
}

/// `Uuid::isValid` without its prefixes and braces.
fn uuid_text(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(at, b)| match at {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// An address's scheme, host and port.
type Place = (String, String, Option<u16>);

/// The scheme, host and port of an address, as `UtilsService` compares
/// them; the path after.
fn origin(address: &str) -> Option<(Place, &str)> {
    let (scheme, rest) = address.split_once("://")?;
    let (authority, path) = rest.find('/').map_or((rest, ""), |at| rest.split_at(at));
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() => (host, Some(port.parse().ok()?)),
        Some((host, _)) => (host, None),
        None => (authority, None),
    };
    let scheme = scheme.to_ascii_lowercase();
    let port = port.or(match scheme.as_str() {
        "https" => Some(443),
        "http" => Some(80),
        _ => None,
    });
    Some(((scheme, host.to_ascii_lowercase(), port), path))
}

/// `UtilsService::parseReferenceString($reference, 'Patient')['uuid']`,
/// when `Uuid::isValid` (`FH7.219`); `fhir` is this server's FHIR address.
fn patient_uuid(reference: &str, fhir: &str) -> Option<String> {
    let reference = reference.split(['#', '?']).next().unwrap_or_default();
    let path = if reference.contains("://") {
        let (place, path) = origin(reference)?;
        let (base, base_path) = origin(fhir)?;
        let base_path = base_path.trim_end_matches('/');
        let local =
            place == base && (base_path.is_empty() || path.starts_with(&format!("{base_path}/")));
        if !local {
            return None;
        }
        path
    } else {
        reference
    };
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    match parts.as_slice() {
        [.., "Patient", uuid] if uuid_text(uuid) => Some((*uuid).to_owned()),
        _ => None,
    }
}

/// A date `FhirDateTimeParser::toDbDate` stores.
enum Day {
    /// A date, as it is.
    Date(String),
    /// A date and time with its offset, whose local date PostgreSQL finds.
    Zoned(String),
}

/// The parts `FhirDateTimeParser::REGEX` matches: year, month, day, and
/// whether a time follows.
fn matched(value: &str) -> Option<(u32, Option<u32>, Option<u32>, bool)> {
    let number = |digits: &[u8]| -> Option<u32> {
        digits
            .iter()
            .all(u8::is_ascii_digit)
            .then(|| digits.iter().fold(0, |n, d| n * 10 + u32::from(d - b'0')))
    };
    let bytes = value.as_bytes();
    let year = number(bytes.get(..4)?)?;
    let rest = &bytes[4..];
    if rest.is_empty() {
        return Some((year, None, None, false));
    }
    let two = |rest: &[u8], max: u32, min: u32| -> Option<u32> {
        (rest.first() == Some(&b'-'))
            .then_some(())
            .and_then(|()| number(rest.get(1..3)?))
            .filter(|n| (min..=max).contains(n))
    };
    let month = two(rest, 12, 1)?;
    let rest = &rest[3..];
    if rest.is_empty() {
        return Some((year, Some(month), None, false));
    }
    let day = two(rest, 31, 1)?;
    let rest = &rest[3..];
    if rest.is_empty() {
        return Some((year, Some(month), Some(day), false));
    }
    let clock = rest.get(..9)?;
    let hour = number(&clock[1..3]).filter(|h| *h < 24);
    let minute = number(&clock[4..6]).filter(|m| *m < 60);
    let second = number(&clock[7..9]).filter(|s| *s <= 60);
    if clock[0] != b'T' || clock[3] != b':' || clock[6] != b':' {
        return None;
    }
    hour.and(minute).and(second)?;
    let mut rest = &rest[9..];
    if rest.first() == Some(&b'.') {
        let digits = rest[1..].iter().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 {
            return None;
        }
        rest = &rest[1 + digits..];
    }
    let zoned = match rest {
        b"Z" => true,
        [b'+' | b'-', h1, h2, b':', m1, m2] => {
            let hours = number(&[*h1, *h2]);
            let minutes = number(&[*m1, *m2]);
            matches!(
                (hours, minutes),
                (Some(0..=13), Some(0..=59)) | (Some(14), Some(0))
            )
        }
        _ => false,
    };
    zoned.then_some((year, Some(month), Some(day), true))
}

/// `checkdate`.
fn real_date(year: u32, month: u32, day: u32) -> bool {
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let last = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (1..=last).contains(&day)
}

/// PHP's `get_debug_type` of a decoded value.
fn debug_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_i64() || n.is_u64() => "int",
        Value::Number(_) => "float",
        Value::String(_) => "string",
        Value::Array(_) | Value::Object(_) => "array",
    }
}

/// `FhirDateTimeParser::toDbDate($value, $path)`, no partial dates; what it
/// throws (`FH7.220`).
fn db_date(value: Option<&Value>, path: &str) -> Result<Option<Day>, String> {
    let value = match value {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(value)) => value.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0b']),
        Some(other) => {
            return Err(format!(
                "{path} must be a FHIR date/dateTime string, {} given",
                debug_type(other)
            ));
        }
    };
    if value.is_empty() {
        return Ok(None);
    }
    let Some((year, month, day, time)) = matched(value) else {
        let hint = if value.contains('T') {
            " (a timezone offset is required when a time is present)"
        } else {
            ""
        };
        return Err(format!(
            "{path}: \"{value}\" is not a valid FHIR date/dateTime{hint}"
        ));
    };
    if year < 1000 {
        return Err(format!(
            "{path}: years before 1000 cannot be stored (\"{value}\")"
        ));
    }
    let (Some(month), Some(day)) = (month, day) else {
        return Err(format!(
            "{path}: partial-precision value \"{value}\" cannot be stored for this element -- supply at least a full date (YYYY-MM-DD)"
        ));
    };
    if !real_date(year, month, day) {
        return Err(format!("{path}: \"{value}\" is not a real calendar date"));
    }
    Ok(Some(if time {
        Day::Zoned(value.to_owned())
    } else {
        Day::Date(value.to_owned())
    }))
}

/// A record and its begin and end dates, still to store.
type Record = (Map<String, Value>, [Option<Day>; 2]);

/// `FhirConditionService::parseFhirResource` (`FH7.219`): the record, its
/// dates still to store; or what it throws.
fn parsed(body: &Value, fhir: &str) -> Result<Record, String> {
    let mut data = Map::new();
    let mut put = |key: &str, value: String| {
        data.insert(key.to_owned(), Value::String(value));
    };
    let categories = items(set(Some(body), "category"));
    if let Some(subtype) = first_code(categories.first().copied()) {
        put("subtype", subtype.to_owned());
    }
    let subject = string(set(Some(body), "subject"), "reference");
    if let Some(puuid) = subject.and_then(|r| patient_uuid(r, fhir)) {
        put("puuid", puuid);
    }
    let code = set(Some(body), "code");
    let mut title = None;
    let mut diagnoses = Vec::new();
    for coding in codings(code) {
        let system = match member(Some(coding), "system") {
            Some(Value::String(system)) => system.as_str(),
            _ => "",
        };
        match member(Some(coding), "code") {
            Some(Value::Bool(false) | Value::Array(_) | Value::Object(_)) | None => {}
            Some(Value::String(code)) if code.is_empty() => {}
            Some(code) => diagnoses.push(openemr_code(system, code)),
        }
        if title.is_none()
            && let Some(display) = string(Some(coding), "display")
        {
            title = Some(display.to_owned());
        }
    }
    let title = title.or_else(|| string(code, "text").map(str::to_owned));
    if let Some(title) = title {
        put("title", title);
    }
    if !diagnoses.is_empty() {
        put("diagnosis", diagnoses.join(";"));
    }
    if let Some(status) = first_code(set(Some(body), "clinicalStatus")) {
        put(
            "outcome",
            if status == "resolved" { "1" } else { "0" }.to_owned(),
        );
        if status == "recurrence" {
            put("occurrence", "2".to_owned());
        }
    }
    if let Some(verification) = first_code(set(Some(body), "verificationStatus")) {
        put("verification", verification.to_owned());
    }
    let begdate = db_date(set(Some(body), "onsetDateTime"), "Condition.onsetDateTime")?;
    let enddate = db_date(
        set(Some(body), "abatementDateTime"),
        "Condition.abatementDateTime",
    )?;
    let notes: Vec<&str> = items(set(Some(body), "note"))
        .into_iter()
        .filter(|note| is_array(note))
        .filter_map(|note| string(Some(note), "text"))
        .collect();
    if !notes.is_empty() {
        put("comments", notes.join("\n\n"));
    }
    Ok((data, [begdate, enddate]))
}

/// The record `parseFhirResource` makes of `body`, its dates made local;
/// else the `400` for what it throws (`FH7.220`).
async fn record(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Result<Map<String, Value>, Response>, openemr_db::Error> {
    let settings = Settings::read(conn).await?;
    let fhir = format!("{}/apis/{}/fhir", settings.site_address, crate::oauth::SITE);
    let Ok((mut data, dates)) = parsed(&Value::Object(body.clone()), &fhir) else {
        let text = "Invalid FHIR resource";
        return Ok(Err(safe_error(StatusCode::BAD_REQUEST, "invalid", text)));
    };
    for (column, day) in ["begdate", "enddate"].into_iter().zip(dates) {
        let local = match day {
            Some(Day::Date(given)) => given,
            Some(Day::Zoned(zoned)) => {
                sqlx::query_scalar("SELECT to_char($1::timestamptz, 'YYYY-MM-DD')")
                    .bind(zoned)
                    .fetch_one(&mut *conn)
                    .await?
            }
            None => continue,
        };
        data.insert(column.to_owned(), Value::String(local));
    }
    let mut ordered = Map::new();
    for key in [
        "subtype",
        "puuid",
        "title",
        "diagnosis",
        "outcome",
        "occurrence",
        "verification",
        "begdate",
        "enddate",
        "comments",
    ] {
        if let Some(value) = data.remove(key) {
            ordered.insert(key.to_owned(), value);
        }
    }
    Ok(Ok(ordered))
}

/// The columns and values `buildInsertColumns` and `buildUpdateColumns`
/// make of the record.
fn columns(data: &Map<String, Value>) -> Vec<(&'static str, Option<String>)> {
    COLUMNS
        .iter()
        .filter_map(|column| match data.get(*column) {
            Some(Value::String(value)) => Some((*column, Some(value.clone()))),
            _ => None,
        })
        .collect()
}

/// `POST /fhir/Condition` (`FH7.221`): a medical problem,
/// answered with its id and uuid.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn create(
    conn: &mut PgConnection,
    body: &Map<String, Value>,
) -> Result<Response, openemr_db::Error> {
    if let Err(refused) = checked(body) {
        return Ok(refused);
    }
    let data = match record(conn, body).await? {
        Ok(data) => data,
        Err(refused) => return Ok(refused),
    };
    let patient = match data.get("puuid") {
        Some(Value::String(puuid)) => patient_of(conn, puuid).await?,
        _ => None,
    };
    let chained = chains(Issue::MedicalProblem, false, patient.is_some(), false);
    let Ok(messages) = validate(&chained, &data) else {
        return Ok(server_error());
    };
    let (Some(patient), true) = (patient, messages.is_empty()) else {
        return Ok(invalid(&Value::Object(messages)));
    };
    let pid = encounters::pid_of(conn, patient).await?.unwrap_or_default();
    let (now, _) = openemr_db::patients::now(conn).await?;
    let (id, uuid) =
        conditions::insert(conn, Issue::MedicalProblem, pid, now, &columns(&data)).await?;
    let made = json!({ "id": id, "uuid": uuid.to_string() });
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

/// `PUT /fhir/Condition/:uuid` (`FH7.222`–`FH7.224`): the medical
/// problem changed, answered as `GET` would show it as a problem.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn update(
    conn: &mut PgConnection,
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
    if let Err(refused) = checked(body) {
        return Ok(refused);
    }
    let mut data = match record(conn, body).await? {
        Ok(data) => data,
        Err(refused) => return Ok(refused),
    };
    let Some(Value::String(puuid)) = data.get("puuid").cloned() else {
        let text = "Condition.subject is required and must reference a known patient";
        return Ok(invalid(&json!({ "subject": text })));
    };
    let pid = match Uuid::parse_str(&puuid) {
        Ok(patient) => encounters::pid_of(conn, patient).await?,
        Err(_) => None,
    };
    let Some(pid) = pid else {
        let text = format!("Patient reference could not be resolved: {puuid}");
        return Ok(invalid(&json!({ "subject": text })));
    };
    data.insert("uuid".to_owned(), json!(id));
    let problem = Uuid::parse_str(id).ok();
    let listed = match problem {
        Some(uuid) => conditions::exists(conn, uuid).await?,
        None => false,
    };
    let Ok(messages) = validate(&chains(Issue::MedicalProblem, true, true, listed), &data) else {
        return Ok(server_error());
    };
    if !messages.is_empty() {
        return Ok(invalid(&Value::Object(messages)));
    }
    let not_found = || invalid(&json!({ "uuid": "Condition not found" }));
    let Some(problem) = problem else {
        return Ok(not_found());
    };
    if conditions::pid_of(conn, Issue::MedicalProblem, problem).await? != Some(pid) {
        return Ok(not_found());
    }
    let values = columns(&data);
    if values.is_empty() {
        let text = "The resource could not be updated";
        return Ok(safe_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "exception",
            text,
        ));
    }
    conditions::update(conn, Issue::MedicalProblem, problem, pid, &values).await?;
    fhir_condition::written(conn, problem).await
}

#[cfg(test)]
mod tests {
    use super::{Day, db_date, openemr_code, parsed, patient_uuid};
    use serde_json::json;

    const FHIR: &str = "https://emr.example/apis/default/fhir";
    const PATIENT: &str = "00000000-0000-4000-8000-000000009801";

    #[test]
    fn references_name_a_local_patient() {
        let id = Some(PATIENT.to_owned());
        assert_eq!(patient_uuid(&format!("Patient/{PATIENT}"), FHIR), id);
        assert_eq!(patient_uuid(&format!("/Patient/{PATIENT}?x=1"), FHIR), id);
        assert_eq!(patient_uuid(&format!("{FHIR}/Patient/{PATIENT}"), FHIR), id);
        assert_eq!(
            patient_uuid(
                &format!("https://EMR.example:443/apis/default/fhir/Patient/{PATIENT}"),
                FHIR
            ),
            id
        );
        assert_eq!(
            patient_uuid(
                &format!("https://other.example/apis/default/fhir/Patient/{PATIENT}"),
                FHIR
            ),
            None
        );
        assert_eq!(
            patient_uuid(
                &format!("https://emr.example/elsewhere/Patient/{PATIENT}"),
                FHIR
            ),
            None
        );
        assert_eq!(patient_uuid(&format!("Practitioner/{PATIENT}"), FHIR), None);
        assert_eq!(patient_uuid(PATIENT, FHIR), None);
        assert_eq!(patient_uuid("Patient/123", FHIR), None);
    }

    #[test]
    fn dates_are_full_dates_or_zoned_times() {
        let at = |v: serde_json::Value| db_date(Some(&v), "Condition.onsetDateTime");
        assert!(matches!(at(json!("2020-02-29")), Ok(Some(Day::Date(d))) if d == "2020-02-29"));
        assert!(matches!(
            at(json!(" 2020-01-02T03:04:05.5+14:00 ")),
            Ok(Some(Day::Zoned(_)))
        ));
        assert!(matches!(at(json!("")), Ok(None)));
        assert!(matches!(at(json!(null)), Ok(None)));
        for (value, message) in [
            (
                json!(5),
                "Condition.onsetDateTime must be a FHIR date/dateTime string, int given",
            ),
            (
                json!("2020"),
                "Condition.onsetDateTime: partial-precision value \"2020\" cannot be stored for this element -- supply at least a full date (YYYY-MM-DD)",
            ),
            (
                json!("2021-02-29"),
                "Condition.onsetDateTime: \"2021-02-29\" is not a real calendar date",
            ),
            (
                json!("0999-01-01"),
                "Condition.onsetDateTime: years before 1000 cannot be stored (\"0999-01-01\")",
            ),
            (
                json!("2020-01-02T03:04:05"),
                "Condition.onsetDateTime: \"2020-01-02T03:04:05\" is not a valid FHIR date/dateTime (a timezone offset is required when a time is present)",
            ),
            (
                json!("2020-13-01"),
                "Condition.onsetDateTime: \"2020-13-01\" is not a valid FHIR date/dateTime",
            ),
            (
                json!("2020-01-02T03:04:05+14:01"),
                "Condition.onsetDateTime: \"2020-01-02T03:04:05+14:01\" is not a valid FHIR date/dateTime (a timezone offset is required when a time is present)",
            ),
        ] {
            assert_eq!(at(value).err().as_deref(), Some(message));
        }
    }

    #[test]
    fn codes_take_their_system_type() {
        let snomed = "http://snomed.info/sct";
        assert_eq!(
            openemr_code(snomed, &json!("44054006")),
            "SNOMED-CT:44054006"
        );
        assert_eq!(openemr_code(snomed, &json!("A:B")), "A:B");
        assert_eq!(openemr_code(snomed, &json!("0")), "");
        assert_eq!(openemr_code("", &json!(12)), "12");
        assert_eq!(openemr_code("http://example.org", &json!(true)), "1");
    }

    #[test]
    fn the_record_is_what_parse_fhir_resource_makes() {
        let body = json!({
            "resourceType": "Condition",
            "category": [{ "coding": [{ "code": "problem-list-item" }] }],
            "subject": { "reference": format!("Patient/{PATIENT}") },
            "code": {
                "coding": [
                    { "system": "http://hl7.org/fhir/sid/icd-10-cm", "code": "E11.9" },
                    { "code": "X1", "display": "Diabetes" },
                    { "code": "" },
                ],
                "text": "ignored",
            },
            "clinicalStatus": { "coding": [{ "code": "recurrence" }] },
            "verificationStatus": { "coding": [{ "code": "confirmed" }] },
            "note": [{ "text": "a" }, "b", { "text": "" }, { "text": "c" }],
        });
        let (data, _) = parsed(&body, FHIR).expect("parsed");
        assert_eq!(
            serde_json::Value::Object(data),
            json!({
                "subtype": "problem-list-item",
                "puuid": PATIENT,
                "title": "Diabetes",
                "diagnosis": "ICD10:E11.9;X1",
                "outcome": "0",
                "occurrence": "2",
                "verification": "confirmed",
                "comments": "a\n\nc",
            })
        );
    }
}
