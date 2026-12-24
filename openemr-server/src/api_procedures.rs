//! The standard API's procedure routes (`AP6.85`, `AP6.86`), as
//! OpenEMR's `ProcedureRestController` answers them
//! (`src/RestControllers/ProcedureRestController.php`).

use axum::http::StatusCode;
use axum::response::Response;
use openemr_db::procedures;
use openemr_db::records::{self, Table};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api_patients::paged_links;
use crate::api_records::{processing, query_parameters, with_site};
use crate::api_sensitivity::Sight;

type Row = Map<String, Value>;

/// The tables whose missing uuids a procedure read fills.
const FILLED: [Table; 7] = [
    Table::ProcedureOrders,
    Table::ProcedureReports,
    Table::ProcedureResults,
    Table::ProcedureProviders,
    Table::PatientData,
    Table::FormEncounter,
    Table::Users,
];

/// The members of a code, a report and a result that the list answers.
const LISTED_CODE: [&str; 5] = [
    "procedure_order_seq",
    "procedure_code",
    "procedure_name",
    "procedure_order_title",
    "diagnoses",
];
const LISTED_REPORT: [&str; 6] = [
    "procedure_report_id",
    "procedure_order_seq",
    "report_uuid",
    "date_report",
    "report_notes",
    "results",
];
const LISTED_RESULT: [&str; 8] = [
    "result_uuid",
    "result_status",
    "result_code",
    "result_text",
    "date",
    "facility",
    "units",
    "result",
];

/// PHP's `empty` of a column's value.
fn is_empty(value: Option<&Value>) -> bool {
    match value {
        Some(Value::String(text)) => text.is_empty() || text == "0",
        Some(Value::Number(n)) => n.as_i64() == Some(0),
        Some(Value::Array(list)) => list.is_empty(),
        _ => true,
    }
}

/// `addDiagnosis`: a non-empty `type:code;…` text becomes a list of its
/// parts; anything else is kept.
fn split_diagnoses(row: &mut Row, name: &str) {
    if is_empty(row.get(name)) {
        return;
    }
    if let Some(Value::String(text)) = row.get(name) {
        let parts = text
            .split(';')
            .map(|one| json!(one.split(':').collect::<Vec<_>>()))
            .collect();
        row.insert(name.to_owned(), Value::Array(parts));
    }
}

fn copy(from: &Row, to: &mut Row, names: &[&str]) {
    for name in names {
        let value = from.get(*name).cloned().unwrap_or(Value::Null);
        to.insert((*name).to_owned(), value);
    }
}

fn only(row: &Row, names: &[&str]) -> Row {
    let mut kept = Row::new();
    copy(row, &mut kept, names);
    kept
}

fn id_of(row: &Row, name: &str) -> i64 {
    row.get(name).and_then(Value::as_i64).unwrap_or_default()
}

/// `row` with its uuid also under `name`.
fn named_uuid(mut row: Row, name: &str) -> Row {
    let uuid = row.get("uuid").cloned().unwrap_or(Value::Null);
    row.insert(name.to_owned(), uuid);
    row
}

/// The reports of an order, each with its results.
async fn reports_of(conn: &mut PgConnection, order: i64) -> Result<Vec<Row>, openemr_db::Error> {
    let mut reports = Vec::new();
    for report in procedures::reports(conn, order).await? {
        let mut report = named_uuid(report, "report_uuid");
        let results: Vec<Value> = procedures::results(conn, id_of(&report, "procedure_report_id"))
            .await?
            .into_iter()
            .map(|result| Value::Object(named_uuid(result, "result_uuid")))
            .collect();
        report.insert("results".to_owned(), Value::Array(results));
        reports.push(report);
    }
    Ok(reports)
}

/// The first result of the first report.
fn first_result(reports: &[Row]) -> Option<&Row> {
    reports.first()?.get("results")?.get(0)?.as_object()
}

/// An order as the list answers it (`AP6.85`): the order's own numbers as
/// text (`AP6.29`), its codes' diagnoses as stored.
async fn listed(conn: &mut PgConnection, order: Row) -> Result<Value, openemr_db::Error> {
    let id = id_of(&order, "procedure_order_id");
    let mut row: Row = order
        .into_iter()
        .map(|(name, value)| match value {
            Value::Number(n) => (name, Value::String(n.to_string())),
            other => (name, other),
        })
        .collect();
    row = named_uuid(row, "order_uuid");
    split_diagnoses(&mut row, "order_diagnosis");
    let codes: Vec<Row> = procedures::codes(conn, id)
        .await?
        .iter()
        .map(|code| only(code, &LISTED_CODE))
        .collect();
    if let Some(first) = codes.first() {
        copy(first, &mut row, &LISTED_CODE[1..4]);
        let mut first = first.clone();
        if !is_empty(first.get("diagnoses")) {
            split_diagnoses(&mut first, "diagnoses");
            copy(&first, &mut row, &["diagnoses"]);
        }
    }
    let mut reports = reports_of(conn, id).await?;
    for report in &mut reports {
        if let Some(Value::Array(results)) = report.get_mut("results") {
            for result in results {
                if let Value::Object(full) = result {
                    *full = only(full, &LISTED_RESULT);
                }
            }
        }
        *report = only(report, &LISTED_REPORT);
    }
    if let Some(first) = first_result(&reports) {
        copy(first, &mut row, &LISTED_RESULT);
    }
    row.insert("order_codes".to_owned(), json!(codes));
    row.insert("reports".to_owned(), json!(reports));
    Ok(Value::Object(row))
}

/// An order as it is read alone (`AP6.86`): every column of its codes,
/// reports and results.
async fn detailed(conn: &mut PgConnection, order: Row) -> Result<Value, openemr_db::Error> {
    let id = id_of(&order, "procedure_order_id");
    let mut row = named_uuid(order, "order_uuid");
    split_diagnoses(&mut row, "order_diagnosis");
    let mut codes = procedures::codes(conn, id).await?;
    for code in &mut codes {
        split_diagnoses(code, "diagnoses");
    }
    if let Some(first) = codes.first() {
        copy(first, &mut row, &LISTED_CODE[1..]);
    }
    let reports = reports_of(conn, id).await?;
    if let Some(first) = first_result(&reports) {
        copy(first, &mut row, &LISTED_RESULT[..4]);
    }
    row.insert("order_codes".to_owned(), json!(codes));
    row.insert("reports".to_owned(), json!(reports));
    Ok(Value::Object(row))
}

async fn fill(conn: &mut PgConnection) -> Result<(), openemr_db::Error> {
    for table in FILLED {
        records::fill_missing_uuids(conn, table).await?;
    }
    Ok(())
}

/// `GET /api/procedure` (`AP6.85`): every active order of a visit the user
/// may see (`AP6.138`). `base` is the
/// site address and the request's path; the query selects nothing and
/// appears only in the links.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    username: &str,
    (base, site, raw_query): (&str, &str, Option<&str>),
) -> Result<Response, openemr_db::Error> {
    fill(conn).await?;
    let parameters = with_site(query_parameters(raw_query), site);
    let mut data = Vec::new();
    let orders = procedures::orders(conn, None).await?;
    for order in Sight::of(username).seen(conn, orders, "euuid").await? {
        data.push(listed(conn, order).await?);
    }
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Array(data),
        paged_links(base, &parameters, (0, 0, false)),
    ))
}

/// `GET /api/procedure/:uuid` (`AP6.86`).
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn one(
    conn: &mut PgConnection,
    username: &str,
    uuid: &str,
) -> Result<Response, openemr_db::Error> {
    fill(conn).await?;
    let known = match Uuid::parse_str(uuid) {
        Ok(parsed) => records::uuid_exists(conn, Table::ProcedureOrders, parsed)
            .await?
            .then_some(parsed),
        Err(_) => None,
    };
    let Some(known) = known else {
        return Ok(processing(
            StatusCode::BAD_REQUEST,
            json!({"uuid": {"invalid or nonexisting value": format!(" value {uuid}")}}),
            json!([]),
            json!([]),
        ));
    };
    let orders = procedures::orders(conn, Some(known)).await?;
    let orders = Sight::of(username).seen(conn, orders, "euuid").await?;
    Ok(match orders.into_iter().next() {
        Some(order) => {
            let order = detailed(conn, order).await?;
            processing(StatusCode::OK, json!([]), order, json!([]))
        }
        None => processing(StatusCode::NOT_FOUND, json!([]), json!([]), json!([])),
    })
}
