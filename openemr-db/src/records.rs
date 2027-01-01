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
    /// `users`.
    Users,
    /// `patient_data`.
    PatientData,
    /// `form_encounter`.
    FormEncounter,
    /// `forms`.
    Forms,
    /// `form_soap`.
    FormSoap,
    /// `form_vitals`.
    FormVitals,
    /// `lists`.
    Lists,
    /// `openemr_postcalendar_events`.
    Events,
    /// `immunizations`.
    Immunizations,
    /// `drugs`.
    Drugs,
    /// `drug_sales`.
    DrugSales,
    /// `questionnaire_response`.
    QuestionnaireResponse,
    /// `questionnaire_repository`.
    QuestionnaireRepository,
    /// `task`.
    Task,
    /// `facility_user_ids`.
    FacilityUserIds,
    /// `prescriptions`.
    Prescriptions,
    /// `procedure_order`.
    ProcedureOrders,
    /// `procedure_order_code`, which has no uuid.
    ProcedureCodes,
    /// `procedure_report`.
    ProcedureReports,
    /// `procedure_result`.
    ProcedureResults,
    /// `procedure_providers`.
    ProcedureProviders,
    /// `insurance_companies`.
    InsuranceCompanies,
    /// `documents`.
    Documents,
    /// `insurance_data`.
    InsuranceData,
    /// `issue_encounter`.
    IssueEncounter,
    /// `history_data`.
    HistoryData,
    /// `care_teams`.
    CareTeams,
    /// `person`.
    Person,
    /// `procedure_specimen`.
    ProcedureSpecimens,
    /// `transactions`.
    Transactions,
    /// `form_clinical_notes`.
    ClinicalNotes,
    /// `form_observation`.
    FormObservation,
    /// `patient_treatment_intervention_preferences`.
    TreatmentPreferences,
    /// `patient_care_experience_preferences`.
    CarePreferences,
    /// `employer_data`.
    Employers,
    /// `form_history_sdoh`.
    ScreeningHistories,
}

impl Table {
    /// The table's name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Facility => "facility",
            Self::Users => "users",
            Self::PatientData => "patient_data",
            Self::FormEncounter => "form_encounter",
            Self::Forms => "forms",
            Self::FormSoap => "form_soap",
            Self::FormVitals => "form_vitals",
            Self::Lists => "lists",
            Self::Events => "openemr_postcalendar_events",
            Self::Immunizations => "immunizations",
            Self::Drugs => "drugs",
            Self::DrugSales => "drug_sales",
            Self::QuestionnaireResponse => "questionnaire_response",
            Self::QuestionnaireRepository => "questionnaire_repository",
            Self::Task => "task",
            Self::FacilityUserIds => "facility_user_ids",
            Self::Prescriptions => "prescriptions",
            Self::ProcedureOrders => "procedure_order",
            Self::ProcedureCodes => "procedure_order_code",
            Self::ProcedureReports => "procedure_report",
            Self::ProcedureResults => "procedure_result",
            Self::ProcedureProviders => "procedure_providers",
            Self::InsuranceCompanies => "insurance_companies",
            Self::Documents => "documents",
            Self::InsuranceData => "insurance_data",
            Self::IssueEncounter => "issue_encounter",
            Self::HistoryData => "history_data",
            Self::CareTeams => "care_teams",
            Self::Person => "person",
            Self::ProcedureSpecimens => "procedure_specimen",
            Self::Transactions => "transactions",
            Self::ClinicalNotes => "form_clinical_notes",
            Self::FormObservation => "form_observation",
            Self::TreatmentPreferences => "patient_treatment_intervention_preferences",
            Self::CarePreferences => "patient_care_experience_preferences",
            Self::Employers => "employer_data",
            Self::ScreeningHistories => "form_history_sdoh",
        }
    }
}

/// A number OpenEMR takes as one more than the largest in use, which two
/// requests must not take at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Numbered {
    /// `patient_data.pid`.
    Patients = 1,
    /// `addresses.id`.
    Addresses = 2,
    /// `phone_numbers.id`.
    PhoneNumbers = 3,
}

/// Wait for a turn to number a new row of `what` (`AP6.135`). The turn lasts
/// until the caller's transaction ends, so the next request sees its row;
/// outside a transaction it orders nothing.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn take_turn(conn: &mut PgConnection, what: Numbered) -> Result<(), Error> {
    // "OENM", so as not to meet another use of advisory locks.
    sqlx::query("SELECT pg_advisory_xact_lock(1329942093, $1)")
        .bind(what as i32)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Whether a user has `username`, without regard to case as MySQL compares
/// it.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn username_taken(conn: &mut PgConnection, username: &str) -> Result<bool, Error> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE username COLLATE openemr_ci = $1)",
    )
    .bind(username)
    .fetch_one(&mut *conn)
    .await?)
}

/// The username of the user with `uuid`; `None` when there is no such user.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn username_of(
    conn: &mut PgConnection,
    uuid: Uuid,
) -> Result<Option<Option<String>>, Error> {
    Ok(
        sqlx::query_scalar("SELECT username FROM users WHERE uuid = $1 LIMIT 1")
            .bind(uuid)
            .fetch_optional(&mut *conn)
            .await?,
    )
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
    let key = match table {
        Table::Events => "pc_eid",
        Table::Drugs => "drug_id",
        Table::DrugSales => "sale_id",
        Table::ProcedureOrders => "procedure_order_id",
        Table::ProcedureReports => "procedure_report_id",
        Table::ProcedureResults => "procedure_result_id",
        Table::ProcedureProviders => "ppid",
        Table::ProcedureSpecimens => "procedure_specimen_id",
        _ => "id",
    };
    // Safe: `name` and `key` are constants.
    let ids: Vec<i64> = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT {key}::bigint FROM {name} WHERE uuid IS NULL OR uuid = '00000000-0000-0000-0000-000000000000' ORDER BY {key}"
    )))
    .fetch_all(&mut *conn)
    .await?;
    if ids.is_empty() {
        return Ok(0);
    }
    let uuids: Vec<Uuid> = ids.iter().map(|_| comb_uuid()).collect();
    // One statement, and only rows still without a uuid once locked: another
    // request filling the same rows leaves this one none, so the uuid a
    // caller was given is never replaced, nor one registered for no row.
    let filled = sqlx::query(AssertSqlSafe(format!(
        "WITH missing AS MATERIALIZED (
             SELECT {key} AS id FROM {name}
              WHERE {key} = ANY($1)
                AND (uuid IS NULL OR uuid = '00000000-0000-0000-0000-000000000000')
              ORDER BY {key} FOR UPDATE),
         filled AS (
             UPDATE {name} t SET uuid = made.uuid
               FROM missing JOIN unnest($1::bigint[], $2::uuid[]) AS made (id, uuid) USING (id)
              WHERE t.{key} = missing.id
             RETURNING t.uuid)
         INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created)
         SELECT uuid, $3, $4, '', '', 0, 0, CURRENT_TIMESTAMP(0) FROM filled"
    )))
    .bind(&ids)
    .bind(&uuids)
    .bind(name)
    .bind(key)
    .execute(&mut *conn)
    .await?;
    Ok(filled.rows_affected())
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

/// A value bound to a query.
pub(crate) enum Bind {
    /// Text.
    Text(String),
    /// Text alternatives for a single search parameter.
    Texts(Vec<String>),
    /// A uuid.
    Uuid(Uuid),
    /// A number.
    Int(i64),
    /// A float.
    Float(f64),
    /// Numbers, as an array.
    Ints(Vec<i64>),
}

impl Bind {
    /// The id a number names: a whole number is compared as one, so an index
    /// serves it; any other matches no row, as in MySQL.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "only a whole number that `f64` holds exactly is cast"
    )]
    pub(crate) fn id(number: f64) -> Self {
        let whole = number.fract() == 0.0 && number.abs() < 9_007_199_254_740_992.0;
        // No table has the other id.
        Self::Int(if whole { number as i64 } else { i64::MIN })
    }
}

/// The name OpenEMR's schema gives `column` of `table`, where it is not
/// all lower case (this schema folds it).
const fn upstream_name(table: Table, column: &str) -> &str {
    match (table, column.as_bytes()) {
        (Table::PatientData, b"dob") => "DOB",
        (Table::PatientData, b"referrerid") => "referrerID",
        (Table::PatientData, b"providerid") => "providerID",
        (Table::PatientData, b"ref_providerid") => "ref_providerID",
        _ => column,
    }
}

/// Every column of `table` as the select list of alias `t`, in table
/// order: timestamps as `YYYY-MM-DD HH:MM:SS`, dates as `YYYY-MM-DD`,
/// uuids as text.
pub(crate) async fn columns(conn: &mut PgConnection, table: Table) -> Result<Vec<String>, Error> {
    let columns: Vec<(String, String)> = sqlx::query_as(
        "SELECT column_name::text, data_type::text FROM information_schema.columns \
          WHERE table_schema = current_schema() AND table_name = $1 ORDER BY ordinal_position",
    )
    .bind(table.name())
    .fetch_all(&mut *conn)
    .await?;
    Ok(columns
        .iter()
        .map(|(column, kind)| {
            let quoted = format!("\"{}\"", column.replace('"', "\"\""));
            let name = format!("\"{}\"", upstream_name(table, column).replace('"', "\"\""));
            match kind.as_str() {
                "timestamp without time zone" | "timestamp with time zone" => {
                    format!("to_char(t.{quoted}, 'YYYY-MM-DD HH24:MI:SS') AS {name}")
                }
                "date" => format!("to_char(t.{quoted}, 'YYYY-MM-DD') AS {name}"),
                "uuid" => format!("t.{quoted}::text AS {name}"),
                _ => format!("t.{quoted} AS {name}"),
            }
        })
        .collect())
}

/// Run `select` (a query whose rows are objects) with `binds` as `$1`… and
/// answer its rows.
pub(crate) async fn objects(
    conn: &mut PgConnection,
    select: String,
    binds: Vec<Bind>,
) -> Result<Vec<Map<String, Value>>, Error> {
    // Safe: every caller builds `select` from constants and catalogue
    // names, quoted; values are bound.
    let mut query = sqlx::query_scalar::<_, String>(AssertSqlSafe(format!(
        "SELECT row_to_json(r)::text FROM ({select}) r"
    )));
    for bind in binds {
        query = match bind {
            Bind::Text(text) => query.bind(text),
            Bind::Texts(values) => query.bind(values),
            Bind::Uuid(uuid) => query.bind(uuid),
            Bind::Int(n) => query.bind(n),
            Bind::Float(n) => query.bind(n),
            Bind::Ints(ns) => query.bind(ns),
        };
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

/// `filter`'s conditions on alias `t`, numbered from `$1`, and their values.
fn conditions(filter: &Filter) -> (Vec<String>, Vec<Bind>) {
    let mut conditions = Vec::new();
    let mut binds = Vec::new();
    for (column, value) in &filter.equal {
        binds.push(Bind::Text(value.clone()));
        conditions.push(format!("t.\"{column}\"::text = ${}", binds.len()));
    }
    if let Some(uuid) = filter.uuid {
        binds.push(Bind::Uuid(uuid));
        conditions.push(format!("t.uuid = ${}", binds.len()));
    }
    (conditions, binds)
}

/// ` WHERE …` for `conditions`, or nothing.
fn where_clause(conditions: &[String]) -> String {
    if conditions.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", conditions.join(" AND "))
    }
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
    let select = columns(conn, table).await?;
    let (conditions, binds) = conditions(filter);
    let sql = format!(
        "SELECT {} FROM {} t{} ORDER BY t.id",
        select.join(", "),
        table.name(),
        where_clause(&conditions)
    );
    objects(conn, sql, binds).await
}

/// The address book types whose entries are practitioners without a
/// username (`PractitionerService::search`).
const PRACTITIONER_BOOKS: &str = "'ord_lab', 'spe', 'external_provider'";

/// The practitioners `filter` selects (`PractitionerService::search`,
/// `AP6.34`): users with an `npi` and either a username or an address
/// book type of `PRACTITIONER_BOOKS`, with the titles of their address
/// book and physician types. An `npi` or `username` in `filter`, even
/// empty, replaces that test with an exact match (the username's still
/// or'd with the address book types).
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn practitioners(
    conn: &mut PgConnection,
    filter: &Filter,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut select = columns(conn, Table::Users).await?;
    select.extend([
        "abook.title AS abook_title".to_owned(),
        "physician.title AS physician_title".to_owned(),
        "physician.codes AS physician_code".to_owned(),
    ]);
    let given = |name: &str| filter.equal.iter().any(|(column, _)| *column == name);
    let (mut conditions, binds) = conditions(filter);
    if !given("npi") {
        conditions.push("(t.npi IS NOT NULL AND btrim(t.npi, ' ') <> '')".to_owned());
    }
    let books = format!("t.abook_type COLLATE openemr_ci IN ({PRACTITIONER_BOOKS})");
    match conditions
        .iter()
        .position(|c| c.starts_with("t.\"username\""))
    {
        Some(at) => conditions[at] = format!("({} OR {books})", conditions[at]),
        None => conditions.push(format!(
            "((t.username IS NOT NULL AND btrim(t.username, ' ') <> '') OR {books})"
        )),
    }
    let sql = format!(
        "SELECT {} FROM users t \
           LEFT JOIN list_options abook ON t.abook_type = abook.option_id COLLATE openemr_ci \
           LEFT JOIN list_options physician ON t.physician_type = physician.option_id COLLATE openemr_ci{} \
          ORDER BY t.id",
        select.join(", "),
        where_clause(&conditions)
    );
    objects(conn, sql, binds).await
}

/// The `users` columns `UserService::search` answers, in its order; the
/// address book title is added after `state_license_number`.
const USER_COLUMNS: [&str; 31] = [
    "id",
    "uuid",
    "title",
    "fname",
    "lname",
    "mname",
    "federaltaxid",
    "federaldrugid",
    "upin",
    "facility_id",
    "facility",
    "npi",
    "email",
    "active",
    "specialty",
    "billname",
    "url",
    "assistant",
    "organization",
    "valedictory",
    "street",
    "streetb",
    "city",
    "state",
    "zip",
    "phone",
    "fax",
    "phonew1",
    "phonecell",
    "notes",
    "state_license_number",
];

/// The users `filter` selects, by `id` (`UserService::search`,
/// `AP6.36`): `USER_COLUMNS`, then `abook_title` (the title of the
/// `abook_type` list's option for the user's `abook_type`) and
/// `last_updated`.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn users(
    conn: &mut PgConnection,
    filter: &Filter,
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut select: Vec<String> = USER_COLUMNS
        .iter()
        .map(|c| match *c {
            "uuid" => "t.uuid::text AS uuid".to_owned(),
            c => format!("t.\"{c}\""),
        })
        .collect();
    select.push("abook.title AS abook_title".to_owned());
    select.push("to_char(t.last_updated, 'YYYY-MM-DD HH24:MI:SS') AS last_updated".to_owned());
    let (conditions, binds) = conditions(filter);
    let sql = format!(
        "SELECT {} FROM users t \
           LEFT JOIN list_options abook ON abook.list_id COLLATE openemr_ci = 'abook_type' \
            AND abook.option_id = t.abook_type COLLATE openemr_ci{} \
          ORDER BY t.id",
        select.join(", "),
        where_clause(&conditions)
    );
    objects(conn, sql, binds).await
}

/// The SQL expression that stores the text `$${n}` in `column` as MySQL's
/// non-strict conversions would: into a number column, empty text is `0`
/// and other text is rounded to the column's kind; into a date, empty text
/// is null; into text of a given length, the text is cut to it. The words
/// PostgreSQL alone reads as numbers, `NaN` and `Infinity`, are refused as
/// unreadable (`AP6.144`).
pub(crate) async fn stored(
    conn: &mut PgConnection,
    table: Table,
    column: &str,
    n: usize,
) -> Result<String, Error> {
    let kind: Option<String> = sqlx::query_scalar(
        "SELECT format_type(a.atttypid, a.atttypmod) FROM pg_attribute a \
          WHERE a.attrelid = to_regclass($1) AND a.attname = $2 AND NOT a.attisdropped",
    )
    .bind(table.name())
    .bind(column)
    .fetch_optional(&mut *conn)
    .await?;
    let kind = kind.unwrap_or_else(|| "text".to_owned());
    let value = format!("(${n}::text)");
    // The `CASE` gives text, cast afterwards: a cast inside a branch could be
    // evaluated, and fail, when the branch is not taken.
    let number = format!(
        "(CASE WHEN btrim({value}) = '' THEN '0' WHEN {value} ~* 'nan|inf' THEN 'no number' \
         ELSE {value} END)::numeric"
    );
    Ok(match kind.as_str() {
        "smallint" | "integer" | "bigint" => format!("round({number})::{kind}"),
        k if k.starts_with("numeric") || k == "real" || k == "double precision" => {
            format!("{number}::{kind}")
        }
        k if k.starts_with("date") || k.starts_with("timestamp") || k.starts_with("time") => {
            format!("NULLIF({value}, '')::{kind}")
        }
        _ => format!("{value}::{kind}"),
    })
}

/// Insert a row of `table` with `values` (each column a constant of the
/// caller's) and a new COMB uuid, recorded in `uuid_registry`; its `id`
/// and uuid (`BaseService::buildInsertColumns`, `AP6.39`).
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn insert(
    conn: &mut PgConnection,
    table: Table,
    values: &[(&'static str, Option<String>)],
) -> Result<(i64, Uuid), Error> {
    let uuid = comb_uuid();
    let mut columns = Vec::new();
    let mut expressions = Vec::new();
    for (index, (column, _)) in values.iter().enumerate() {
        columns.push(format!("\"{column}\""));
        expressions.push(stored(conn, table, column, index + 1).await?);
    }
    columns.push("uuid".to_owned());
    expressions.push(format!("${}", values.len() + 1));
    // Safe: the table and columns are constants; values are bound.
    let sql = format!(
        "INSERT INTO {} ({}) VALUES ({}) RETURNING id::bigint",
        table.name(),
        columns.join(", "),
        expressions.join(", ")
    );
    let mut query = sqlx::query_scalar::<_, i64>(AssertSqlSafe(sql));
    for (_, value) in values {
        query = query.bind(value.clone());
    }
    let id = query.bind(uuid).fetch_one(&mut *conn).await?;
    sqlx::query(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created) \
         VALUES ($1, $2, 'id', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
    )
    .bind(uuid)
    .bind(table.name())
    .execute(&mut *conn)
    .await?;
    Ok((id, uuid))
}

/// Set `values` (each column a constant of the caller's) on the row of
/// `table` whose uuid is `uuid` (`BaseService::buildUpdateColumns`,
/// `AP6.40`). Nothing to set does nothing.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn update_by_uuid(
    conn: &mut PgConnection,
    table: Table,
    values: &[(&'static str, String)],
    uuid: Uuid,
) -> Result<(), Error> {
    if values.is_empty() {
        return Ok(());
    }
    let mut sets = Vec::new();
    for (index, (column, _)) in values.iter().enumerate() {
        sets.push(format!(
            "\"{column}\" = {}",
            stored(conn, table, column, index + 1).await?
        ));
    }
    // Safe: the table and columns are constants; values are bound.
    let sql = format!(
        "UPDATE {} SET {} WHERE uuid = ${}",
        table.name(),
        sets.join(", "),
        values.len() + 1
    );
    let mut query = sqlx::query(AssertSqlSafe(sql));
    for (_, value) in values {
        query = query.bind(value.clone());
    }
    query.bind(uuid).execute(&mut *conn).await?;
    Ok(())
}

/// Whether a row of `table` has the id `id`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn id_exists(conn: &mut PgConnection, table: Table, id: i64) -> Result<bool, Error> {
    // Safe: the table is a constant.
    let sql = format!(
        "SELECT EXISTS (SELECT 1 FROM {} WHERE id = $1)",
        table.name()
    );
    Ok(sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(id)
        .fetch_one(&mut *conn)
        .await?)
}

/// Whether a row of `table` has the uuid `uuid`
/// (`BaseValidator::validateId`).
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn uuid_exists(conn: &mut PgConnection, table: Table, uuid: Uuid) -> Result<bool, Error> {
    // Safe: the table name is one of [`Table`]'s constants.
    Ok(sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 FROM {} WHERE uuid = $1)",
        table.name()
    )))
    .bind(uuid)
    .fetch_one(&mut *conn)
    .await?)
}
