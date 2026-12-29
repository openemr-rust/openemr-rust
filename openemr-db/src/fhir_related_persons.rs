//! Related persons as OpenEMR's
//! `ContactRelationService::searchPatientRelationships` reads them
//! (`src/Services/ContactRelationService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::{Bind, objects};

/// A relationship that has not ended.
macro_rules! current {
    () => {
        "(coalesce(r.active, 0) = 1 AND (r.end_date IS NULL OR r.end_date > LOCALTIMESTAMP))"
    };
}

const RELATIONS: &str = concat!(
    "SELECT DISTINCT ON (s.id) s.id::text AS id, s.uuid::text AS uuid, s.title, s.first_name, \
       s.middle_name, s.last_name, p.uuid::text AS puuid, \
       coalesce(o.option_id, r.relationship) AS relationship, o.title AS relation_title, \
       CASE WHEN ",
    current!(),
    " THEN 'yes' END AS current, \
       to_char(r.updated_date, 'YYYY-MM-DD HH24:MI:SS') AS date_updated \
     FROM contact_relation r \
     JOIN contact w ON w.id = r.contact_id AND w.foreign_table_name COLLATE openemr_ci = 'patient_data' \
     JOIN patient_data p ON p.pid = w.foreign_id \
     JOIN person s ON r.target_table COLLATE openemr_ci = 'person' AND s.id = r.target_id \
     LEFT JOIN list_options o ON o.list_id COLLATE openemr_ci = 'related_person_relationship' \
       AND o.option_id COLLATE openemr_ci = r.relationship \
     WHERE s.uuid IS NOT NULL"
);

const TELECOMS: &str = "SELECT t.system, t.use, t.value \
  FROM contact c JOIN contact_telecom t ON t.contact_id = c.id \
  WHERE c.foreign_table_name COLLATE openemr_ci = 'person' AND c.foreign_id::text = $1 \
    AND coalesce(t.status, '') COLLATE openemr_ci <> 'I' \
    AND (t.period_end IS NULL OR t.period_end > LOCALTIMESTAMP) \
  ORDER BY t.id";

const ADDRESSES: &str = "SELECT x.type, x.use, a.line1, a.line2, a.city, a.state, \
    a.zip AS postal_code, a.country, \
    to_char(x.period_start, 'YYYY-MM-DD HH24:MI:SS') AS period_start, \
    to_char(x.period_end, 'YYYY-MM-DD HH24:MI:SS') AS period_end \
  FROM contact c JOIN contact_address x ON x.contact_id = c.id \
    JOIN addresses a ON a.id = x.address_id \
  WHERE c.foreign_table_name COLLATE openemr_ci = 'person' AND c.foreign_id::text = $1 \
    AND coalesce(x.status, '') COLLATE openemr_ci <> 'I' \
  ORDER BY x.id";

/// One relationship of each person whose uuid is in every set of `ids` and
/// who is related to a patient in every set of `patients`, by person id.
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
    let mut query = RELATIONS.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["s.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    // The current relationship first, else the oldest (`FH7.109`).
    query.push_str(concat!(" ORDER BY s.id, ", current!(), " DESC, r.id"));
    objects(conn, query, binds).await
}

/// How a person is reached.
#[derive(Debug, Default)]
pub struct Reached {
    /// Telephones and the like.
    pub telecoms: Vec<Map<String, Value>>,
    /// Addresses.
    pub addresses: Vec<Map<String, Value>>,
}

/// The telecoms and addresses of the person numbered `person`.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn reached(conn: &mut PgConnection, person: &str) -> Result<Reached, Error> {
    let of = || vec![Bind::Text(person.to_owned())];
    Ok(Reached {
        telecoms: objects(conn, TELECOMS.to_owned(), of()).await?,
        addresses: objects(conn, ADDRESSES.to_owned(), of()).await?,
    })
}
