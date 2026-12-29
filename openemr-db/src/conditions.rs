//! Medical problems as OpenEMR's `ConditionService::search` reads them
//! (`src/Services/ConditionService.php`).

use serde_json::{Map, Value};
use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

use crate::Error;
use crate::records::{self, Bind, Table, columns, objects, stored};

/// What `ConditionService::search` filters by.
#[derive(Debug, Default, Clone, Copy)]
pub struct Search {
    /// The patient's uuid.
    pub puuid: Option<Uuid>,
    /// The medical problem's uuid.
    pub uuid: Option<Uuid>,
}

/// The medical problems (`lists` rows of type `medical_problem` of an
/// existing patient) `search` selects, by id and then by linked
/// encounter: each row's every `lists` column, then `patient_id`,
/// `encounter_uuid` (one row per encounter linked through
/// `issue_encounter`), `puuid`, `patient_uuid`, `condition_uuid`,
/// `last_updated_time`, `verification_title` and the provider (the user
/// named by `user`).
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn search(
    conn: &mut PgConnection,
    search: Search,
) -> Result<Vec<Map<String, Value>>, Error> {
    let select = columns(conn, Table::Lists).await?;
    let mut binds = Vec::new();
    let mut conditions = vec!["t.type = 'medical_problem'".to_owned()];
    if let Some(puuid) = search.puuid {
        binds.push(Bind::Uuid(puuid));
        conditions.push(format!("patient.uuid = ${}", binds.len()));
    }
    if let Some(uuid) = search.uuid {
        binds.push(Bind::Uuid(uuid));
        conditions.push(format!("t.uuid = ${}", binds.len()));
    }
    let sql = format!(
        "SELECT {}, t.pid AS patient_id, encounter.uuid::text AS encounter_uuid, \
           patient.uuid::text AS puuid, patient.uuid::text AS patient_uuid, \
           t.uuid::text AS condition_uuid, \
           to_char(t.modifydate, 'YYYY-MM-DD HH24:MI:SS') AS last_updated_time, \
           verification.title AS verification_title, provider.id AS provider_id, \
           provider.npi AS provider_npi, provider.uuid::text AS provider_uuid, \
           provider.username AS provider_username \
         FROM lists t \
         JOIN patient_data patient ON patient.pid = t.pid \
         LEFT JOIN list_options verification ON verification.option_id = t.verification \
           COLLATE openemr_ci AND verification.list_id COLLATE openemr_ci = 'condition-verification' \
         LEFT JOIN issue_encounter issue ON issue.list_id = t.id \
         LEFT JOIN form_encounter encounter ON encounter.encounter = issue.encounter \
         LEFT JOIN users provider ON provider.username = t.\"user\" COLLATE openemr_ci \
         WHERE t.uuid IS NOT NULL AND {} \
         ORDER BY t.id, issue.id, encounter.id, provider.id",
        select.join(", "),
        conditions.join(" AND ")
    );
    objects(conn, sql, binds).await
}

/// The allergies (`lists` rows of type `allergy` of an existing patient)
/// `search` selects, as `AllergyIntoleranceService::search` reads them,
/// by id and then by the matching user and facility: each row's every
/// `lists` column, then `patient_id`, `practitioner`, `practitioner_npi`,
/// `practitioner_uuid` (the user whose username is `user`, in any case),
/// `organization`, `organization_uuid` (the facility named as that user's),
/// `puuid`, `patient_uuid`, `reaction_title`, `reaction_codes` and
/// `verification_title`.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn allergies(
    conn: &mut PgConnection,
    search: Search,
) -> Result<Vec<Map<String, Value>>, Error> {
    let select = columns(conn, Table::Lists).await?;
    let mut binds = Vec::new();
    let mut conditions = vec!["t.type = 'allergy'".to_owned()];
    if let Some(puuid) = search.puuid {
        binds.push(Bind::Uuid(puuid));
        conditions.push(format!("patient.uuid = ${}", binds.len()));
    }
    if let Some(uuid) = search.uuid {
        binds.push(Bind::Uuid(uuid));
        conditions.push(format!("t.uuid = ${}", binds.len()));
    }
    let sql = format!(
        "SELECT {}, t.pid AS patient_id, prac.uuid::text AS practitioner, \
           prac.npi AS practitioner_npi, prac.uuid::text AS practitioner_uuid, \
           org.uuid::text AS organization, org.uuid::text AS organization_uuid, \
           patient.uuid::text AS puuid, patient.uuid::text AS patient_uuid, \
           reaction.title AS reaction_title, reaction.codes AS reaction_codes, \
           verification.title AS verification_title \
         FROM lists t \
         JOIN patient_data patient ON patient.pid = t.pid \
         LEFT JOIN list_options reaction ON reaction.option_id = t.reaction COLLATE openemr_ci \
           AND reaction.list_id COLLATE openemr_ci = 'reaction' \
         LEFT JOIN list_options verification ON verification.option_id = t.verification \
           COLLATE openemr_ci AND verification.list_id COLLATE openemr_ci = 'allergyintolerance-verification' \
         LEFT JOIN users prac ON prac.username = t.\"user\" COLLATE openemr_ci \
         LEFT JOIN facility org ON org.name = prac.facility COLLATE openemr_ci \
         WHERE t.uuid IS NOT NULL AND {} \
         ORDER BY t.id, prac.id, org.id",
        select.join(", "),
        conditions.join(" AND ")
    );
    objects(conn, sql, binds).await
}

/// Whether a `lists` row (of any type) has the uuid `uuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn exists(conn: &mut PgConnection, uuid: Uuid) -> Result<bool, Error> {
    Ok(
        sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM lists WHERE uuid = $1)")
            .bind(uuid)
            .fetch_one(&mut *conn)
            .await?,
    )
}

/// A kind of `lists` row the standard API writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Issue {
    /// `medical_problem` (`ConditionService`).
    MedicalProblem,
    /// `allergy` (`AllergyIntoleranceService`).
    Allergy,
}

impl Issue {
    /// The `lists.type`.
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::MedicalProblem => "medical_problem",
            Self::Allergy => "allergy",
        }
    }

    /// The columns a request may set (the controller's whitelist).
    #[must_use]
    pub const fn fields(self) -> &'static [&'static str] {
        match self {
            Self::MedicalProblem => &["title", "begdate", "enddate", "diagnosis"],
            Self::Allergy => &["title", "begdate", "enddate", "diagnosis", "comments"],
        }
    }
}

/// Insert an `issue` of the patient `pid` with `values` (of its
/// [`Issue::fields`]), dated `now`, active, with a new uuid and its
/// `uuid_registry` row; its id and uuid.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn insert(
    conn: &mut PgConnection,
    issue: Issue,
    pid: i64,
    now: String,
    values: &[(&'static str, Option<String>)],
) -> Result<(i64, Uuid), Error> {
    let mut all: Vec<(&'static str, Option<String>)> = vec![
        ("date", Some(now)),
        ("activity", Some("1".to_owned())),
        ("type", Some(issue.kind().to_owned())),
        ("pid", Some(pid.to_string())),
    ];
    all.extend_from_slice(values);
    records::insert(conn, Table::Lists, &all).await
}

/// The patient of the `issue` `uuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn pid_of(
    conn: &mut PgConnection,
    issue: Issue,
    uuid: Uuid,
) -> Result<Option<i64>, Error> {
    Ok(sqlx::query_scalar(
        "SELECT pid::bigint FROM lists WHERE uuid = $1 AND type COLLATE openemr_ci = $2",
    )
    .bind(uuid)
    .bind(issue.kind())
    .fetch_optional(&mut *conn)
    .await?
    .flatten())
}

/// Set `values` (of [`Issue::fields`]) on the patient `pid`'s `issue`
/// `uuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn update(
    conn: &mut PgConnection,
    issue: Issue,
    uuid: Uuid,
    pid: i64,
    values: &[(&'static str, Option<String>)],
) -> Result<(), Error> {
    if values.is_empty() {
        return Ok(());
    }
    let mut sets = Vec::new();
    for (index, (column, _)) in values.iter().enumerate() {
        sets.push(format!(
            "\"{column}\" = {}",
            stored(conn, Table::Lists, column, index + 4).await?
        ));
    }
    // Safe: the columns are constants; values are bound.
    let sql = format!(
        "UPDATE lists SET {} WHERE uuid = $1 AND type COLLATE openemr_ci = $3 AND pid = $2",
        sets.join(", ")
    );
    let mut query = sqlx::query(AssertSqlSafe(sql))
        .bind(uuid)
        .bind(pid)
        .bind(issue.kind());
    for (_, value) in values {
        query = query.bind(value.clone());
    }
    query.execute(&mut *conn).await?;
    Ok(())
}

/// Delete the patient `puuid`'s `issue` `uuid`, if it is one.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn delete(
    conn: &mut PgConnection,
    issue: Issue,
    puuid: Uuid,
    uuid: Uuid,
) -> Result<(), Error> {
    sqlx::query(
        "DELETE FROM lists WHERE uuid = $2 AND type COLLATE openemr_ci = $3 \
          AND pid = (SELECT pid FROM patient_data WHERE uuid = $1 LIMIT 1)",
    )
    .bind(puuid)
    .bind(uuid)
    .bind(issue.kind())
    .execute(&mut *conn)
    .await?;
    Ok(())
}
