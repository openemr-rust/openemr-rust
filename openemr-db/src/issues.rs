//! A patient's medications, surgeries and dental issues as OpenEMR's
//! `ListService` reads and writes them (`src/Services/ListService.php`).

use serde_json::{Map, Value};
use sqlx::{AssertSqlSafe, PgConnection};

use crate::Error;
use crate::records::{self, Bind, Table, columns, objects, stored};

/// The `lists` rows of the patient `pid` and `kind` (MySQL's reading of
/// the path's text as a number), newest `date` first, `id` only when given:
/// every column in table order.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn rows(
    conn: &mut PgConnection,
    pid: f64,
    kind: &str,
    id: Option<f64>,
) -> Result<Vec<Map<String, Value>>, Error> {
    let select = columns(conn, Table::Lists).await?;
    let mut binds = vec![Bind::Float(pid), Bind::Text(kind.to_owned())];
    let mut sql = format!(
        "SELECT {} FROM lists t WHERE t.pid = $1 AND t.type = $2",
        select.join(", ")
    );
    if let Some(id) = id {
        binds.push(Bind::Float(id));
        sql.push_str(" AND t.id = $3");
    }
    sql.push_str(" ORDER BY t.date DESC NULLS LAST, t.id DESC");
    objects(conn, sql, binds).await
}

/// `ListService::insert`: a row of `kind` for the patient `pid` (the
/// path's text), dated now, active, with `title`, `begdate`, `enddate` and
/// `diagnosis`, a new uuid and its `uuid_registry` row; its id.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn insert(
    conn: &mut PgConnection,
    pid: &str,
    kind: &str,
    now: String,
    fields: [Option<String>; 4],
) -> Result<i64, Error> {
    let [title, begdate, enddate, diagnosis] = fields;
    let values = [
        ("date", Some(now)),
        ("activity", Some("1".to_owned())),
        ("pid", Some(pid.to_owned())),
        ("type", Some(kind.to_owned())),
        ("title", title),
        ("begdate", begdate),
        ("enddate", enddate),
        ("diagnosis", diagnosis),
    ];
    Ok(records::insert(conn, Table::Lists, &values).await?.0)
}

/// `ListService::update`: when a row `id` of the patient `pid` and `kind`
/// exists, set its `title`, `begdate`, `enddate` and `diagnosis`; whether
/// it did.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn update(
    conn: &mut PgConnection,
    (pid, kind, id): (f64, &str, f64),
    fields: [Option<String>; 4],
) -> Result<bool, Error> {
    let found: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM lists WHERE id = $1 AND pid = $2 AND type = $3)",
    )
    .bind(id)
    .bind(pid)
    .bind(kind)
    .fetch_one(&mut *conn)
    .await?;
    if !found {
        return Ok(false);
    }
    let mut sets = Vec::new();
    for (index, column) in ["title", "begdate", "enddate", "diagnosis"]
        .iter()
        .enumerate()
    {
        sets.push(format!(
            "{column} = {}",
            stored(conn, Table::Lists, column, index + 4).await?
        ));
    }
    // Safe: the columns are constants; values are bound.
    let sql = format!(
        "UPDATE lists SET {} WHERE id = $1 AND pid = $2 AND type = $3",
        sets.join(", ")
    );
    let mut query = sqlx::query(AssertSqlSafe(sql))
        .bind(id)
        .bind(pid)
        .bind(kind);
    for value in fields {
        query = query.bind(value);
    }
    query.execute(&mut *conn).await?;
    Ok(true)
}

/// `ListService::delete`: the row `id` of the patient `pid` and `kind`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn delete(conn: &mut PgConnection, pid: f64, kind: &str, id: f64) -> Result<(), Error> {
    sqlx::query("DELETE FROM lists WHERE pid = $1 AND id = $2 AND type = $3")
        .bind(pid)
        .bind(id)
        .bind(kind)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
