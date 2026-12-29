//! What the FHIR writes through `FhirGenericRestController` (8.6.0) share
//! (`spec/fhir` `FH7.218`–`FH7.220`): its type check, `FhirPayloadReader`,
//! `UtilsService::parseReferenceString`, `CodeTypesService`'s code forms,
//! `FhirDateTimeParser` and `respondWithSafeError`.

use std::fmt::Write as _;

use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::fhir_patient_write::{empty, is_array, items, set, text, validated};
use crate::fhir_write::outcome;
use crate::oauth::{SITE, Settings};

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

/// The incident number OpenEMR logs a failed write under: six random
/// bytes in hexadecimal (`bin2hex(random_bytes(6))`).
pub(crate) fn incident() -> String {
    Uuid::new_v4().as_bytes()[..6]
        .iter()
        .fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

/// `respondWithSafeError` (`FH7.220`, `FH7.224`).
pub(crate) fn safe_error(status: StatusCode, code: &str, text: &str) -> Response {
    let text = format!(
        "{text}: see server logs for details (incident {})",
        incident()
    );
    outcome(status, "error", code, &text)
}

/// `FhirValidationService::validate`, then `deserializeFhirResource`'s
/// type check, for a route of `kind` (`FH7.218`).
pub(crate) fn checked(
    body: &Map<String, Value>,
    (kind, members, lists): (&str, &[&str], &[&str]),
) -> Result<(), Response> {
    if let Some(Value::String(given)) = body.get("resourceType")
        && given != kind
        && RESOURCES.contains(&given.as_str())
    {
        let text = format!("resourceType must be {kind}");
        return Err(outcome(StatusCode::BAD_REQUEST, "error", "invalid", &text));
    }
    validated(body, (kind, members, lists))
}

/// `FhirPayloadReader::get` of an object's member.
pub(crate) fn member<'a>(fragment: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    set(fragment, key)
}

/// `FhirPayloadReader::getString`: a member that is text, not empty.
pub(crate) fn string<'a>(fragment: Option<&'a Value>, key: &str) -> Option<&'a str> {
    match member(fragment, key) {
        Some(Value::String(text)) if !text.is_empty() => Some(text),
        _ => None,
    }
}

/// `FhirPayloadReader::codings`: the codings that are arrays.
pub(crate) fn codings(concept: Option<&Value>) -> Vec<&Value> {
    match member(concept, "coding") {
        Some(coding) if is_array(coding) => items(Some(coding))
            .into_iter()
            .filter(|c| is_array(c))
            .collect(),
        _ => Vec::new(),
    }
}

/// `FhirPayloadReader::firstCodingCode`.
pub(crate) fn first_code(concept: Option<&Value>) -> Option<&str> {
    codings(concept)
        .first()
        .and_then(|c| string(Some(c), "code"))
}

/// `CodeTypesService::getCodeTypeForSystemUrl`.
pub(crate) fn code_type(system: &str) -> Option<&'static str> {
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
pub(crate) fn openemr_code(system: &str, code: &Value) -> String {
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
pub(crate) fn uuid_text(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(at, b)| match at {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// `EncounterService::getActiveEncounterByUuid`: the number of an
/// encounter whose visit form is not deleted, and its patient (`FH7.237`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn active_encounter(
    conn: &mut PgConnection,
    euuid: &str,
) -> Result<Option<(i64, i64)>, openemr_db::Error> {
    if !uuid_text(euuid) {
        return Ok(None);
    }
    Ok(sqlx::query_as(
        "SELECT fe.encounter::bigint, fe.pid::bigint FROM form_encounter fe \
         WHERE fe.uuid = $1::uuid AND NOT EXISTS (SELECT 1 FROM forms f \
           WHERE f.encounter = fe.encounter AND f.pid = fe.pid \
             AND f.formdir COLLATE openemr_ci = 'newpatient' AND f.deleted <> 0) \
         LIMIT 1",
    )
    .bind(euuid)
    .fetch_optional(&mut *conn)
    .await?)
}

/// An address's scheme, host and port.
pub(crate) type Place = (String, String, Option<u16>);

/// The scheme, host and port of an address, as `UtilsService` compares
/// them; the path after.
pub(crate) fn origin(address: &str) -> Option<(Place, &str)> {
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

/// `UtilsService::parseReferenceString($reference, $kind)['uuid']` (`FH7.219`);
/// `fhir` is this server's FHIR address.
pub(crate) fn reference_uuid(reference: &str, kind: &str, fhir: &str) -> Option<String> {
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
        [.., named, uuid] if *named == kind => Some((*uuid).to_owned()),
        _ => None,
    }
}

/// The patient a reference names, when its uuid is `Uuid::isValid`
/// (`FH7.219`).
pub(crate) fn patient_uuid(reference: &str, fhir: &str) -> Option<String> {
    reference_uuid(reference, "Patient", fhir).filter(|uuid| uuid_text(uuid))
}

/// A date `FhirDateTimeParser::toDbDate` stores.
pub(crate) enum Day {
    /// A date, as it is.
    Date(String),
    /// A date and time with its offset, whose local date PostgreSQL finds.
    Zoned(String),
    /// A local date and time, stored as it is.
    Local(String),
}

/// The parts `FhirDateTimeParser::REGEX` matches: year, month, day, and
/// whether a time follows.
pub(crate) fn matched(value: &str) -> Option<(u32, Option<u32>, Option<u32>, bool)> {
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
pub(crate) fn real_date(year: u32, month: u32, day: u32) -> bool {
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
pub(crate) fn debug_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_i64() || n.is_u64() => "int",
        Value::Number(_) => "float",
        Value::String(_) => "string",
        Value::Array(_) | Value::Object(_) => "array",
    }
}

/// `FhirDateTimeParser::toDateTimeImmutable($value, $path)`, no partial
/// dates, as `toDbDate` and `toDbDateTime` read it; what it
/// throws (`FH7.220`).
pub(crate) fn db_date(value: Option<&Value>, path: &str) -> Result<Option<Day>, String> {
    to_date(value, path, false)
}

/// `FhirDateTimeParser::toDbDate($value, $path, true)`: a year or a year
/// and month too, as its first day.
pub(crate) fn partial_date(value: Option<&Value>, path: &str) -> Result<Option<Day>, String> {
    to_date(value, path, true)
}

fn to_date(value: Option<&Value>, path: &str, partial: bool) -> Result<Option<Day>, String> {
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
        if partial {
            let first = format!("{year:04}-{:02}-01", month.unwrap_or(1));
            return Ok(Some(Day::Date(first)));
        }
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

/// This server's FHIR address, as `ServerConfig::getFhirUrl` makes it.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn fhir_address(conn: &mut PgConnection) -> Result<String, openemr_db::Error> {
    let settings = Settings::read(conn).await?;
    Ok(format!("{}/apis/{SITE}/fhir", settings.site_address))
}

/// A date as `toDbDate` (`with_time` false) or `toDbDateTime` formats it,
/// a time made local where the server is.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn stored(
    conn: &mut PgConnection,
    day: Day,
    with_time: bool,
) -> Result<String, openemr_db::Error> {
    Ok(match (day, with_time) {
        (Day::Date(date), false) => date,
        (Day::Date(date), true) => format!("{date} 00:00:00"),
        (Day::Local(local), _) => local,
        (Day::Zoned(zoned), _) => {
            let format = if with_time {
                "YYYY-MM-DD HH24:MI:SS"
            } else {
                "YYYY-MM-DD"
            };
            sqlx::query_scalar("SELECT to_char($1::timestamptz, $2)")
                .bind(zoned)
                .bind(format)
                .fetch_one(&mut *conn)
                .await?
        }
    })
}

/// `PractitionerAttributionPolicy::resolveAndAssert` (`FH7.227`): the id
/// of the user `uuid` names, when `caller` may attribute to them (they
/// are `caller`, or `caller` holds `admin/users`); `None` when not.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn attributed(
    conn: &mut PgConnection,
    caller: &str,
    uuid: &str,
) -> Result<Option<i64>, openemr_db::Error> {
    if !uuid_text(uuid) {
        return Ok(None);
    }
    let id: Option<i64> = sqlx::query_scalar("SELECT id::bigint FROM users WHERE uuid = $1::uuid")
        .bind(uuid)
        .fetch_optional(&mut *conn)
        .await?;
    let Some(id) = id else {
        return Ok(None);
    };
    let own: Option<i64> = sqlx::query_scalar("SELECT id::bigint FROM users WHERE username = $1")
        .bind(caller)
        .fetch_optional(&mut *conn)
        .await?;
    if own != Some(id)
        && crate::api::allowed(conn, caller, "admin/users")
            .await
            .is_err()
    {
        return Ok(None);
    }
    Ok(Some(id))
}

/// `handleFhirProcessingResult`'s `500` for an internal error (`FH7.232`).
pub(crate) fn outcome_internal() -> Response {
    let text = format!("An internal error occurred (incident {})", incident());
    outcome(
        StatusCode::INTERNAL_SERVER_ERROR,
        "error",
        "exception",
        &text,
    )
}

#[cfg(test)]
mod tests {
    use super::{Day, db_date, openemr_code, patient_uuid, reference_uuid};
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
    fn references_of_another_kind_keep_their_last_part() {
        assert_eq!(
            reference_uuid("Practitioner/abc", "Practitioner", FHIR),
            Some("abc".to_owned())
        );
        assert_eq!(reference_uuid("Practitioner/abc", "Patient", FHIR), None);
        assert_eq!(reference_uuid("Practitioner", "Practitioner", FHIR), None);
    }
}
