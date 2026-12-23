//! OpenEMR's audit of SQL statements (`AU5.10`–`AU5.12`):
//! `EventAuditLogger::auditSQLEvent`, which decides whether a statement is
//! logged and under which event and category.

use sqlx::PgConnection;

use crate::Error;
use crate::access::global_is_true;
use crate::audit::{Entry, record};

/// OpenEMR's `EventCategory`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    /// `patient-record`.
    PatientRecord,
    /// `scheduling`.
    Scheduling,
    /// `order`.
    Order,
    /// `lab-order`.
    LabOrder,
    /// `lab-results`.
    LabResult,
    /// `security-administration`.
    SecurityAdministration,
    /// `other`.
    Other,
}

impl Category {
    /// Its value, as the event names and globals spell it.
    #[must_use]
    pub fn value(self) -> &'static str {
        match self {
            Self::PatientRecord => "patient-record",
            Self::Scheduling => "scheduling",
            Self::Order => "order",
            Self::LabOrder => "lab-order",
            Self::LabResult => "lab-results",
            Self::SecurityAdministration => "security-administration",
            Self::Other => "other",
        }
    }

    const ALL: [Self; 7] = [
        Self::PatientRecord,
        Self::Scheduling,
        Self::Order,
        Self::LabOrder,
        Self::LabResult,
        Self::SecurityAdministration,
        Self::Other,
    ];
}

/// `LOG_TABLES`, in OpenEMR's order: the first whose name appears in the
/// statement decides (`AU5.10`).
const LOG_TABLES: &[(&str, Category)] = &[
    ("billing", Category::PatientRecord),
    ("claims", Category::PatientRecord),
    ("employer_data", Category::PatientRecord),
    ("forms", Category::PatientRecord),
    ("form_encounter", Category::PatientRecord),
    ("form_dictation", Category::PatientRecord),
    ("form_misc_billing_options", Category::PatientRecord),
    ("form_reviewofs", Category::PatientRecord),
    ("form_ros", Category::PatientRecord),
    ("form_soap", Category::PatientRecord),
    ("form_vitals", Category::PatientRecord),
    ("history_data", Category::PatientRecord),
    ("immunizations", Category::PatientRecord),
    ("insurance_data", Category::PatientRecord),
    ("issue_encounter", Category::PatientRecord),
    ("lists", Category::PatientRecord),
    ("patient_data", Category::PatientRecord),
    ("payments", Category::PatientRecord),
    ("pnotes", Category::PatientRecord),
    ("onotes", Category::PatientRecord),
    ("prescriptions", Category::Order),
    ("transactions", Category::PatientRecord),
    ("amendments", Category::PatientRecord),
    ("amendments_history", Category::PatientRecord),
    ("facility", Category::SecurityAdministration),
    ("pharmacies", Category::SecurityAdministration),
    ("addresses", Category::SecurityAdministration),
    ("phone_numbers", Category::SecurityAdministration),
    ("x12_partners", Category::SecurityAdministration),
    ("insurance_companies", Category::SecurityAdministration),
    ("codes", Category::SecurityAdministration),
    ("registry", Category::SecurityAdministration),
    ("users", Category::SecurityAdministration),
    ("groups", Category::SecurityAdministration),
    ("openemr_postcalendar_events", Category::Scheduling),
    (
        "openemr_postcalendar_categories",
        Category::SecurityAdministration,
    ),
    (
        "openemr_postcalendar_limits",
        Category::SecurityAdministration,
    ),
    (
        "openemr_postcalendar_topics",
        Category::SecurityAdministration,
    ),
    ("gacl_acl", Category::SecurityAdministration),
    ("gacl_acl_sections", Category::SecurityAdministration),
    ("gacl_acl_seq", Category::SecurityAdministration),
    ("gacl_aco", Category::SecurityAdministration),
    ("gacl_aco_map", Category::SecurityAdministration),
    ("gacl_aco_sections", Category::SecurityAdministration),
    ("gacl_aco_sections_seq", Category::SecurityAdministration),
    ("gacl_aco_seq", Category::SecurityAdministration),
    ("gacl_aro", Category::SecurityAdministration),
    ("gacl_aro_groups", Category::SecurityAdministration),
    ("gacl_aro_groups_id_seq", Category::SecurityAdministration),
    ("gacl_aro_groups_map", Category::SecurityAdministration),
    ("gacl_aro_map", Category::SecurityAdministration),
    ("gacl_aro_sections", Category::SecurityAdministration),
    ("gacl_aro_sections_seq", Category::SecurityAdministration),
    ("gacl_aro_seq", Category::SecurityAdministration),
    ("gacl_axo", Category::SecurityAdministration),
    ("gacl_axo_groups", Category::SecurityAdministration),
    ("gacl_axo_groups_map", Category::SecurityAdministration),
    ("gacl_axo_map", Category::SecurityAdministration),
    ("gacl_axo_sections", Category::SecurityAdministration),
    ("gacl_groups_aro_map", Category::SecurityAdministration),
    ("gacl_groups_axo_map", Category::SecurityAdministration),
    ("gacl_phpgacl", Category::SecurityAdministration),
    ("procedure_order", Category::LabOrder),
    ("procedure_order_code", Category::LabOrder),
    ("procedure_report", Category::LabResult),
    ("procedure_result", Category::LabResult),
];

/// A bound value, written into the comment as PHP's `(string)` writes it.
#[derive(Debug, Clone, PartialEq)]
pub enum Bind {
    /// `null`: empty.
    Null,
    /// `true` is `1`, `false` empty.
    Bool(bool),
    /// In decimal.
    Int(i64),
    /// The shortest form that reads back, without `.0` for whole numbers
    /// (PHP 8's `precision = -1`); large and tiny numbers are written as
    /// Rust writes them, not with PHP's exponent.
    Float(f64),
    /// As it is.
    Text(String),
}

impl Bind {
    fn php_string(&self) -> String {
        match self {
            Self::Null | Self::Bool(false) => String::new(),
            Self::Bool(true) => "1".to_owned(),
            Self::Int(n) => n.to_string(),
            Self::Float(f) => f.to_string(),
            Self::Text(s) => s.clone(),
        }
    }
}

/// What a statement is, as `auditSQLEvent` reads it (`AU5.10`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classified {
    /// `select`, `update`, `insert`, `delete`, or `replace`.
    pub query_type: &'static str,
    /// The table's category.
    pub category: Category,
    /// The `log.category` label (`eventCategoryFinder`).
    pub label: String,
    /// The comment: the statement, then its binds quoted.
    pub comments: String,
}

impl Classified {
    /// The `log.event`: category, `-`, query type.
    #[must_use]
    pub fn event(&self) -> String {
        format!("{}-{}", self.category.value(), self.query_type)
    }
}

/// PHP's `trim` characters.
fn php_trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0B'])
}

/// PHP's `stripos` (ASCII case folding): the byte offset, if any.
fn stripos(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .to_ascii_lowercase()
        .find(&needle.to_ascii_lowercase())
}

/// PCRE's `\s` without `/u`.
fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// `TRANSACTION_CONTROL_PATTERN`: `BEGIN`, `START TRANSACTION`, `COMMIT`,
/// `ROLLBACK`, `SAVEPOINT`, `RELEASE SAVEPOINT` (each a whole word), or
/// `SET AUTOCOMMIT =`, at the start, in any case.
fn is_transaction_control(statement: &str) -> bool {
    let s = statement.as_bytes();
    // Words separated by one or more spaces; then a word boundary, or "=".
    let words_then = |words: &[&str], end_eq: bool| -> bool {
        let mut at = 0;
        for (i, word) in words.iter().enumerate() {
            if i > 0 {
                let start = at;
                while at < s.len() && is_space(s[at]) {
                    at += 1;
                }
                if at == start {
                    return false;
                }
            }
            let end = at + word.len();
            if end > s.len() || !s[at..end].eq_ignore_ascii_case(word.as_bytes()) {
                return false;
            }
            at = end;
        }
        if end_eq {
            while at < s.len() && is_space(s[at]) {
                at += 1;
            }
            s.get(at) == Some(&b'=')
        } else {
            s.get(at).is_none_or(|&b| !is_word(b))
        }
    };
    words_then(&["BEGIN"], false)
        || words_then(&["START", "TRANSACTION"], false)
        || words_then(&["COMMIT"], false)
        || words_then(&["ROLLBACK"], false)
        || words_then(&["SAVEPOINT"], false)
        || words_then(&["RELEASE", "SAVEPOINT"], false)
        || words_then(&["SET", "AUTOCOMMIT"], true)
}

/// The `'`-separated pieces of `sql` from the first case-insensitive
/// `from` on (`stristr`, then `explode`); one empty piece when absent.
fn pieces_from(sql: &str, from: &str) -> Vec<String> {
    let rest = stripos(sql, from).map_or("", |at| &sql[at..]);
    rest.split('\'').map(str::to_owned).collect()
}

/// `eventCategoryFinder` (`AU5.10`). `event` is the category's value, as
/// OpenEMR passes it, so its `delete` branch never applies.
fn label(sql: &str, event: &str, table: &str) -> String {
    let named = |pieces: &[String]| -> Option<&'static str> {
        let has = |v: &str| pieces.iter().any(|p| p == v);
        if has("medical_problem") {
            Some("Problem List")
        } else if has("medication") {
            Some("Medication")
        } else if has("allergy") {
            Some("Allergy")
        } else {
            None
        }
    };
    if event == "delete"
        && sql.starts_with("lists:")
        && let Some(found) = named(&sql.split('\'').map(str::to_owned).collect::<Vec<_>>())
    {
        return found.to_owned();
    }
    let found = match table {
        "lists" | "lists_touch" => named(&pieces_from(sql, table)),
        "immunizations" => Some("Immunization"),
        "form_vitals" => Some("Vitals"),
        "history_data" => Some("Social and Family History"),
        t if t == "forms" || t == "form_encounter" || t.starts_with("form_") => {
            Some("Encounter Form")
        }
        "insurance_data" => Some("Patient Insurance"),
        "patient_data" | "employer_data" => Some("Patient Demographics"),
        "payments" | "billing" | "claims" => Some("Billing"),
        "pnotes" => Some("Clinical Mail"),
        "prescriptions" => Some("Medication"),
        "transactions" => pieces_from(sql, "transactions")
            .iter()
            .any(|p| p == "LBTref")
            .then_some("Referral"),
        "amendments" | "amendments_history" => Some("Amendments"),
        "openemr_postcalendar_events" => Some("Scheduling"),
        "procedure_order" | "procedure_order_code" => Some("Lab Order"),
        "procedure_report" | "procedure_result" => Some("Lab Result"),
        _ if event == "security-administration" => Some("Security"),
        _ => None,
    };
    found.map_or_else(|| event.to_owned(), str::to_owned)
}

/// `auditSQLEvent`'s reading of a statement (`AU5.10`), or `None` for
/// one it never logs: transaction control, the audit log's own statements,
/// `sequences`, and `SELECT count(`.
#[must_use]
pub fn classify(statement: &str, binds: &[Bind]) -> Option<Classified> {
    let statement = php_trim(statement);
    if is_transaction_control(statement) {
        return None;
    }
    if stripos(statement, "insert into log").is_some()
        || stripos(statement, "insert into `log`").is_some()
        || stripos(statement, "FROM log ").is_some()
        || stripos(statement, "FROM `log` ").is_some()
        || statement.contains("sequences")
        || stripos(statement, "SELECT count(") == Some(0)
    {
        return None;
    }
    let query_type = ["select", "update", "insert", "delete", "replace"]
        .into_iter()
        .find(|q| stripos(statement, q) == Some(0))
        .unwrap_or("select");
    let mut comments = statement.to_owned();
    if !binds.is_empty() {
        let quoted: Vec<String> = binds
            .iter()
            .map(|b| format!("'{}'", b.php_string()))
            .collect();
        comments.push_str(" (");
        comments.push_str(&quoted.join(","));
        comments.push(')');
    }
    let mut truncated = statement.replace('\n', " ");
    let cut = if query_type == "select" {
        stripos(&truncated, " where ").filter(|&at| at > 0)
    } else {
        [" set ", " values ", "("]
            .into_iter()
            .filter_map(|needle| stripos(&truncated, needle).filter(|&at| at > 0))
            .min()
    };
    if let Some(at) = cut {
        truncated.truncate(at);
    }
    let mut category = Category::Other;
    let mut found = "other".to_owned();
    for (table, table_category) in LOG_TABLES {
        if truncated.contains(table) {
            category = *table_category;
            found = label(&comments, category.value(), table);
            break;
        } else if truncated.contains("form_") {
            // As OpenEMR: decided at the first table of the list, whose
            // name is then the one the label is found for.
            category = Category::PatientRecord;
            found = label(&comments, category.value(), table);
            break;
        }
    }
    Some(Classified {
        query_type,
        category,
        label: found,
        comments,
    })
}

/// `AuditConfig` (`AU5.11`), from the globals.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "OpenEMR's AuditConfig: one switch per global"
)]
pub struct AuditConfig {
    /// `enable_auditlog` (default true).
    pub enabled: bool,
    /// `gbl_force_log_breakglass` (default true).
    pub force_breakglass: bool,
    /// `audit_events_query` (default false): log `select`s.
    pub query_events: bool,
    /// `audit_events_http-request` (default true): log each request
    /// (`AU5.13`).
    pub http_request_events: bool,
    /// The categories whose `audit_events_<value>` is true.
    pub categories: Vec<Category>,
}

impl AuditConfig {
    /// Read from the globals, with `globals.inc.php`'s defaults: every
    /// category on except `lab-order`, which has no entry there and so is
    /// off unless a row sets it.
    ///
    /// # Errors
    ///
    /// [`Error::Sqlx`] when a query fails.
    pub async fn load(conn: &mut PgConnection) -> Result<Self, Error> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT DISTINCT ON (gl_name) gl_name, gl_value FROM globals \
              WHERE gl_name LIKE 'audit\\_events\\_%' \
                 OR gl_name IN ('enable_auditlog', 'gbl_force_log_breakglass') \
              ORDER BY gl_name, gl_index",
        )
        .fetch_all(&mut *conn)
        .await?;
        let flag = |name: &str, default: &str| {
            let row = rows.iter().find(|(known, _)| known == name);
            global_is_true(row.map_or(default, |(_, value)| value))
        };
        let mut categories = Vec::new();
        for category in Category::ALL {
            let default = if category == Category::LabOrder {
                "0"
            } else {
                "1"
            };
            if flag(&format!("audit_events_{}", category.value()), default) {
                categories.push(category);
            }
        }
        Ok(Self {
            enabled: flag("enable_auditlog", "1"),
            force_breakglass: flag("gbl_force_log_breakglass", "1"),
            query_events: flag("audit_events_query", "0"),
            http_request_events: flag("audit_events_http-request", "1"),
            categories,
        })
    }

    /// `shouldLogSqlEvent` (`AU5.11`): never a `select` of `other`; always
    /// a breakglass user's when forced; else when enabled, the query type
    /// allowed, and the category on.
    #[must_use]
    pub fn should_log(&self, classified: &Classified, breakglass: bool) -> bool {
        if classified.query_type == "select" && classified.category == Category::Other {
            return false;
        }
        if self.force_breakglass && breakglass {
            return true;
        }
        self.enabled
            && (classified.query_type != "select" || self.query_events)
            && self.categories.contains(&classified.category)
    }
}

/// `BreakglassChecker` (`AU5.11`): the user is in the ARO group
/// `breakglass`, compared byte for byte; never the empty user.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn is_breakglass(conn: &mut PgConnection, user: &str) -> Result<bool, Error> {
    if user.is_empty() {
        return Ok(false);
    }
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM gacl_aro aro
             JOIN gacl_groups_aro_map map ON aro.id = map.aro_id
             JOIN gacl_aro_groups grp ON map.group_id = grp.id
            WHERE grp.value = 'breakglass' AND aro.value = $1) AS "found!""#,
        user
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Who ran the statement (`AU5.12`): the session's `authUser` and
/// `authProvider`, and the patient in hand, the request's or the session's
/// `pid`.
#[derive(Debug, Clone, Default)]
pub struct Actor<'a> {
    /// `authUser`, empty when nobody is signed in.
    pub user: &'a str,
    /// `authProvider`.
    pub group: &'a str,
    /// The patient; only a positive one counts.
    pub patient: Option<i64>,
}

/// `auditSQLEvent` (`AU5.12`): the log row's id when the statement is
/// logged. The row's date is the database clock, its `patient_id` the
/// actor's patient for `patient-record` and 0 otherwise.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query or the write fails.
pub async fn audit_sql_event(
    conn: &mut PgConnection,
    config: &AuditConfig,
    actor: &Actor<'_>,
    statement: &str,
    outcome: bool,
    binds: &[Bind],
) -> Result<Option<i64>, Error> {
    let Some(classified) = classify(statement, binds) else {
        return Ok(None);
    };
    let breakglass = config.force_breakglass && is_breakglass(conn, actor.user).await?;
    if !config.should_log(&classified, breakglass) {
        return Ok(None);
    }
    let patient = if classified.category == Category::PatientRecord {
        actor.patient.filter(|&p| p > 0).unwrap_or(0)
    } else {
        0
    };
    let date = sqlx::query_scalar!(
        r#"SELECT to_char(LOCALTIMESTAMP(0), 'YYYY-MM-DD HH24:MI:SS') AS "date!""#
    )
    .fetch_one(&mut *conn)
    .await?;
    let event = classified.event();
    let mut entry = Entry::new_event(
        &date,
        &event,
        actor.user,
        actor.group,
        outcome,
        &classified.comments,
    );
    entry.category = Some(classified.label);
    entry.patient_id = Some(patient);
    Ok(Some(record(conn, &entry).await?))
}

/// `logHttpRequest`'s event name for a method (`AU5.13`): `GET` reads,
/// `POST`, `PUT`, and `PATCH` update, `DELETE` deletes; any other is a
/// read.
#[must_use]
pub fn http_event(method: &str) -> &'static str {
    match method {
        "POST" | "PUT" | "PATCH" => "http-request-update",
        "DELETE" => "http-request-delete",
        _ => "http-request-select",
    }
}

/// A request to audit (`AU5.13`): what `logHttpRequest` reads from the
/// server and the session.
#[derive(Debug, Clone, Default)]
pub struct HttpRequest<'a> {
    /// The method, such as `GET`.
    pub method: &'a str,
    /// The path (OpenEMR's `SCRIPT_NAME`).
    pub path: &'a str,
    /// The query string, if any.
    pub query: Option<&'a str>,
    /// The session's `authUser`.
    pub user: Option<&'a str>,
    /// The session's `authProvider`.
    pub group: Option<&'a str>,
    /// The session's `pid`.
    pub patient: Option<i64>,
}

/// `logHttpRequest` (`AU5.13`): when audit logging and request events are
/// on, one `log` row for the request, its comment the path and, when there
/// is one, `?` and the query; the session's user, group, and patient, each
/// `NULL` when the session has none.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query or the write fails.
pub async fn http_request_event(
    conn: &mut PgConnection,
    config: &AuditConfig,
    request: &HttpRequest<'_>,
) -> Result<Option<i64>, Error> {
    if !config.enabled || !config.http_request_events {
        return Ok(None);
    }
    let mut comment = request.path.to_owned();
    if let Some(query) = request.query.filter(|q| !q.is_empty()) {
        comment.push('?');
        comment.push_str(query);
    }
    let date = sqlx::query_scalar!(
        r#"SELECT to_char(LOCALTIMESTAMP(0), 'YYYY-MM-DD HH24:MI:SS') AS "date!""#
    )
    .fetch_one(&mut *conn)
    .await?;
    let mut entry = Entry::new_event(&date, http_event(request.method), "", "", true, &comment);
    entry.user = request.user.map(str::to_owned);
    entry.group = request.group.map(str::to_owned);
    entry.patient_id = request.patient;
    Ok(Some(record(conn, &entry).await?))
}
