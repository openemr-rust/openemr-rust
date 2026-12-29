//! Immunizations as OpenEMR's `ImmunizationService::search` reads them
//! (`src/Services/ImmunizationService.php`, `AP6.77`, `AP6.78`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::{Bind, objects};

/// A date or time as PHP's `date('c')` writes it in UTC.
macro_rules! iso {
    ($column:literal) => {
        concat!(
            "to_char(i.",
            $column,
            ", 'YYYY-MM-DD\"T\"HH24:MI:SS\"+00:00\"') AS ",
            $column
        )
    };
}

const SELECT: &str = concat!(
    "SELECT i.id, i.uuid::text AS uuid, pd.uuid::text AS puuid, ",
    iso!("administered_date"),
    ", i.cvx_code, cvx.code_text AS cvx_code_text, i.manufacturer, i.lot_number, \
       i.added_erroneously, i.administered_by_id, i.administered_by, ",
    iso!("education_date"),
    ", i.note, ",
    iso!("create_date"),
    ", to_char(i.update_date, 'YYYY-MM-DD HH24:MI:SS') AS update_date, \
       coalesce(i.amount_administered, 0) AS amount_administered, i.amount_administered_unit, \
       dose_unit.title AS amount_administered_unit_title, ",
    iso!("expiration_date"),
    ", i.route, i.administration_site, site.title AS site_display, site.notes AS site_code, \
       i.completion_status, i.reason_code, i.refusal_reason, \
       refusal.codes AS refusal_reason_codes, refusal.notes AS refusal_reason_cdc_nip_code, \
       refusal.title AS refusal_reason_description, providers.uuid::text AS provider_uuid, \
       providers.npi AS provider_npi, providers.username AS provider_username, \
       coalesce((i.information_source COLLATE openemr_ci = 'new_immunization_record' \
           AND (i.administered_by IS NOT NULL OR i.administered_by_id IS NOT NULL)) \
         OR i.information_source COLLATE openemr_ci IN \
           ('other_provider', 'birth_certificate', 'school_record', 'public_agency'), false) \
         AS \"primarySource\", \
       enc.euuid::text AS euuid, enc.facility_uuid::text AS facility_uuid, \
       enc.facility_location_uuid::text AS facility_location_uuid \
     FROM immunizations i \
     LEFT JOIN patient_data pd ON i.patient_id = pd.pid \
     LEFT JOIN code_types cvx_type ON cvx_type.ct_key COLLATE openemr_ci = 'CVX' \
     LEFT JOIN codes cvx ON cvx.code = i.cvx_code COLLATE openemr_ci AND cvx.code_type = cvx_type.ct_id \
     LEFT JOIN list_options site ON site.list_id COLLATE openemr_ci = 'immunization_administered_site' \
       AND site.option_id = i.administration_site COLLATE openemr_ci \
     LEFT JOIN list_options dose_unit ON dose_unit.list_id COLLATE openemr_ci = 'drug_units' \
       AND dose_unit.option_id = i.amount_administered_unit COLLATE openemr_ci \
     LEFT JOIN users providers ON i.administered_by_id = providers.id \
     LEFT JOIN list_options refusal ON refusal.list_id COLLATE openemr_ci = 'immunization_refusal_reason' \
       AND refusal.option_id = i.refusal_reason COLLATE openemr_ci \
     LEFT JOIN (SELECT fe.uuid AS euuid, fe.encounter AS eid, f.uuid AS facility_uuid, \
           m.uuid AS facility_location_uuid \
         FROM form_encounter fe \
         LEFT JOIN facility f ON fe.facility_id = f.id \
         LEFT JOIN uuid_mapping m ON f.uuid = m.target_uuid \
         WHERE m.resource COLLATE openemr_ci = 'Location') enc ON i.encounter_id = enc.eid"
);

/// The immunizations whose uuid is in every set of `ids` and whose patient
/// is in every set of `patients`, in `id` order.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    ids: &[Vec<Uuid>],
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = format!("{SELECT} WHERE TRUE");
    for set in ids {
        within(&mut query, &mut binds, &["i.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["pd.uuid"], set);
    }
    query.push_str(" ORDER BY i.id");
    objects(conn, query, binds).await
}

/// Every immunization, or the one with `uuid`, in `id` order.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn rows(
    conn: &mut PgConnection,
    uuid: Option<Uuid>,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut query = SELECT.to_owned();
    let mut binds = Vec::new();
    if let Some(uuid) = uuid {
        query.push_str(" WHERE i.uuid = $1");
        binds.push(Bind::Uuid(uuid));
    }
    query.push_str(" ORDER BY i.id");
    objects(conn, query, binds).await
}
