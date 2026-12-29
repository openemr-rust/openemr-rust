//! A patient's employers, as OpenEMR's `EmployerService` searches them
//! (`src/Services/EmployerService.php`, `AP6.98`–`AP6.100`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::periods::{Period, condition};
use crate::records::{Bind, objects};

const SELECT: &str = "SELECT e.id, e.uuid::text AS uuid, e.name, e.street, e.street_line_2, \
       e.postal_code, e.city, e.state, e.country, \
       to_char(e.date, 'YYYY-MM-DD HH24:MI:SS') AS date, \
       to_char(e.start_date, 'YYYY-MM-DD HH24:MI:SS') AS start_date, \
       to_char(e.end_date, 'YYYY-MM-DD HH24:MI:SS') AS end_date, \
       e.pid, p.uuid::text AS puuid, e.created_by, u.uuid::text AS user_uuid, \
       e.occupation, o.codes AS occupation_codes, i.title AS industry_codes_display, \
       e.industry, i.codes AS industry_codes, o.title AS occupation_codes_display \
     FROM employer_data e \
     JOIN patient_data p ON p.pid = e.pid \
     LEFT JOIN users u ON u.id = e.created_by \
     LEFT JOIN list_options o ON o.list_id COLLATE openemr_ci = 'OccupationODH' \
       AND o.option_id COLLATE openemr_ci = e.occupation \
     LEFT JOIN list_options i ON i.list_id COLLATE openemr_ci = 'IndustryODH' \
       AND i.option_id COLLATE openemr_ci = e.industry";

/// One search parameter's values, any of which may match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Search {
    /// Part of the name, whatever its case.
    Name(Vec<String>),
    /// A column equal to the text, whatever its case. The column MUST be
    /// the caller's constant.
    Code(&'static str, Vec<String>),
    /// A date column against periods. The column MUST be the caller's
    /// constant.
    Date(&'static str, Vec<Period>),
    /// A parameter no row can match.
    Nothing,
}

/// The conditions any one of which satisfies `search`.
fn alternatives(search: &Search, binds: &mut Vec<Bind>) -> Vec<String> {
    let mut text = |value: String, condition: &dyn Fn(usize) -> String| {
        binds.push(Bind::Text(value));
        condition(binds.len())
    };
    match search {
        Search::Name(values) => values
            .iter()
            .map(|v| {
                text(format!("%{v}%"), &|n| {
                    format!("e.name COLLATE openemr_ci LIKE ${n}")
                })
            })
            .collect(),
        Search::Code(column, values) => values
            .iter()
            .map(|v| {
                text(v.clone(), &|n| {
                    format!("e.{column} COLLATE openemr_ci = ${n}")
                })
            })
            .collect(),
        Search::Date(column, periods) => periods
            .iter()
            .map(|p| condition(&format!("e.{column}"), p, false, binds))
            .collect(),
        Search::Nothing => vec!["false".to_owned()],
    }
}

/// The employers of the patient `patient` that every one of `searches`
/// selects, by `id`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    patient: Uuid,
    searches: &[Search],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = vec![Bind::Uuid(patient)];
    let mut conditions = vec!["p.uuid = $1".to_owned()];
    for wanted in searches {
        conditions.push(format!(
            "({})",
            alternatives(wanted, &mut binds).join(" OR ")
        ));
    }
    let query = format!("{SELECT} WHERE {} ORDER BY e.id", conditions.join(" AND "));
    objects(conn, query, binds).await
}
