//! Care teams as OpenEMR's `CareTeamService::search` reads them
//! (`src/Services/CareTeamService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::{Bind, objects};

const TEAMS: &str = "SELECT t.id::text AS id, t.uuid::text AS uuid, t.team_name, t.status, \
    p.uuid::text AS puuid, to_char(t.date_updated, 'YYYY-MM-DD HH24:MI:SS') AS date_updated \
  FROM care_teams t JOIN patient_data p ON p.pid = t.pid \
  WHERE t.uuid IS NOT NULL";

/// A member who has not been taken off the team.
macro_rules! current {
    () => {
        "coalesce(m.status, '') COLLATE openemr_ci NOT IN ('inactive', 'entered-in-error')"
    };
}

const USERS: &str = concat!(
    "SELECT u.uuid::text AS uuid, m.role, r.title AS role_title, y.codes AS type_codes, \
       y.title AS type_title, f.uuid::text AS facility_uuid, \
       to_char(m.provider_since, 'YYYY-MM-DD') AS since \
     FROM care_team_member m \
     JOIN users u ON u.id = m.user_id \
     LEFT JOIN facility f ON f.id = m.facility_id \
     LEFT JOIN list_options r ON r.list_id COLLATE openemr_ci = 'care_team_roles' \
       AND r.option_id COLLATE openemr_ci = m.role \
     LEFT JOIN list_options y ON y.list_id COLLATE openemr_ci = 'physician_type' \
       AND y.option_id COLLATE openemr_ci = u.physician_type \
     WHERE m.care_team_id = $1::bigint AND ",
    current!(),
    " ORDER BY m.id"
);

const PEOPLE: &str = concat!(
    "SELECT s.uuid::text AS uuid, m.role, r.title AS role_title \
     FROM care_team_member m \
     JOIN care_teams team ON team.id = m.care_team_id \
     JOIN contact c ON c.id = m.contact_id AND c.foreign_table_name COLLATE openemr_ci = 'person' \
     JOIN person s ON s.id = c.foreign_id \
     LEFT JOIN list_options r ON r.list_id COLLATE openemr_ci = 'care_team_roles' \
       AND r.option_id COLLATE openemr_ci = m.role \
     WHERE m.care_team_id = $1::bigint AND EXISTS (SELECT 1 FROM contact_relation x \
       JOIN contact owner ON owner.id = x.contact_id AND owner.foreign_id = team.pid \
         AND owner.foreign_table_name COLLATE openemr_ci = 'patient_data' \
       WHERE x.target_table COLLATE openemr_ci = 'person' AND x.target_id = s.id AND x.active = 1 \
         AND (x.end_date IS NULL OR x.end_date > LOCALTIMESTAMP)) AND ",
    current!(),
    " ORDER BY m.id"
);

const FACILITIES: &str = concat!(
    "SELECT f.uuid::text AS uuid, f.facility_taxonomy AS taxonomy \
     FROM facility f WHERE f.id IN (SELECT m.facility_id FROM care_team_member m \
       WHERE m.care_team_id = $1::bigint AND ",
    current!(),
    ") ORDER BY f.id"
);

/// The teams whose uuid is in every set of `ids` and patient in every set of
/// `patients`, by team id.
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
    let mut query = TEAMS.to_owned();
    for set in ids {
        within(&mut query, &mut binds, &["t.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY t.id");
    objects(conn, query, binds).await
}

/// The members of a team.
#[derive(Debug, Default)]
pub struct Members {
    /// Those who are users.
    pub users: Vec<Map<String, Value>>,
    /// Those who are related persons.
    pub people: Vec<Map<String, Value>>,
    /// The members' facilities.
    pub facilities: Vec<Map<String, Value>>,
}

/// The current members of the team numbered `team`.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn members(conn: &mut PgConnection, team: &str) -> Result<Members, Error> {
    let of = || vec![Bind::Text(team.to_owned())];
    Ok(Members {
        users: objects(conn, USERS.to_owned(), of()).await?,
        people: objects(conn, PEOPLE.to_owned(), of()).await?,
        facilities: objects(conn, FACILITIES.to_owned(), of()).await?,
    })
}
