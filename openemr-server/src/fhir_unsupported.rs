//! The FHIR writes OpenEMR 8.6.0 declines (`spec/fhir` `FH7.286`):
//! `RestControllerHelper::fhirWriteNotImplemented`
//! (`src/RestControllers/RestControllerHelper.php`), routed in
//! `apis/routes/_rest_routes_fhir_r4_us_core_3_1_0.inc.php`.

use axum::http::StatusCode;
use axum::response::Response;

use crate::fhir_write::outcome;

/// Each declined write: method, route, and OpenEMR's reason.
pub(crate) const DECLINED: [(&str, &str, &str); 14] = [
    (
        "POST",
        "/fhir/Group",
        "FHIR Group is a computed aggregation in OpenEMR (e.g. patients-by-provider); it has no persistent storage and cannot be written directly.",
    ),
    (
        "PUT",
        "/fhir/Group/:uuid",
        "FHIR Group is a computed aggregation in OpenEMR (e.g. patients-by-provider); it has no persistent storage and cannot be written directly.",
    ),
    (
        "POST",
        "/fhir/Location",
        "FHIR Location is a virtual projection over patient_data/users/facility in OpenEMR; writes are not supported. Create the underlying Patient, Practitioner, or Organization instead.",
    ),
    (
        "PUT",
        "/fhir/Location/:uuid",
        "FHIR Location is a virtual projection over patient_data/users/facility in OpenEMR; writes are not supported. Update the underlying Patient, Practitioner, or Organization instead.",
    ),
    (
        "POST",
        "/fhir/DiagnosticReport",
        "FHIR DiagnosticReport writes are not yet supported. The OpenEMR read path federates Laboratory and ClinicalNotes sub-services; writing requires choosing a target sub-service per request (typically via category code) which is being designed in a follow-up PR.",
    ),
    (
        "PUT",
        "/fhir/DiagnosticReport/:uuid",
        "FHIR DiagnosticReport writes are not yet supported. See POST /fhir/DiagnosticReport for the rationale.",
    ),
    (
        "POST",
        "/fhir/DocumentReference",
        "FHIR DocumentReference writes are not yet supported. The OpenEMR read path federates three sub-services (clinical notes, patient documents, advance care directives); writing requires routing per sub-service which is being designed in a follow-up PR. The existing $docref operation remains available.",
    ),
    (
        "PUT",
        "/fhir/DocumentReference/:uuid",
        "FHIR DocumentReference writes are not yet supported. See POST /fhir/DocumentReference for the rationale.",
    ),
    (
        "POST",
        "/fhir/MedicationDispense",
        "FHIR MedicationDispense writes are not yet supported. Pharmacy dispensary persistence in OpenEMR varies by deployment (drug_inventory, pharmacy module, external dispensary integrations); writing needs a per-deployment design that is being scoped in a follow-up PR.",
    ),
    (
        "PUT",
        "/fhir/MedicationDispense/:uuid",
        "FHIR MedicationDispense writes are not yet supported. See POST /fhir/MedicationDispense for the rationale.",
    ),
    (
        "POST",
        "/fhir/Procedure",
        "FHIR Procedure writes are not yet supported. The OpenEMR read path federates clinical procedures (procedure_order/procedure_order_code) with surgery procedures; writing overlaps with ServiceRequest writes already provided. Use POST /fhir/ServiceRequest with intent=order for procedure orders; standalone Procedure writes are being designed in a follow-up PR.",
    ),
    (
        "PUT",
        "/fhir/Procedure/:uuid",
        "FHIR Procedure writes are not yet supported. See POST /fhir/Procedure for the rationale.",
    ),
    (
        "POST",
        "/fhir/Provenance",
        "FHIR Provenance is a derived audit-trail resource; it is synthesized from other domain resources and cannot be written directly.",
    ),
    (
        "PUT",
        "/fhir/Provenance/:uuid",
        "FHIR Provenance is a derived audit-trail resource; it is synthesized from other domain resources and cannot be written directly.",
    ),
];

/// The `405` `OperationOutcome` `not-supported` for a write OpenEMR
/// declines; `None` for any other route.
pub(crate) fn declined(method: &str, pattern: &str) -> Option<Response> {
    DECLINED
        .iter()
        .find(|(m, p, _)| *m == method && *p == pattern)
        .map(|(_, _, reason)| {
            outcome(
                StatusCode::METHOD_NOT_ALLOWED,
                "error",
                "not-supported",
                reason,
            )
        })
}

#[cfg(test)]
mod tests {
    use super::declined;
    use axum::http::StatusCode;

    #[test]
    fn only_the_declined_writes_are_declined() {
        let answer = declined("PUT", "/fhir/Provenance/:uuid").expect("declined");
        assert_eq!(answer.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert!(declined("GET", "/fhir/Provenance/:uuid").is_none());
        assert!(declined("POST", "/fhir/Patient").is_none());
    }
}
