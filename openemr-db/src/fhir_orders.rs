//! Procedure orders as OpenEMR's `ProcedureService::search` reads them for
//! `ServiceRequest` (`src/Services/ProcedureService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::{Bind, objects};

const ORDERS: &str = "SELECT o.procedure_order_id::text AS id, o.uuid::text AS uuid, \
    p.uuid::text AS puuid, o.order_status, o.order_intent, o.order_priority, \
    o.procedure_order_type, o.performer_type, o.order_diagnosis, o.clinical_hx, \
    o.patient_instructions, e.uuid::text AS euuid, e.sensitivity, \
    to_char(o.date_ordered, 'YYYY-MM-DD HH24:MI:SS') AS date_ordered, \
    to_char(coalesce(o.scheduled_start, o.scheduled_date, o.date_collected), \
      'YYYY-MM-DD HH24:MI:SS') AS starts, \
    to_char(o.scheduled_end, 'YYYY-MM-DD HH24:MI:SS') AS ends, \
    CASE WHEN u.npi <> '' THEN u.uuid::text END AS provider_uuid, \
    CASE WHEN l.name <> '' THEN l.uuid::text END AS laboratory_uuid \
  FROM procedure_order o \
  JOIN patient_data p ON p.pid = o.patient_id \
  LEFT JOIN form_encounter e ON e.encounter = o.encounter_id AND e.pid = o.patient_id \
  LEFT JOIN users u ON u.id = o.provider_id \
  LEFT JOIN procedure_providers l ON l.ppid = o.lab_id \
  WHERE o.activity = 1 AND o.uuid IS NOT NULL";

const TESTS: &str = "SELECT c.procedure_code, c.procedure_name, c.diagnoses \
  FROM procedure_order_code c WHERE c.procedure_order_id = $1::bigint \
  ORDER BY c.procedure_order_seq";

const SPECIMENS: &str = "SELECT s.uuid::text AS uuid FROM procedure_specimen s \
  WHERE s.procedure_order_id = $1::bigint AND coalesce(s.deleted, 0) = 0 \
    AND s.uuid IS NOT NULL \
  ORDER BY s.procedure_specimen_id";

/// The orders whose uuid is in every set of `ids` and whose patient is in
/// every set of `patients`, by order id.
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
    let mut query = ORDERS.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["o.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY o.procedure_order_id");
    objects(conn, query, binds).await
}

/// What an order holds.
#[derive(Debug, Default)]
pub struct Parts {
    /// Its tests, in their order.
    pub tests: Vec<Map<String, Value>>,
    /// Its specimens.
    pub specimens: Vec<Map<String, Value>>,
}

/// The tests and specimens of the order numbered `order`.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn parts(conn: &mut PgConnection, order: &str) -> Result<Parts, Error> {
    let of = || vec![Bind::Text(order.to_owned())];
    Ok(Parts {
        tests: objects(conn, TESTS.to_owned(), of()).await?,
        specimens: objects(conn, SPECIMENS.to_owned(), of()).await?,
    })
}
