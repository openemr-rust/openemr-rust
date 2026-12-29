//! Practitioners' roles at facilities, as OpenEMR's
//! `PractitionerRoleService::search` reads them
//! (`src/Services/PractitionerRoleService.php`): a role is a
//! `facility_user_ids` row of `provider_id`, with the codes beside it. The
//! location is the facility's, not the user's own address.

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::{Bind, objects};

const ROLES: &str = "SELECT r.uuid::text AS uuid, u.uuid::text AS uuuid, \
    concat_ws(' ', nullif(u.fname, ''), nullif(u.mname, ''), nullif(u.lname, '')) AS user_name, \
    CASE WHEN u.active = 1 THEN 'yes' END AS active, f.uuid::text AS fuuid, \
    f.name AS facility_name, m.uuid::text AS luuid, role.code AS role_code, \
    role.title AS role_title, spec.code AS specialty_code, spec.title AS specialty_title, \
    u.phonew1, u.fax, u.email, u.url, \
    to_char(role.changed, 'YYYY-MM-DD HH24:MI:SS') AS role_last_updated, \
    to_char(greatest(r.last_updated, role.changed, spec.changed), 'YYYY-MM-DD HH24:MI:SS') \
      AS last_update \
  FROM facility_user_ids r \
  JOIN users u ON u.id = r.uid \
  JOIN facility f ON f.id = r.facility_id \
  LEFT JOIN uuid_mapping m ON m.target_uuid = f.uuid \
    AND m.resource COLLATE openemr_ci = 'Location' \
  LEFT JOIN LATERAL (SELECT c.field_value AS code, o.title, c.last_updated AS changed \
    FROM facility_user_ids c JOIN list_options o \
      ON o.list_id COLLATE openemr_ci = 'us-core-provider-role' \
      AND o.option_id COLLATE openemr_ci = c.field_value \
    WHERE c.uid = r.uid AND c.facility_id = r.facility_id \
      AND c.field_id COLLATE openemr_ci = 'role_code' AND c.field_value <> '' \
    ORDER BY c.id DESC LIMIT 1) role ON TRUE \
  LEFT JOIN LATERAL (SELECT c.field_value AS code, o.title, c.last_updated AS changed \
    FROM facility_user_ids c JOIN list_options o \
      ON o.list_id COLLATE openemr_ci = 'us-core-provider-specialty' \
      AND o.option_id COLLATE openemr_ci = c.field_value \
    WHERE c.uid = r.uid AND c.facility_id = r.facility_id \
      AND c.field_id COLLATE openemr_ci = 'specialty_code' \
    ORDER BY c.id DESC LIMIT 1) spec ON TRUE \
  WHERE r.field_id COLLATE openemr_ci = 'provider_id' AND r.uuid IS NOT NULL";

/// The roles whose uuid is in every set of `ids`, whose user is in every set
/// of `practitioners` and whose specialty is in every list of `specialties`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    ids: &[Vec<Uuid>],
    practitioners: &[Vec<Uuid>],
    specialties: &[Vec<String>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = ROLES.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["r.uuid"], set);
    }
    for set in practitioners {
        within(&mut query, &mut binds, &["u.uuid"], set);
    }
    for codes in specialties {
        let mut any = vec!["FALSE".to_owned()];
        for code in codes {
            binds.push(Bind::Text(code.clone()));
            any.push(format!("spec.code COLLATE openemr_ci = ${}", binds.len()));
        }
        query.push_str(" AND (");
        query.push_str(&any.join(" OR "));
        query.push(')');
    }
    query.push_str(" ORDER BY r.id");
    objects(conn, query, binds).await
}
