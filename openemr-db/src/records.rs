//! Rows of OpenEMR's tables as its services return them
//! (`BaseService::search`, `UuidRegistry`, `spec/api` `AP6.29`–).

use serde_json::{Map, Value};
use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

use crate::Error;
use crate::password::comb_uuid;

/// A table a service reads, by name. Only these are read, so a name never
/// comes from a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Table {
    /// `facility`.
    Facility,
}

impl Table {
    /// The table's name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Facility => "facility",
        }
    }
}

/// Give every row of `table` without a uuid (null or all zeros) a new
/// COMB uuid, recorded in `uuid_registry` as
/// `UuidRegistry::createMissingUuids` does; the number given.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn fill_missing_uuids(conn: &mut PgConnection, table: Table) -> Result<u64, Error> {
    let name = table.name();
    // Safe: `name` is one of [`Table`]'s constants.
    let ids: Vec<i64> = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT id::bigint FROM {name} WHERE uuid IS NULL OR uuid = '00000000-0000-0000-0000-000000000000' ORDER BY id"
    )))
    .fetch_all(&mut *conn)
    .await?;
    for id in &ids {
        let uuid = comb_uuid();
        sqlx::query(
            "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created) \
             VALUES ($1, $2, 'id', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
        )
        .bind(uuid)
        .bind(name)
        .execute(&mut *conn)
        .await?;
        sqlx::query(AssertSqlSafe(format!(
            "UPDATE {name} SET uuid = $1 WHERE id = $2"
        )))
        .bind(uuid)
        .bind(*id)
        .execute(&mut *conn)
        .await?;
    }
    Ok(ids.len() as u64)
}

/// What to select: rows whose columns, as text, equal values exactly (case
/// matters, as in OpenEMR's exact string search), and optionally one uuid.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// Column and value pairs, every one to hold. The columns MUST be the
    /// caller's own constants.
    pub equal: Vec<(&'static str, String)>,
    /// The row's `uuid`.
    pub uuid: Option<Uuid>,
}

/// The rows of `table` that `filter` selects, by `id`, each an object of
/// every column in table order: timestamps as `YYYY-MM-DD HH:MM:SS`, dates
/// as `YYYY-MM-DD`, uuids as text.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn rows(
    conn: &mut PgConnection,
    table: Table,
    filter: &Filter,
) -> Result<Vec<Map<String, Value>>, Error> {
    let name = table.name();
    let columns: Vec<(String, String)> = sqlx::query_as(
        "SELECT column_name::text, data_type::text FROM information_schema.columns \
          WHERE table_schema = current_schema() AND table_name = $1 ORDER BY ordinal_position",
    )
    .bind(name)
    .fetch_all(&mut *conn)
    .await?;
    let select: Vec<String> = columns
        .iter()
        .map(|(column, kind)| {
            let quoted = format!("\"{}\"", column.replace('"', "\"\""));
            match kind.as_str() {
                "timestamp without time zone" | "timestamp with time zone" => {
                    format!("to_char({quoted}, 'YYYY-MM-DD HH24:MI:SS') AS {quoted}")
                }
                "date" => format!("to_char({quoted}, 'YYYY-MM-DD') AS {quoted}"),
                "uuid" => format!("{quoted}::text AS {quoted}"),
                _ => quoted,
            }
        })
        .collect();
    let mut conditions = Vec::new();
    for (index, (column, _)) in filter.equal.iter().enumerate() {
        conditions.push(format!("\"{column}\"::text = ${}", index + 1));
    }
    if filter.uuid.is_some() {
        conditions.push(format!("uuid = ${}", filter.equal.len() + 1));
    }
    let condition = if conditions.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", conditions.join(" AND "))
    };
    let sql = format!(
        "SELECT row_to_json(r)::text FROM (SELECT {} FROM {name}{condition} ORDER BY id) r",
        select.join(", ")
    );
    // Safe: the table and filter columns are constants, the other column
    // names come from the catalogue and are quoted, and values are bound.
    let mut query = sqlx::query_scalar::<_, String>(AssertSqlSafe(sql));
    for (_, value) in &filter.equal {
        query = query.bind(value);
    }
    if let Some(uuid) = filter.uuid {
        query = query.bind(uuid);
    }
    let texts = query.fetch_all(&mut *conn).await?;
    Ok(texts
        .iter()
        .filter_map(|t| match serde_json::from_str(t) {
            Ok(Value::Object(map)) => Some(map),
            _ => None,
        })
        .collect())
}
