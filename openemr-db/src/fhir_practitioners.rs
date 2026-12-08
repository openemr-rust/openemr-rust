//! Practitioners as OpenEMR's `PractitionerService::search` reads them.

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

const SELECT: &str = "SELECT u.uuid::text AS uuid, u.active::text AS active, u.title, u.fname, \
    u.mname, u.lname, u.npi, u.street, u.zip, u.city, u.state, u.country_code, u.phone, \
    u.phonew1, u.phonecell, u.email, \
    to_char(u.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS last_updated \
  FROM users u \
  WHERE u.npi IS NOT NULL AND u.npi <> '' AND u.uuid IS NOT NULL \
    AND (coalesce(u.username, '') <> '' \
      OR u.abook_type IN ('ord_lab', 'spe', 'external_provider'))";

/// The practitioners whose uuid is in every set of `ids`, in `users` id
/// order.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    ids: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = SELECT.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["u.uuid"], set);
    }
    query.push_str(" ORDER BY u.id");
    objects(conn, query, binds).await
}
