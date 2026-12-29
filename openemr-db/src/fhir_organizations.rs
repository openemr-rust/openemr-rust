//! Organizations as OpenEMR's four organization services read them
//! (`src/Services/FHIR/Organization/`), each with the same columns.

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

/// Where an organization is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// `facility`.
    Facility,
    /// `insurance_companies`.
    Insurer,
    /// `procedure_providers`.
    Laboratory,
    /// An address book organization in `users`.
    AddressBook,
}

/// The sources, in the order their organizations are listed.
pub const SOURCES: [Source; 4] = [
    Source::Facility,
    Source::Insurer,
    Source::Laboratory,
    Source::AddressBook,
];

const FACILITY: &str = "SELECT t.uuid::text AS uuid, t.name, '1' AS active, \
    t.facility_npi AS npi, t.domain_identifier AS clia, t.phone, t.fax, t.email, \
    t.street AS line1, t.city, t.state, t.postal_code, t.country_code AS country, \
    to_char(t.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS last_updated \
  FROM facility t \
  WHERE (coalesce(t.name, '') <> '' OR coalesce(t.domain_identifier, '') <> '' \
    OR coalesce(t.facility_npi, '') <> '')";

const INSURER: &str = "SELECT t.uuid::text AS uuid, t.name, \
    CASE WHEN t.inactive = 0 THEN '1' ELSE '0' END AS active, t.cms_id, t.alt_cms_id, \
    CASE WHEN w.id IS NOT NULL THEN concat(coalesce(w.country_code::text, ''), \
      coalesce(w.area_code::text, ''), coalesce(w.prefix::text, ''), w.number::text) END AS phone, \
    CASE WHEN f.id IS NOT NULL THEN concat(coalesce(f.country_code::text, ''), \
      coalesce(f.area_code::text, ''), coalesce(f.prefix::text, ''), f.number::text) END AS fax, \
    a.line1, a.line2, a.city, a.state, a.zip AS postal_code, a.country, \
    to_char(t.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS last_updated \
  FROM insurance_companies t \
  LEFT JOIN addresses a ON t.id = a.foreign_id \
  LEFT JOIN phone_numbers w ON t.id = w.foreign_id AND w.number IS NOT NULL AND w.type = 2 \
  LEFT JOIN phone_numbers f ON t.id = f.foreign_id AND f.number IS NOT NULL AND f.type = 5 \
  WHERE (coalesce(t.name, '') <> '' OR coalesce(t.cms_id, '') <> '' \
    OR coalesce(t.alt_cms_id, '') <> '')";

const LABORATORY: &str = "SELECT t.uuid::text AS uuid, t.name, t.active::text AS active, t.npi, \
    to_char(t.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS last_updated \
  FROM procedure_providers t \
  WHERE coalesce(t.name, '') <> ''";

const ADDRESS_BOOK: &str = "SELECT t.uuid::text AS uuid, \
    coalesce(nullif(trim(t.organization), ''), \
      nullif(trim(concat_ws(' ', t.fname, t.lname)), '')) AS name, \
    t.active::text AS active, t.npi, t.email, t.url, \
    coalesce(nullif(trim(t.phonew1), ''), nullif(trim(t.phone), '')) AS phone, t.fax, \
    t.street AS line1, t.streetb AS line2, t.city, t.state, t.zip AS postal_code, \
    to_char(t.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS last_updated \
  FROM users t \
  WHERE t.abook_type COLLATE openemr_ci = 'external_org' AND coalesce(t.username, '') = '' \
    AND coalesce(nullif(trim(t.organization), ''), \
      nullif(trim(concat_ws(' ', t.fname, t.lname)), '')) IS NOT NULL";

/// The organizations of `source` whose uuid is in every set of `ids`, by the
/// table's key, each once.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    source: Source,
    ids: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let (select, order) = match source {
        Source::Facility => (FACILITY, " ORDER BY t.id"),
        Source::Insurer => (INSURER, " ORDER BY t.id, a.id, w.id, f.id"),
        Source::Laboratory => (LABORATORY, " ORDER BY t.ppid"),
        Source::AddressBook => (ADDRESS_BOOK, " ORDER BY t.id"),
    };
    let mut binds = Vec::new();
    let mut query = format!("{select} AND t.uuid IS NOT NULL");
    for set in ids {
        within(&mut query, &mut binds, &["t.uuid"], set);
    }
    query.push_str(order);
    let mut rows = objects(conn, query, binds).await?;
    // An insurer with several addresses or numbers has a row for each.
    rows.dedup_by(|later, first| later.get("uuid") == first.get("uuid"));
    Ok(rows)
}
