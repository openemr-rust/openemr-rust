//! Value sets from the lists, as OpenEMR's `ListService` and
//! `AppointmentService` read them: a list named in `lists` that has options,
//! and the calendar's categories.

use serde_json::{Map, Value};
use sqlx::PgConnection;

use crate::Error;
use crate::records::{Bind, objects};

/// The lists named in `lists` that have options, in OpenEMR's order, only
/// those named in `ids` when there are any.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn lists(
    conn: &mut PgConnection,
    ids: &[Vec<String>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = "SELECT lo.option_id, lo.title, \
        to_char(lo.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS last_updated, \
        to_char(s.changed, 'YYYY-MM-DD HH24:MI:SS') AS sublist_updated_date \
        FROM list_options lo \
        JOIN (SELECT list_id COLLATE openemr_ci AS id, max(last_updated) AS changed \
              FROM list_options WHERE list_id COLLATE openemr_ci <> 'lists' \
              GROUP BY list_id COLLATE openemr_ci) s \
          ON s.id = lo.option_id COLLATE openemr_ci \
        WHERE lo.list_id COLLATE openemr_ci = 'lists'"
        .to_owned();
    for any in ids {
        let mut options = vec!["FALSE".to_owned()];
        for id in any {
            binds.push(Bind::Text(id.clone()));
            options.push(format!(
                "lo.option_id COLLATE openemr_ci = ${}",
                binds.len()
            ));
        }
        query.push_str(" AND (");
        query.push_str(&options.join(" OR "));
        query.push(')');
    }
    // FH7.196. Equal sequences must page identically in every database locale.
    query.push_str(r#" ORDER BY lo.seq, lo.option_id COLLATE "C""#);
    objects(conn, query, binds).await
}

/// The active options of the list `list`, in order.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn options(
    conn: &mut PgConnection,
    list: &str,
) -> Result<Vec<Map<String, Value>>, Error> {
    let query = "SELECT option_id, title FROM list_options \
        WHERE list_id COLLATE openemr_ci = $1 AND activity = 1 ORDER BY seq, option_id";
    objects(conn, query.to_owned(), vec![Bind::Text(list.to_owned())]).await
}

/// When each of the calendar's categories last changed, all of them, as
/// `AppointmentService::searchCalendarCategories` reads them.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn category_changes(conn: &mut PgConnection) -> Result<Vec<Map<String, Value>>, Error> {
    let query = "SELECT to_char(pc_last_updated, 'YYYY-MM-DD HH24:MI:SS') AS changed \
        FROM openemr_postcalendar_categories";
    objects(conn, query.to_owned(), Vec::new()).await
}

/// The calendar's active categories of type 0, in order.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn categories(conn: &mut PgConnection) -> Result<Vec<Map<String, Value>>, Error> {
    let query = "SELECT pc_constant_id AS option_id, pc_catname AS title \
        FROM openemr_postcalendar_categories WHERE pc_active = 1 AND pc_cattype = 0 \
        ORDER BY pc_seq, pc_catid";
    objects(conn, query.to_owned(), Vec::new()).await
}
