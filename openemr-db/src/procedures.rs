//! Procedure orders as OpenEMR's `ProcedureService::getAll` and `getOne`
//! read them (`src/Services/ProcedureService.php`, `AP6.85`, `AP6.86`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::records::{Bind, Table, columns, objects};

const ORDERS: &str = "SELECT o.uuid::text AS uuid, o.procedure_order_id, o.provider_id, \
       o.patient_id, o.encounter_id, \
       to_char(o.date_ordered, 'YYYY-MM-DD HH24:MI:SS') AS date_ordered, o.order_status, \
       o.order_priority, o.order_diagnosis, o.activity, o.control_id, o.lab_id, o.clinical_hx, \
       o.patient_instructions, p.uuid::text AS puuid, e.uuid::text AS euuid, \
       u.uuid::text AS pruuid, l.uuid::text AS lab_uuid, l.name AS lab_name \
     FROM procedure_order o \
     LEFT JOIN patient_data p ON p.pid = o.patient_id \
     LEFT JOIN form_encounter e ON e.encounter = o.encounter_id \
     LEFT JOIN users u ON u.id = o.provider_id \
     LEFT JOIN procedure_providers l ON l.ppid = o.lab_id \
     WHERE o.activity = 1";

/// The active orders, newest first and undated last, or the one with
/// `uuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn orders(
    conn: &mut PgConnection,
    uuid: Option<Uuid>,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut query = ORDERS.to_owned();
    let mut binds = Vec::new();
    if let Some(uuid) = uuid {
        query.push_str(" AND o.uuid = $1");
        binds.push(Bind::Uuid(uuid));
    }
    query.push_str(" ORDER BY o.date_ordered DESC NULLS LAST, o.procedure_order_id");
    objects(conn, query, binds).await
}

/// Every column of the rows of `table` whose `key` is `id`, in `order`.
async fn children(
    conn: &mut PgConnection,
    table: Table,
    (key, order): (&'static str, &'static str),
    id: i64,
) -> Result<Vec<Map<String, Value>>, Error> {
    let select = columns(conn, table).await?;
    let query = format!(
        "SELECT {} FROM {} t WHERE t.{key} = $1 ORDER BY {order}",
        select.join(", "),
        table.name()
    );
    objects(conn, query, vec![Bind::Int(id)]).await
}

/// The codes of the order `order`, by sequence.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn codes(conn: &mut PgConnection, order: i64) -> Result<Vec<Map<String, Value>>, Error> {
    let sorted = ("procedure_order_id", "t.procedure_order_seq");
    children(conn, Table::ProcedureCodes, sorted, order).await
}

/// The reports of the order `order`, by sequence and then newest first.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn reports(
    conn: &mut PgConnection,
    order: i64,
) -> Result<Vec<Map<String, Value>>, Error> {
    let sorted = (
        "procedure_order_id",
        "t.procedure_order_seq, t.date_report DESC NULLS LAST, t.procedure_report_id",
    );
    children(conn, Table::ProcedureReports, sorted, order).await
}

/// The results of the report `report`, oldest row first.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn results(
    conn: &mut PgConnection,
    report: i64,
) -> Result<Vec<Map<String, Value>>, Error> {
    let sorted = ("procedure_report_id", "t.procedure_result_id");
    children(conn, Table::ProcedureResults, sorted, report).await
}
