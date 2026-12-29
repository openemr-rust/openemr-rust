//! Encounters as OpenEMR's `EncounterService::search` reads them
//! (`src/Services/EncounterService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use crate::Error;
use crate::password::comb_uuid;
use crate::patients::{Born, day_sql};
use crate::records::{Bind, Table, objects, stored};

/// `EncounterService::search`'s select, its joins flattened: a provider or
/// referrer counts only with an NPI, a class title is any list's option
/// with the class code, and each facility has its `Location` mapping.
const SELECT: &str = "SELECT fe.encounter AS eid, fe.uuid::text AS euuid, \
    to_char(fe.date, 'YYYY-MM-DD HH24:MI:SS') AS \"date\", fe.reason, \
    to_char(fe.onset_date, 'YYYY-MM-DD HH24:MI:SS') AS onset_date, fe.sensitivity, \
    fe.billing_note, fe.pc_catid, fe.last_level_billed, fe.last_level_closed, \
    to_char(fe.last_stmt_date, 'YYYY-MM-DD') AS last_stmt_date, fe.stmt_count, \
    fe.supervisor_id, fe.invoice_refno, fe.referral_source, fe.billing_facility, \
    fe.external_id, to_char(fe.last_update, 'YYYY-MM-DD HH24:MI:SS') AS last_update, \
    fe.pos_code, fe.class_code, class.notes AS class_title, opc.pc_catname, \
    patient.pid, patient.uuid::text AS puuid, \
    fac.id AS facility_id, fac.uuid::text AS facility_uuid, fac.name AS facility_name, \
    floc.uuid::text AS facility_location_uuid, \
    fa.id AS billing_facility_id, fa.uuid::text AS billing_facility_uuid, \
    fa.name AS billing_facility_name, bloc.uuid::text AS billing_location_uuid, \
    fe.provider_id, fe.referring_provider_id, fe.ordering_provider_id, fe.provider_taxonomy, \
    prov.uuid::text AS provider_uuid, prov.username AS provider_username, \
    ref.uuid::text AS referrer_uuid, ref.username AS referrer_username, \
    fe.discharge_disposition, dl.title AS discharge_disposition_text \
  FROM form_encounter fe \
  LEFT JOIN openemr_postcalendar_categories opc ON opc.pc_catid = fe.pc_catid \
  LEFT JOIN list_options class ON class.option_id = fe.class_code COLLATE openemr_ci \
  LEFT JOIN facility fa ON fa.id = fe.billing_facility \
  LEFT JOIN uuid_mapping bloc ON bloc.target_uuid = fa.uuid \
    AND bloc.resource COLLATE openemr_ci = 'Location' \
  LEFT JOIN patient_data patient ON patient.pid = fe.pid \
  LEFT JOIN users prov ON prov.id = fe.provider_id AND prov.npi IS NOT NULL AND prov.npi <> '' \
  LEFT JOIN users ref ON ref.id = fe.referring_provider_id \
    AND ref.npi IS NOT NULL AND ref.npi <> '' \
  LEFT JOIN facility fac ON fac.id = fe.facility_id \
  LEFT JOIN uuid_mapping floc ON floc.target_uuid = fac.uuid \
    AND floc.resource COLLATE openemr_ci = 'Location' \
  LEFT JOIN list_options dl ON dl.list_id COLLATE openemr_ci = 'discharge-disposition' \
    AND dl.option_id = fe.discharge_disposition COLLATE openemr_ci";

/// The encounters of the patient `puuid`, only `euuid` when given, newest
/// encounter number first.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn of_patient(
    conn: &mut PgConnection,
    puuid: Uuid,
    euuid: Option<Uuid>,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = vec![Bind::Uuid(puuid)];
    let mut select = format!("{SELECT} WHERE patient.uuid = $1");
    if let Some(euuid) = euuid {
        select.push_str(" AND fe.uuid = $2");
        binds.push(Bind::Uuid(euuid));
    }
    select.push_str(" ORDER BY fe.encounter DESC");
    objects(conn, select, binds).await
}

/// One condition of an encounter search, true when any of its values holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Visit {
    /// The encounter's uuid is one of these.
    Ids(Vec<Uuid>),
    /// The patient's uuid is one of these.
    Patients(Vec<Uuid>),
    /// The encounter's day meets any of these: how, and the period's first
    /// and last day.
    On(Vec<(Born, String, String)>),
}

/// The encounters meeting every condition, newest encounter number first,
/// each once: all of them, or `window`'s so many after so many.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    criteria: &[Visit],
    window: Option<(i64, i64)>,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut conditions = vec!["fe.uuid IS NOT NULL".to_owned()];
    for criterion in criteria {
        let mut any = Vec::new();
        let mut bind = |value: Bind| {
            binds.push(value);
            binds.len()
        };
        match criterion {
            Visit::Ids(ids) => {
                for id in ids {
                    any.push(format!("fe.uuid = ${}", bind(Bind::Uuid(*id))));
                }
            }
            Visit::Patients(ids) => {
                for id in ids {
                    any.push(format!(
                        "fe.pid IN (SELECT pid FROM patient_data WHERE uuid = ${})",
                        bind(Bind::Uuid(*id))
                    ));
                }
            }
            Visit::On(periods) => {
                for (how, first, last) in periods {
                    let a = bind(Bind::Text(first.clone()));
                    let b = bind(Bind::Text(last.clone()));
                    any.push(day_sql("fe.date::date", *how, (a, b)));
                }
            }
        }
        conditions.push(if any.is_empty() {
            "FALSE".to_owned()
        } else {
            format!("({})", any.join(" OR "))
        });
    }
    let mut wanted = conditions.join(" AND ");
    if let Some((limit, offset)) = window {
        wanted = format!(
            "fe.id IN (SELECT fe.id FROM form_encounter fe WHERE {wanted} \
               ORDER BY fe.encounter DESC, fe.id LIMIT {limit} OFFSET {offset})"
        );
    }
    let select = format!("{SELECT} WHERE {wanted} ORDER BY fe.encounter DESC, fe.id");
    let mut rows = objects(conn, select, binds).await?;
    // A class code on several lists would repeat the row.
    let mut seen = HashSet::new();
    rows.retain(|row| {
        let id = row.get("euuid").and_then(Value::as_str);
        seen.insert(id.map(str::to_owned))
    });
    Ok(rows)
}

/// Whether a patient has the uuid `puuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn patient_exists(conn: &mut PgConnection, puuid: Uuid) -> Result<bool, Error> {
    Ok(
        sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM patient_data WHERE uuid = $1)")
            .bind(puuid)
            .fetch_one(&mut *conn)
            .await?,
    )
}

/// `form_encounter`'s columns, each as `(name, name)` for
/// `buildInsertColumns`'s match of request fields.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn column_names(conn: &mut PgConnection) -> Result<Vec<(String, String)>, Error> {
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns \
          WHERE table_schema = current_schema() AND table_name = 'form_encounter' \
          ORDER BY ordinal_position",
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(names.into_iter().map(|n| (n.clone(), n)).collect())
}

/// The next encounter number, as `ADOdb`'s `GenID('sequences')` takes it:
/// `sequences.id` plus one, stored back; `1` (and the row) when there is none.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn next_number(conn: &mut PgConnection) -> Result<i64, Error> {
    let next: Option<i64> =
        sqlx::query_scalar("UPDATE sequences SET id = id + 1 RETURNING id::bigint")
            .fetch_optional(&mut *conn)
            .await?;
    if let Some(next) = next {
        return Ok(next);
    }
    sqlx::query("INSERT INTO sequences (id) VALUES (1)")
        .execute(&mut *conn)
        .await?;
    Ok(1)
}

/// The `forms` row `addForm` writes for a new encounter.
pub struct EncounterForm {
    /// The encounter's `date` as given.
    pub date: Option<String>,
    /// The encounter number.
    pub encounter: i64,
    /// The patient.
    pub pid: i64,
    /// The user's username (`authUser`).
    pub user: String,
    /// The user's group (`authProvider`).
    pub group: Option<String>,
    /// `authorized`: the provider id as given.
    pub authorized: Option<String>,
}

/// Insert an encounter with `values` (column, text) and a new uuid, its
/// `uuid_registry` row, and its `New Patient Encounter` form; the uuid.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn insert(
    conn: &mut PgConnection,
    values: &[(String, Option<String>)],
    form: &EncounterForm,
) -> Result<Uuid, Error> {
    let uuid = comb_uuid();
    let mut names = Vec::new();
    let mut expressions = Vec::new();
    for (index, (column, _)) in values.iter().enumerate() {
        names.push(format!("\"{}\"", column.replace('"', "\"\"")));
        expressions.push(stored(conn, Table::FormEncounter, column, index + 1).await?);
    }
    names.push("uuid".to_owned());
    expressions.push(format!("${}", values.len() + 1));
    // Safe: the columns are the catalogue's, quoted; values are bound.
    let sql = format!(
        "INSERT INTO form_encounter ({}) VALUES ({}) RETURNING id::bigint",
        names.join(", "),
        expressions.join(", ")
    );
    let mut query = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql));
    for (_, value) in values {
        query = query.bind(value.clone());
    }
    let id = query.bind(uuid).fetch_one(&mut *conn).await?;
    sqlx::query(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created) \
         VALUES ($1, 'form_encounter', 'id', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
    )
    .bind(uuid)
    .execute(&mut *conn)
    .await?;
    let date = stored(conn, Table::Forms, "date", 1).await?;
    // `forms.authorized` is a MySQL `tinyint`: a larger id is clamped to it.
    let authorized = format!(
        "LEAST(GREATEST({}, -128), 127)",
        stored(conn, Table::Forms, "authorized", 6).await?
    );
    // Safe: the expressions are built from constants; values are bound.
    let sql = format!(
        "INSERT INTO forms (date, encounter, form_name, form_id, pid, \"user\", groupname, \
           authorized, formdir, therapy_group_id) \
         VALUES ({date}, $2, 'New Patient Encounter', $3, $4, $5, $7, {authorized}, 'newpatient', NULL)"
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(form.date.clone())
        .bind(form.encounter)
        .bind(id)
        .bind(form.pid)
        .bind(form.user.clone())
        .bind(form.authorized.clone())
        .bind(form.group.clone().unwrap_or_default())
        .execute(&mut *conn)
        .await?;
    Ok(uuid)
}

/// Set `values` (column, text) on the encounter `encounter` of patient
/// `pid`; nothing when there are none.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn update(
    conn: &mut PgConnection,
    values: &[(String, Option<String>)],
    encounter: i64,
    pid: i64,
) -> Result<(), Error> {
    let mut sets = Vec::new();
    for (index, (column, _)) in values.iter().enumerate() {
        let quoted = format!("\"{}\"", column.replace('"', "\"\""));
        sets.push(format!(
            "{quoted} = {}",
            stored(conn, Table::FormEncounter, column, index + 1).await?
        ));
    }
    if sets.is_empty() {
        return Ok(());
    }
    // Safe: the columns are the catalogue's, quoted; values are bound.
    let sql = format!(
        "UPDATE form_encounter SET {} WHERE encounter = ${} AND pid = ${}",
        sets.join(", "),
        values.len() + 1,
        values.len() + 2
    );
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
    for (_, value) in values {
        query = query.bind(value.clone());
    }
    query.bind(encounter).bind(pid).execute(&mut *conn).await?;
    Ok(())
}

/// The `pid` of the patient `puuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn pid_of(conn: &mut PgConnection, puuid: Uuid) -> Result<Option<i64>, Error> {
    Ok(
        sqlx::query_scalar("SELECT pid::bigint FROM patient_data WHERE uuid = $1 LIMIT 1")
            .bind(puuid)
            .fetch_optional(&mut *conn)
            .await?
            .flatten(),
    )
}

/// The encounter number and sensitivity of the encounter `euuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn number_of(
    conn: &mut PgConnection,
    euuid: Uuid,
) -> Result<Option<(Option<i64>, Option<String>)>, Error> {
    Ok(sqlx::query_as(
        "SELECT encounter::bigint, (SELECT s.sensitivity FROM form_encounter s \
           WHERE s.encounter = e.encounter ORDER BY s.id LIMIT 1) \
         FROM form_encounter e WHERE e.uuid = $1 LIMIT 1",
    )
    .bind(euuid)
    .fetch_optional(&mut *conn)
    .await?)
}

/// The sensitivities of the encounters `uuids`, those without one left out.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn sensitivities(
    conn: &mut PgConnection,
    uuids: &[Uuid],
) -> Result<HashMap<Uuid, String>, Error> {
    let rows = sqlx::query!(
        r#"SELECT uuid AS "uuid!", sensitivity AS "sensitivity!" FROM form_encounter
           WHERE uuid = ANY($1) AND coalesce(sensitivity, '') NOT IN ('', '0')"#,
        uuids
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.uuid, r.sensitivity)).collect())
}

/// The sensitivities of the encounter numbered `eid` (MySQL's reading of
/// the path's text as a number): one, unless a number was given twice.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn sensitivities_of_number(
    conn: &mut PgConnection,
    eid: f64,
) -> Result<Vec<String>, Error> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT sensitivity AS "sensitivity!" FROM form_encounter
           WHERE encounter::float8 = $1 AND coalesce(sensitivity, '') NOT IN ('', '0')"#,
        eid
    )
    .fetch_all(conn)
    .await?)
}

/// The sensitivity of the encounter each of the `lists` rows `ids` is linked
/// to (the first link, as the FHIR procedures read it), those without one
/// left out.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn sensitivities_of_issues(
    conn: &mut PgConnection,
    ids: &[i64],
) -> Result<HashMap<i64, String>, Error> {
    let rows = sqlx::query!(
        r#"SELECT DISTINCT ON (i.list_id) i.list_id::bigint AS "id!", e.sensitivity
           FROM issue_encounter i
           JOIN form_encounter e ON e.encounter = i.encounter AND e.pid = i.pid
           WHERE i.list_id::bigint = ANY($1) ORDER BY i.list_id, i.id"#,
        ids
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| r.sensitivity.map(|s| (r.id, s)))
        .collect())
}

/// The `provider_id` stored on the encounter `encounter` of patient `pid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn provider_of(
    conn: &mut PgConnection,
    encounter: i64,
    pid: i64,
) -> Result<Option<i64>, Error> {
    Ok(sqlx::query_scalar(
        "SELECT provider_id::bigint FROM form_encounter WHERE encounter = $1 AND pid = $2 LIMIT 1",
    )
    .bind(encounter)
    .bind(pid)
    .fetch_optional(&mut *conn)
    .await?
    .flatten())
}

/// Whether `code` is an `_ActEncounterCode` option (`validateCode`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn class_listed(conn: &mut PgConnection, code: &str) -> Result<bool, Error> {
    let found: Option<String> = sqlx::query_scalar(
        "SELECT option_id FROM list_options WHERE list_id COLLATE openemr_ci = '_ActEncounterCode' \
           AND option_id = $1 COLLATE openemr_ci LIMIT 1",
    )
    .bind(code)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(found.is_some_and(|o| !o.is_empty() && o != "0"))
}

/// Whether `username` is a user's (`validateId('username', 'users', …)`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn username_known(conn: &mut PgConnection, username: &str) -> Result<bool, Error> {
    let found: Option<Option<String>> = sqlx::query_scalar(
        "SELECT username::text FROM users WHERE username = $1 COLLATE openemr_ci LIMIT 1",
    )
    .bind(username)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(found.flatten().is_some_and(|u| !u.is_empty() && u != "0"))
}

/// The name of the facility `id` (`FacilityService::getById`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn facility_name(conn: &mut PgConnection, id: &str) -> Result<Option<String>, Error> {
    Ok(sqlx::query_scalar(
        "SELECT name::text FROM facility WHERE id::text = $1 ORDER BY id LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?
    .flatten())
}

/// The group of `username` (`UserService::getAuthGroupForUser`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn group_of(conn: &mut PgConnection, username: &str) -> Result<Option<String>, Error> {
    Ok(
        sqlx::query_scalar("SELECT name::text FROM groups WHERE \"user\" = $1 ORDER BY id LIMIT 1")
            .bind(username)
            .fetch_optional(&mut *conn)
            .await?
            .flatten()
            .filter(|n: &String| !n.is_empty()),
    )
}

/// The primary taxonomy (`users.taxonomy`) and the additional codes
/// (`users_taxonomy`, by `seq`, `id`) of the user `id`.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn taxonomies(conn: &mut PgConnection, id: i64) -> Result<(String, Vec<String>), Error> {
    let primary: Option<Option<String>> =
        sqlx::query_scalar("SELECT taxonomy::text FROM users WHERE id = $1 LIMIT 1")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
    let extras: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT taxonomy::text FROM users_taxonomy WHERE user_id = $1 ORDER BY seq, id",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    Ok((
        primary.flatten().unwrap_or_default(),
        extras.into_iter().flatten().collect(),
    ))
}
