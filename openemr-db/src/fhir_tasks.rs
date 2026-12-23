//! Tasks as OpenEMR's `TaskService::search` reads them
//! (`src/Services/TaskService.php`): the `task` table with its `task_input`
//! and `task_output` rows.

use std::fmt::Write as _;

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::{Bind, objects};

const TASKS: &str = "SELECT t.id::text AS id, t.uuid::text AS uuid, t.status, t.status_reason, \
    t.business_status, t.intent, t.priority, t.code, t.code_system, t.description, \
    p.uuid::text AS puuid, t.focus_type, t.focus_uuid::text AS focus_uuid, t.owner_type, \
    t.owner_uuid::text AS owner_uuid, t.requester_type, t.requester_uuid::text AS requester_uuid, \
    t.part_of_uuid::text AS part_of_uuid, t.version::text AS version, \
    to_char(t.authored_on, 'YYYY-MM-DD HH24:MI:SS') AS authored_on, \
    to_char(t.last_modified, 'YYYY-MM-DD HH24:MI:SS') AS last_modified \
  FROM task t LEFT JOIN patient_data p ON p.pid = t.patient_id \
  WHERE t.uuid IS NOT NULL";

/// A reference searched for: the type, when given, and the uuid.
pub type Referenced = (Option<String>, Uuid);

/// What to find: every set is one that a task must meet.
#[derive(Debug, Default)]
pub struct Search {
    /// The task's uuid.
    pub ids: Vec<Vec<Uuid>>,
    /// The patient's uuid.
    pub patients: Vec<Vec<Uuid>>,
    /// The `status`, any of.
    pub statuses: Vec<Vec<String>>,
    /// The `code`, any of.
    pub codes: Vec<Vec<String>>,
    /// The focus, owner, requester and parent, by column, with the type if given.
    pub references: Vec<(&'static str, Vec<Referenced>)>,
}

/// The tasks `search` finds, in `task` id order, each with its `inputs` and
/// `outputs` as arrays of rows.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn search(
    conn: &mut PgConnection,
    search: &Search,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = TASKS.to_owned();
    for set in &search.ids {
        within(&mut query, &mut binds, &["t.uuid"], set);
    }
    for set in &search.patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    for (column, values) in [("t.status", &search.statuses), ("t.code", &search.codes)] {
        for any in values {
            let mut options = vec!["FALSE".to_owned()];
            for value in any {
                binds.push(Bind::Text(value.clone()));
                options.push(format!("{column} = ${}", binds.len()));
            }
            query.push_str(" AND (");
            query.push_str(&options.join(" OR "));
            query.push(')');
        }
    }
    for (prefix, any) in &search.references {
        let mut options = vec!["FALSE".to_owned()];
        for (kind, uuid) in any {
            binds.push(Bind::Text(uuid.to_string()));
            let mut test = format!("t.{prefix}_uuid::text = ${}", binds.len());
            if let (Some(kind), true) = (kind, *prefix != "part_of") {
                binds.push(Bind::Text(kind.clone()));
                let _ = write!(test, " AND t.{prefix}_type = ${}", binds.len());
            }
            options.push(format!("({test})"));
        }
        query.push_str(" AND (");
        query.push_str(&options.join(" OR "));
        query.push(')');
    }
    query.push_str(" ORDER BY t.id");
    let mut tasks = objects(conn, query, binds).await?;
    for task in &mut tasks {
        let id = task
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("0")
            .to_owned();
        for (member, table) in [("inputs", "task_input"), ("outputs", "task_output")] {
            let rows = parameters(conn, table, &id).await?;
            task.insert(
                member.to_owned(),
                Value::Array(rows.into_iter().map(Value::Object).collect()),
            );
        }
    }
    Ok(tasks)
}

async fn parameters(
    conn: &mut PgConnection,
    table: &str,
    id: &str,
) -> Result<Vec<Map<String, Value>>, Error> {
    // `table` is one of two constants, and `id` a number from the database.
    let number: i64 = id.parse().unwrap_or(0);
    let query = format!(
        "SELECT type_system, type_code, type_display, type_text, value_element, value_type, \
           value_uuid::text AS value_uuid, value_system, value_code, value_display, value_text \
         FROM {table} WHERE task_id = {number} ORDER BY seq, id"
    );
    objects(conn, query, Vec::new()).await
}
