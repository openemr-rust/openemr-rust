//! Conditions as OpenEMR's FHIR condition services read them
//! (`src/Services/FHIR/Condition/`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::records::{Bind, objects};

/// Which of the three kinds of condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A problem linked to an encounter, once for each link.
    Diagnosis,
    /// An active problem linked to no encounter.
    Problem,
    /// An active health concern.
    Concern,
}

/// What every kind selects, all as text.
const COMMON: &str = "p.uuid::text AS puuid, l.title, l.diagnosis, l.comments, l.verification, \
    l.outcome::text AS outcome, l.occurrence::text AS occurrence, \
    to_char(l.begdate, 'YYYY-MM-DD HH24:MI:SS') AS begdate, \
    to_char(l.enddate, 'YYYY-MM-DD HH24:MI:SS') AS enddate, \
    CASE WHEN l.enddate < LOCALTIMESTAMP THEN '1' END AS ended, \
    to_char(l.modifydate, 'YYYY-MM-DD HH24:MI:SS') AS modifydate, \
    to_char(coalesce(l.modifydate, l.date), 'YYYY-MM-DD HH24:MI:SS') AS last_update";

/// Require one of `columns` to be one of `set`; an empty set matches nothing.
pub(crate) fn within(query: &mut String, binds: &mut Vec<Bind>, columns: &[&str], set: &[Uuid]) {
    let mut any = vec!["FALSE".to_owned()];
    for value in set {
        binds.push(Bind::Uuid(*value));
        for column in columns {
            any.push(format!("{column} = ${}", binds.len()));
        }
    }
    query.push_str(" AND (");
    query.push_str(&any.join(" OR "));
    query.push(')');
}

fn select(kind: Kind) -> String {
    match kind {
        Kind::Diagnosis => format!(
            "SELECT CASE WHEN coalesce(ie.created_at, l.begdate) >= TIMESTAMP '2025-11-15' \
               THEN ie.uuid ELSE l.uuid END::text AS uuid, {COMMON}, \
               ie.resolved::text AS resolved, fe.uuid::text AS encounter_uuid, \
               fe.sensitivity, \
               to_char(ie.created_at, 'YYYY-MM-DD HH24:MI:SS') AS linked, \
               CASE WHEN c.npi <> '' THEN c.uuid::text END AS recorder_uuid \
             FROM lists l \
             JOIN issue_encounter ie ON ie.list_id = l.id AND ie.pid = l.pid \
             JOIN form_encounter fe ON fe.encounter = ie.encounter AND fe.pid = ie.pid \
             JOIN patient_data p ON p.pid = l.pid \
             LEFT JOIN users c ON c.id = ie.created_by \
             WHERE l.type COLLATE openemr_ci = 'medical_problem'"
        ),
        Kind::Problem => format!(
            "SELECT l.uuid::text AS uuid, {COMMON} \
             FROM lists l JOIN patient_data p ON p.pid = l.pid \
             WHERE l.type = 'medical_problem' AND l.activity = 1 \
               AND NOT EXISTS (SELECT 1 FROM issue_encounter ie \
                 WHERE ie.list_id = l.id AND ie.pid = l.pid)"
        ),
        Kind::Concern => format!(
            "SELECT l.uuid::text AS uuid, {COMMON}, o.option_id AS subtype, \
               o.title AS subtype_title \
             FROM lists l JOIN patient_data p ON p.pid = l.pid \
             LEFT JOIN list_options o ON o.list_id COLLATE openemr_ci = 'Observation_Types' \
               AND o.option_id = l.subtype COLLATE openemr_ci \
             WHERE l.type = 'health_concern' AND l.activity = 1"
        ),
    }
}

/// The medical problem `uuid` as `ConditionService::getOne` finds it,
/// whatever its activity or encounters, selected as a problem; `linked`
/// is when it was entered, which `ConditionService`'s record carries as the
/// asserted date.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn medical_problem(
    conn: &mut PgConnection,
    uuid: Uuid,
) -> Result<Option<Map<String, Value>>, Error> {
    let query = format!(
        "SELECT l.uuid::text AS uuid, {COMMON}, \
           to_char(l.date, 'YYYY-MM-DD HH24:MI:SS') AS linked \
         FROM lists l JOIN patient_data p ON p.pid = l.pid \
         WHERE l.type = 'medical_problem' AND l.uuid = $1"
    );
    Ok(objects(conn, query, vec![Bind::Uuid(uuid)])
        .await?
        .into_iter()
        .next())
}

/// The conditions of `kind`, whose uuid is in every set of `ids` and whose
/// patient is in every set of `patients`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn of_kind(
    conn: &mut PgConnection,
    kind: Kind,
    ids: &[Vec<Uuid>],
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut query = select(kind);
    let id_columns: &[&str] = match kind {
        Kind::Diagnosis => &["l.uuid", "ie.uuid"],
        Kind::Problem | Kind::Concern => &["l.uuid"],
    };
    let sets = ids
        .iter()
        .map(|set| (id_columns, set))
        .chain(patients.iter().map(|set| (&["p.uuid"][..], set)));
    for (columns, set) in sets {
        within(&mut query, &mut binds, columns, set);
    }
    query.push_str(match kind {
        Kind::Diagnosis => " ORDER BY l.id, ie.id",
        Kind::Problem | Kind::Concern => " ORDER BY l.id",
    });
    objects(conn, query, binds).await
}
