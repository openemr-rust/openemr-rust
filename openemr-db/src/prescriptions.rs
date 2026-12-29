//! Prescriptions as OpenEMR's `PrescriptionService` reads them
//! (`src/Services/PrescriptionService.php`, `AP6.81`–`AP6.84`): the
//! `prescriptions` table together with the medication list entries that
//! have no prescription.

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::records::{Bind, objects};

/// The two sources, as one set of rows.
const COMBINED: &str = "
    SELECT p.uuid, 'prescriptions' AS source_table, p.drug, p.active::int AS active,
           coalesce(p.request_intent, 'order') AS intent,
           coalesce(p.request_intent_title, 'Order') AS intent_title,
           coalesce(p.usage_category, 'community') AS category,
           coalesce(p.usage_category_title, 'Home/Community') AS category_title,
           CASE WHEN p.rxnorm_drugcode <> '' THEN p.rxnorm_drugcode
                ELSE coalesce(d.drug_code, '') END::text AS rxnorm_drugcode,
           p.date_added, p.date_modified, coalesce(p.unit::text, d.unit::text) AS unit,
           p.\"interval\"::int AS \"interval\", coalesce(p.route::text, d.route::text) AS route,
           p.size::text AS prescription_drug_size, p.note::text AS note,
           p.patient_id::bigint AS patient_id, p.encounter::bigint AS encounter,
           p.provider_id::bigint AS provider_id, d.uuid AS drug_uuid,
           p.drug_dosage_instructions::text AS drug_dosage_instructions, p.quantity::text AS quantity,
           m.medication_adherence_date_asserted, m.medication_adherence,
           m.medication_adherence_information_source,
           CASE WHEN p.end_date IS NOT NULL AND p.active = 1 THEN 'completed'
                WHEN p.active = 1 THEN 'active' ELSE 'stopped' END AS status,
           p.dosage::text AS dosage, p.diagnosis::text AS diagnosis,
           m.reporting_source_record_id::bigint AS reporting_source_record_id
      FROM prescriptions p
      LEFT JOIN drugs d ON p.drug_id = d.drug_id
      LEFT JOIN lists_medication m ON p.id = m.prescription_id
    UNION
    SELECT l.uuid, 'lists', l.title, l.activity::int,
           coalesce(m.request_intent, 'plan'),
           CASE WHEN m.request_intent_title IS NULL THEN 'Plan' ELSE m.request_intent_title END,
           m.usage_category, m.usage_category_title, NULL,
           l.\"date\", l.modifydate, NULL, NULL, NULL, NULL, l.comments::text,
           l.pid::bigint, i.encounter, u.id::bigint, NULL,
           m.drug_dosage_instructions::text, NULL,
           m.medication_adherence_date_asserted, m.medication_adherence,
           m.medication_adherence_information_source,
           CASE WHEN l.enddate IS NOT NULL AND l.activity = 1 THEN 'completed'
                WHEN l.activity = 1 THEN 'active' ELSE 'stopped' END,
           NULL, l.diagnosis::text, m.reporting_source_record_id::bigint
      FROM lists l
      LEFT JOIN users u ON u.username = l.\"user\" COLLATE openemr_ci
      LEFT JOIN lists_medication m ON m.list_id = l.id
      LEFT JOIN (SELECT pid, list_id, min(encounter)::bigint AS encounter
                   FROM issue_encounter GROUP BY pid, list_id) i
        ON l.pid = i.pid AND l.id = i.list_id
     WHERE l.type COLLATE openemr_ci = 'medication' AND m.prescription_id IS NULL";

/// The answered columns, over [`COMBINED`] as `c`.
const ANSWERED: &str = "
    c.uuid::text AS uuid, c.source_table, c.drug, c.active, c.intent, c.category,
    c.intent_title, c.category_title, 'Community' AS category_text, c.rxnorm_drugcode,
    to_char(c.date_added, 'YYYY-MM-DD HH24:MI:SS') AS date_added, c.unit, c.\"interval\", c.route,
    c.note, c.status, c.dosage, c.drug_dosage_instructions,
    to_char(c.date_modified, 'YYYY-MM-DD HH24:MI:SS') AS date_modified,
    to_char(c.medication_adherence_date_asserted, 'YYYY-MM-DD HH24:MI:SS')
        AS medication_adherence_date_asserted,
    c.prescription_drug_size, c.quantity, c.diagnosis,
    pt.uuid::text AS puuid, e.uuid::text AS euuid, pr.uuid::text AS pruuid,
    c.drug_uuid::text AS drug_uuid,
    rl.option_id AS route_id, rl.title AS route_title, rl.codes AS route_codes,
    ul.option_id AS unit_id, ul.title AS unit_title, ul.codes AS unit_codes,
    il.option_id AS interval_id, il.title AS interval_title, il.codes AS interval_codes,
    il.notes AS interval_notes,
    c.medication_adherence, ma.title AS medication_adherence_title,
    ma.codes AS medication_adherence_codes,
    c.medication_adherence_information_source,
    ms.title AS medication_adherence_information_source_title,
    ms.codes AS medication_adherence_information_source_codes,
    c.reporting_source_record_id, rs.uuid::text AS reporting_source_uuid,
    CASE WHEN rs.id IS NOT NULL THEN 'user' END AS reporting_source_type,
    rs.abook_type AS reporting_source_abook_type";

/// The lists and people the rows name. The information source is looked up
/// in the `medication_adherence` list, as OpenEMR does.
const JOINS: &str = "
    LEFT JOIN list_options rl ON rl.list_id COLLATE openemr_ci = 'drug_route'
         AND rl.option_id = c.route COLLATE openemr_ci
    LEFT JOIN list_options il ON il.list_id COLLATE openemr_ci = 'drug_interval'
         AND il.option_id = c.\"interval\"::text COLLATE openemr_ci
    LEFT JOIN list_options ul ON ul.list_id COLLATE openemr_ci = 'drug_units'
         AND ul.option_id = c.unit COLLATE openemr_ci
    LEFT JOIN list_options ma ON ma.list_id COLLATE openemr_ci = 'medication_adherence'
         AND ma.option_id = c.medication_adherence COLLATE openemr_ci
    LEFT JOIN list_options ms ON ms.list_id COLLATE openemr_ci = 'medication_adherence'
         AND ms.option_id = c.medication_adherence_information_source COLLATE openemr_ci
    LEFT JOIN patient_data pt ON pt.pid = c.patient_id
    LEFT JOIN form_encounter e ON e.encounter = c.encounter
    LEFT JOIN users pr ON pr.id = c.provider_id AND pr.npi IS NOT NULL AND pr.npi <> ''
    LEFT JOIN users rs ON rs.id = c.reporting_source_record_id AND rs.npi IS NOT NULL AND rs.npi <> ''";

/// The answered columns a list can be searched by (`AP6.81`).
pub const SEARCHABLE: [&str; 15] = [
    "source_table",
    "drug",
    "active",
    "intent",
    "category",
    "intent_title",
    "category_title",
    "rxnorm_drugcode",
    "status",
    "dosage",
    "quantity",
    "note",
    "unit",
    "route",
    "diagnosis",
];

/// Which rows to read.
#[derive(Debug, Clone, Default)]
pub struct Search {
    /// Of the patient with this uuid.
    pub patient: Option<Uuid>,
    /// With this uuid.
    pub uuid: Option<Uuid>,
    /// Columns of [`SEARCHABLE`] and the values they equal, case and all.
    pub equal: Vec<(&'static str, String)>,
}

/// The rows `search` selects, by source and uuid.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn rows(
    conn: &mut PgConnection,
    search: &Search,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut conditions = Vec::new();
    let mut binds = Vec::new();
    // Compared as uuids in the tables, where an index serves them.
    let mut named = Vec::new();
    for (value, column) in [(search.patient, "pt.uuid"), (search.uuid, "c.uuid")] {
        if let Some(value) = value {
            binds.push(Bind::Uuid(value));
            named.push(format!("{column} = ${}", binds.len()));
        }
    }
    let named = if named.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", named.join(" AND "))
    };
    for (column, value) in &search.equal {
        binds.push(Bind::Text(value.clone()));
        conditions.push(format!("f.\"{column}\"::text = ${}", binds.len()));
    }
    let filter = if conditions.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", conditions.join(" AND "))
    };
    let query = format!(
        "SELECT * FROM (SELECT {ANSWERED} FROM ({COMBINED}) c {JOINS}{named}) f{filter} \
          ORDER BY f.source_table, f.uuid"
    );
    objects(conn, query, binds).await
}

/// What FHIR needs beyond the answered columns: the prescription's refills,
/// and whether a medication entry has no entering user.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn beyond(conn: &mut PgConnection, uuid: Uuid) -> Result<(Option<i64>, bool), Error> {
    let refills = sqlx::query_scalar::<_, Option<i64>>(
        "SELECT refills::bigint FROM prescriptions WHERE uuid = $1 LIMIT 1",
    )
    .bind(uuid)
    .fetch_optional(&mut *conn)
    .await?
    .flatten();
    let unentered = sqlx::query_scalar::<_, bool>(
        "SELECT coalesce(\"user\", '') = '' FROM lists WHERE uuid = $1 LIMIT 1",
    )
    .bind(uuid)
    .fetch_optional(conn)
    .await?
    .unwrap_or(false);
    Ok((refills, unentered))
}

/// The uuid of the primary business entity: the last facility marked so.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn business_entity(conn: &mut PgConnection) -> Result<Option<Uuid>, Error> {
    Ok(sqlx::query_scalar::<_, Uuid>(
        "SELECT uuid FROM facility WHERE primary_business_entity = 1 AND uuid IS NOT NULL \
          ORDER BY id DESC LIMIT 1",
    )
    .fetch_optional(conn)
    .await?)
}

/// The uuid of the patient who owns the prescription or medication entry
/// `uuid`; `None` when there is no such record or no such patient.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn owner(conn: &mut PgConnection, uuid: Uuid) -> Result<Option<Uuid>, Error> {
    let owner = sqlx::query_scalar::<_, Uuid>(
        "SELECT p.uuid FROM (
             SELECT uuid, patient_id::bigint AS pid FROM prescriptions
             UNION
             SELECT l.uuid, l.pid::bigint FROM lists l
               LEFT JOIN lists_medication m ON m.list_id = l.id
              WHERE l.type COLLATE openemr_ci = 'medication' AND m.prescription_id IS NULL
         ) c JOIN patient_data p ON p.pid = c.pid
         WHERE c.uuid = $1 AND p.uuid IS NOT NULL LIMIT 1",
    )
    .bind(uuid)
    .fetch_optional(conn)
    .await?;
    Ok(owner)
}

/// Mark the prescription `uuid` inactive; whether there is one. A medication
/// list entry is not a prescription.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn deactivate(conn: &mut PgConnection, uuid: Uuid) -> Result<bool, Error> {
    let done = sqlx::query(
        "UPDATE prescriptions SET active = 0, date_modified = LOCALTIMESTAMP(0) WHERE uuid = $1",
    )
    .bind(uuid)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Whether the encounter numbered `encounter` is patient `pid`'s.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn encounter_is_of(
    conn: &mut PgConnection,
    encounter: &str,
    pid: i64,
) -> Result<bool, Error> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce((SELECT pid = $2 FROM form_encounter WHERE encounter::text = $1 LIMIT 1), false)",
    )
    .bind(encounter)
    .bind(pid)
    .fetch_one(conn)
    .await?)
}

/// Whether `text` is a calendar date written `YYYY-MM-DD`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn is_date(conn: &mut PgConnection, text: &str) -> Result<bool, Error> {
    Ok(sqlx::query_scalar(
        "SELECT $1 ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND pg_input_is_valid($1, 'date')",
    )
    .bind(text)
    .fetch_one(conn)
    .await?)
}
