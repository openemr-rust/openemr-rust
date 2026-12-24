//! OpenEMR's audit log row (`AU5.1`–`AU5.5`): what `EventAuditLogger::newEvent`
//! writes to `log`, and the checksum `LogTablesSink` writes beside it in
//! `log_comment_encrypt`; the API request row in `api_log` (`AU5.6`,
//! `AU5.7`); and the tamper report that recomputes both (`AU5.8`).

use std::fmt::Write as _;

use base64::Engine as _;
use sha1::Sha1;
use sha3::{Digest as _, Sha3_512};
use sqlx::Connection as _;
use sqlx::PgConnection;

use crate::Error;

/// The `log_comment_encrypt.version` OpenEMR 8.6.0 writes.
pub const CHECKSUM_VERSION: i16 = 4;

/// One `log` row, as `Audit\Event` holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// `date`, `Y-m-d H:i:s`.
    pub date: String,
    /// `event`.
    pub event: String,
    /// `category`; `newEvent` uses the event.
    pub category: Option<String>,
    /// `user`.
    pub user: Option<String>,
    /// `groupname`.
    pub group: Option<String>,
    /// `comments`, already base64 as stored.
    pub comments: String,
    /// `user_notes`.
    pub user_notes: String,
    /// `patient_id`.
    pub patient_id: Option<i64>,
    /// `success`.
    pub success: bool,
    /// `log_from`.
    pub log_from: String,
    /// `menu_item_id`.
    pub menu_item_id: Option<i32>,
    /// `ccda_doc_id`.
    pub ccda_doc_id: Option<i32>,
}

impl Entry {
    /// `newEvent($event, $user, $groupname, $success, $comments)` from
    /// OpenEMR's own screens (`log_from` `open-emr`): the comment is stored
    /// base64-encoded (`AU5.2`).
    #[must_use]
    pub fn new_event(
        date: &str,
        event: &str,
        user: &str,
        group: &str,
        success: bool,
        comments: &str,
    ) -> Self {
        Self {
            date: date.to_owned(),
            event: event.to_owned(),
            category: Some(event.to_owned()),
            user: Some(user.to_owned()),
            group: Some(group.to_owned()),
            comments: base64::engine::general_purpose::STANDARD.encode(comments),
            user_notes: String::new(),
            patient_id: None,
            success,
            log_from: "open-emr".to_owned(),
            menu_item_id: None,
            ccda_doc_id: None,
        }
    }

    /// The SHA3-512 hex of the row's values concatenated in column order,
    /// as PHP's `implode('', ...)` joins them: a null is empty, a number
    /// decimal, `crt_user` empty (`AU5.3`).
    #[must_use]
    pub fn checksum(&self) -> String {
        let opt = |v: &Option<String>| v.clone().unwrap_or_default();
        let num = |v: Option<i64>| v.map_or_else(String::new, |n| n.to_string());
        let joined = [
            self.date.clone(),
            self.event.clone(),
            opt(&self.category),
            opt(&self.user),
            opt(&self.group),
            self.comments.clone(),
            self.user_notes.clone(),
            num(self.patient_id),
            if self.success { "1" } else { "0" }.to_owned(),
            String::new(),
            self.log_from.clone(),
            num(self.menu_item_id.map(i64::from)),
            num(self.ccda_doc_id.map(i64::from)),
        ]
        .concat();
        sha3_hex(&joined)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

fn sha3_hex(text: &str) -> String {
    hex(&Sha3_512::digest(text.as_bytes()))
}

/// What an API request adds to its event (`AU5.6`): the `$api` array
/// `EventAuditLogger::recordLogItem` passes on, less what the sink fills in
/// itself (`log_id`, `created_time`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Api {
    /// `user_id`.
    pub user_id: i64,
    /// `client_id`, the OAuth 2 client; empty when there is none.
    pub client_id: String,
    /// `patient_id`.
    pub patient_id: i64,
    /// `ip_address`, as the audit log names the client (`collectIpAddresses`).
    pub ip_address: String,
    /// `method`.
    pub method: String,
    /// `request`.
    pub request: String,
    /// `request_url`.
    pub request_url: Option<String>,
    /// `request_body`.
    pub request_body: Option<String>,
    /// `response`.
    pub response: Option<String>,
}

impl Api {
    /// `checksum_api` (`AU5.7`): the SHA3-512 hex of the `api_log` row's
    /// values in column order, from `log_id` to `created_time`, joined as
    /// PHP's `implode('', ...)` joins them.
    #[must_use]
    pub fn checksum(&self, log_id: i64, created_time: &str) -> String {
        let opt = |v: &Option<String>| v.clone().unwrap_or_default();
        sha3_hex(
            &[
                log_id.to_string(),
                self.user_id.to_string(),
                self.client_id.clone(),
                self.patient_id.to_string(),
                self.ip_address.clone(),
                self.method.clone(),
                self.request.clone(),
                opt(&self.request_url),
                opt(&self.request_body),
                opt(&self.response),
                created_time.to_owned(),
            ]
            .concat(),
        )
    }
}

/// Write a `newEvent` row and its checksum (`AU5.1`, `AU5.4`), dated by the
/// database clock to the second, on `conn`.
///
/// # Errors
///
/// [`Error::Sqlx`] when a write fails.
pub async fn new_event(
    conn: &mut PgConnection,
    event: &str,
    user: &str,
    group: &str,
    success: bool,
    comments: &str,
) -> Result<i64, Error> {
    let date = sqlx::query_scalar!(
        r#"SELECT to_char(LOCALTIMESTAMP(0), 'YYYY-MM-DD HH24:MI:SS') AS "date!""#
    )
    .fetch_one(&mut *conn)
    .await?;
    let entry = Entry::new_event(&date, event, user, group, success, comments);
    record(conn, &entry).await
}

/// Write a standard API request's event (`AU5.16`): event and category
/// `api`, comment "api log", dated by the database clock to the second, with
/// its `api_log` row, all in one transaction.
///
/// # Errors
///
/// [`Error::Sqlx`] when a write fails.
pub async fn api_event(
    conn: &mut PgConnection,
    user: &str,
    group: &str,
    api: &Api,
) -> Result<i64, Error> {
    let mut tx = conn.begin().await?;
    let date = sqlx::query_scalar!(
        r#"SELECT to_char(LOCALTIMESTAMP(0), 'YYYY-MM-DD HH24:MI:SS') AS "date!""#
    )
    .fetch_one(&mut *tx)
    .await?;
    let entry = Entry::new_event(&date, "api", user, group, true, "api log");
    let id = record_api(&mut tx, &entry, api).await?;
    tx.commit().await?;
    Ok(id)
}

/// Write `entry` to `log` and its checksum to `log_comment_encrypt`, as
/// `LogTablesSink::record` does for an entry without API data (`AU5.4`).
///
/// # Errors
///
/// [`Error::Sqlx`] when a write fails.
pub async fn record(conn: &mut PgConnection, entry: &Entry) -> Result<i64, Error> {
    record_with(conn, entry, None).await
}

/// Write an API request's event (`AU5.6`): `entry` to `log`, both
/// checksums to `log_comment_encrypt`, and `api` to `api_log`, its
/// `created_time` the event's `date`.
///
/// # Errors
///
/// [`Error::Sqlx`] when a write fails.
pub async fn record_api(conn: &mut PgConnection, entry: &Entry, api: &Api) -> Result<i64, Error> {
    record_with(conn, entry, Some(api)).await
}

/// The rows of one event, all or none: a `log` row without its checksum is
/// one the tamper report (`AU5.8`) never looks at.
async fn record_with(
    conn: &mut PgConnection,
    entry: &Entry,
    api: Option<&Api>,
) -> Result<i64, Error> {
    let mut tx = conn.begin().await?;
    let conn = &mut *tx;
    let id = sqlx::query_scalar!(
        r#"INSERT INTO log (date, event, category, "user", groupname, comments, user_notes, patient_id,
                            success, crt_user, log_from, menu_item_id, ccda_doc_id)
           VALUES ($1::text::timestamp, $2, $3, $4, $5, $6, $7, $8, $9, '', $10, $11, $12)
           RETURNING id"#,
        entry.date,
        entry.event,
        entry.category,
        entry.user,
        entry.group,
        entry.comments,
        entry.user_notes,
        entry.patient_id,
        i16::from(entry.success),
        entry.log_from,
        entry.menu_item_id,
        entry.ccda_doc_id,
    )
    .fetch_one(&mut *conn)
    .await?;
    let log_id = i32::try_from(id)
        .map_err(|_| Error::Transport("log id exceeds log_comment_encrypt.log_id"))?;
    let checksum_api = api.map_or_else(String::new, |api| api.checksum(id, &entry.date));
    sqlx::query!(
        "INSERT INTO log_comment_encrypt (log_id, encrypt, checksum, checksum_api, version) VALUES ($1, 'No', $2, $3, $4)",
        log_id,
        entry.checksum(),
        checksum_api,
        CHECKSUM_VERSION,
    )
    .execute(&mut *conn)
    .await?;
    if let Some(api) = api {
        sqlx::query!(
            r#"INSERT INTO api_log (log_id, user_id, client_id, patient_id, ip_address, method, request,
                                   request_url, request_body, response, created_time)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11::text::timestamp)"#,
            log_id,
            api.user_id,
            api.client_id,
            api.patient_id,
            api.ip_address,
            api.method,
            api.request,
            api.request_url,
            api.request_body,
            api.response,
            entry.date,
        )
        .execute(&mut *conn)
        .await?;
    }
    tx.commit().await?;
    Ok(id)
}

/// Which of a row's checksums no longer match (`AU5.8`), with the stored
/// (`old`) and recomputed (`new`) values.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Mismatch {
    /// The checksum stored when the row was written.
    pub old: String,
    /// The checksum of the row as it is now.
    pub new: String,
}

/// One line of the tamper report (`AU5.8`); as JSON, tagged by `kind`
/// (`deleted` or `changed`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Tampered {
    /// A `log_comment_encrypt` row whose `log` row is gone.
    Deleted {
        /// `log_comment_encrypt.log_id`.
        log_id: i32,
    },
    /// A `log` row, or its `api_log` row, that no longer matches its checksum.
    Changed {
        /// `log.id`.
        id: i64,
        /// `log.date`, `Y-m-d H:i:s`.
        date: String,
        /// `log.user`.
        user: String,
        /// `log.patient_id`.
        patient_id: String,
        /// `log.comments`, as stored.
        comments: String,
        /// The `log` checksum ("Main"), when it fails.
        main: Option<Mismatch>,
        /// The `api_log` checksum ("API"), when it fails.
        api: Option<Mismatch>,
    },
}

/// The values of one row of the report's query, each as PHP reads it from
/// `MySQL`: text, a null as empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReportRow {
    /// `log.id`; empty when the `log` row is gone.
    pub id: String,
    /// `log_comment_encrypt.log_id`.
    pub log_id_hash: i32,
    /// `log.date`. This and the fields to `ccda_doc_id` are the `log`
    /// columns in `AU5.1` order.
    pub date: String,
    /// `log.event`.
    pub event: String,
    /// `log.category`.
    pub category: String,
    /// `log.user`.
    pub user: String,
    /// `log.groupname`.
    pub groupname: String,
    /// `log.comments`, as stored (`AU5.2`).
    pub comments: String,
    /// `log.user_notes`.
    pub user_notes: String,
    /// `log.patient_id`.
    pub patient_id: String,
    /// `log.success`.
    pub success: String,
    /// `log.crt_user`.
    pub crt_user: String,
    /// `log.log_from`.
    pub log_from: String,
    /// `log.menu_item_id`.
    pub menu_item_id: String,
    /// `log.ccda_doc_id`.
    pub ccda_doc_id: String,
    /// `log_comment_encrypt.checksum`.
    pub checksum: String,
    /// `log_comment_encrypt.checksum_api`.
    pub checksum_api: String,
    /// The `api_log` columns, in `AU5.7` order; empty when there is no row.
    pub api: [String; 11],
}

/// PHP's `empty()` on a string read from the database.
fn php_empty(s: &str) -> bool {
    s.is_empty() || s == "0"
}

impl ReportRow {
    /// What `audit_log_tamper_report.php` makes of the row (`AU5.8`):
    /// `None` when it shows nothing.
    #[must_use]
    pub fn verdict(&self) -> Option<Tampered> {
        if php_empty(&self.id) {
            return Some(Tampered::Deleted {
                log_id: self.log_id_hash,
            });
        }
        if php_empty(&self.checksum) {
            return None;
        }
        let new = if self.checksum.len() < 50 {
            // OpenEMR's legacy form hashes the stored checksum too, so such a
            // row never matches (AU5.8).
            hex(&Sha1::digest(
                [
                    self.date.as_str(),
                    &self.event,
                    &self.user,
                    &self.groupname,
                    &self.comments,
                    &self.patient_id,
                    &self.success,
                    &self.checksum,
                    &self.crt_user,
                ]
                .concat()
                .as_bytes(),
            ))
        } else {
            sha3_hex(
                &[
                    self.date.as_str(),
                    &self.event,
                    &self.category,
                    &self.user,
                    &self.groupname,
                    &self.comments,
                    &self.user_notes,
                    &self.patient_id,
                    &self.success,
                    &self.crt_user,
                    &self.log_from,
                    &self.menu_item_id,
                    &self.ccda_doc_id,
                ]
                .concat(),
            )
        };
        let main = (new != self.checksum).then(|| Mismatch {
            old: self.checksum.clone(),
            new,
        });
        let api = if php_empty(&self.checksum_api) {
            None
        } else {
            let new = sha3_hex(&self.api.concat());
            (new != self.checksum_api).then(|| Mismatch {
                old: self.checksum_api.clone(),
                new,
            })
        };
        (main.is_some() || api.is_some()).then(|| Tampered::Changed {
            id: self.id.parse().unwrap_or_default(),
            date: self.date.clone(),
            user: self.user.clone(),
            patient_id: self.patient_id.clone(),
            comments: self.comments.clone(),
            main,
            api,
        })
    }
}

/// How many entries one tamper report checks, as in OpenEMR (`AU5.8`).
pub const REPORT_ROWS: i64 = 5000;

/// What a tamper report found, and whether it looked at everything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The entries that do not match, in the order asked for.
    pub lines: Vec<Tampered>,
    /// Whether every entry asked for was checked: `false` when there are more
    /// than [`REPORT_ROWS`], and nothing is known of the rest.
    pub complete: bool,
}

/// The tamper report from `from` to `to` (`Y-m-d H:i:s`, both
/// inclusive) (`AU5.8`): `getEvents`' rows, newest `log_id` first, at
/// most [`REPORT_ROWS`], each judged by [`ReportRow::verdict`]. A row whose `log`
/// row is gone is always in range.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn tamper_report(conn: &mut PgConnection, from: &str, to: &str) -> Result<Report, Error> {
    tamper_report_filtered(conn, from, to, &Filters::default()).await
}

/// The report's column to sort by (`AU5.9`), as its headers set `sortby`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    /// `date`.
    Date,
    /// `event`.
    Event,
    /// `user`.
    User,
    /// `groupname`.
    Groupname,
    /// `patient_id`.
    PatientId,
    /// `success`.
    Success,
    /// `comments`.
    Comments,
    /// `checksum`: the stored one, `log_comment_encrypt.checksum`.
    Checksum,
}

impl SortBy {
    /// The `sortby` value, or `None` for one the report does not offer.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "date" => Self::Date,
            "event" => Self::Event,
            "user" => Self::User,
            "groupname" => Self::Groupname,
            "patient_id" => Self::PatientId,
            "success" => Self::Success,
            "comments" => Self::Comments,
            "checksum" => Self::Checksum,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Date => "date",
            Self::Event => "event",
            Self::User => "user",
            Self::Groupname => "groupname",
            Self::PatientId => "patient_id",
            Self::Success => "success",
            Self::Comments => "comments",
            Self::Checksum => "checksum",
        }
    }
}

/// The tamper report's filters (`AU5.9`), each off when `None` or empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filters {
    /// `form_user`: a `LIKE` pattern for `log.user`.
    pub user: Option<String>,
    /// `form_pid`: a `LIKE` pattern for `log.patient_id`.
    pub patient: Option<String>,
    /// `eventname`: `log.event` starts with it (a `LIKE` prefix).
    pub event: Option<String>,
    /// `sortby`: ascending, instead of newest `log_id` first.
    pub sort_by: Option<SortBy>,
}

fn filter(value: Option<&String>) -> Option<&str> {
    value.map(String::as_str).filter(|v| !v.is_empty())
}

/// [`tamper_report`] with `getEvents`' filters (`AU5.9`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn tamper_report_filtered(
    conn: &mut PgConnection,
    from: &str,
    to: &str,
    filters: &Filters,
) -> Result<Report, Error> {
    const TS: &str = "YYYY-MM-DD HH24:MI:SS";
    // One more than is checked, to know whether there are more.
    let mut rows = sqlx::query!(
        r#"SELECT * FROM (SELECT DISTINCT
                  coalesce(l.id::text, '') AS "id!", el.log_id AS "log_id_hash!",
                  coalesce(to_char(l.date, $3), '') AS "date!", coalesce(l.event, '') AS "event!",
                  coalesce(l.category, '') AS "category!", coalesce(l."user", '') AS "user!",
                  coalesce(l.groupname, '') AS "groupname!", coalesce(l.comments, '') AS "comments!",
                  coalesce(l.user_notes, '') AS "user_notes!", coalesce(l.patient_id::text, '') AS "patient_id!",
                  coalesce(l.success::text, '') AS "success!", coalesce(l.crt_user, '') AS "crt_user!",
                  coalesce(l.log_from, '') AS "log_from!", coalesce(l.menu_item_id::text, '') AS "menu_item_id!",
                  coalesce(l.ccda_doc_id::text, '') AS "ccda_doc_id!",
                  coalesce(el.checksum, '') AS "checksum!", coalesce(el.checksum_api, '') AS "checksum_api!",
                  coalesce(al.log_id::text, '') AS "a_log_id!", coalesce(al.user_id::text, '') AS "a_user_id!",
                  coalesce(al.client_id, '') AS "a_client_id!", coalesce(al.patient_id::text, '') AS "a_patient_id!",
                  coalesce(al.ip_address, '') AS "a_ip_address!", coalesce(al.method, '') AS "a_method!",
                  coalesce(al.request, '') AS "a_request!", coalesce(al.request_url, '') AS "a_request_url!",
                  coalesce(al.request_body, '') AS "a_request_body!", coalesce(al.response, '') AS "a_response!",
                  coalesce(to_char(al.created_time, $3), '') AS "a_created_time!",
                  l.date AS s_date, l.event AS s_event, l."user" AS s_user, l.groupname AS s_groupname,
                  l.patient_id AS s_patient_id, l.success AS s_success, l.comments AS s_comments
             FROM log_comment_encrypt el
             LEFT JOIN log l ON el.log_id = l.id
             LEFT JOIN api_log al ON el.log_id = al.log_id
            WHERE (l.date IS NULL OR (l.date >= $1::text::timestamp AND l.date <= $2::text::timestamp))
              AND ($4::text IS NULL OR l."user" LIKE $4 COLLATE openemr_ci)
              AND ($5::text IS NULL OR l.patient_id::text LIKE $5 COLLATE openemr_ci)
              AND ($6::text IS NULL OR l.event LIKE $6 || '%' COLLATE openemr_ci)
            ) r
            ORDER BY
              CASE WHEN $7 = 'date' THEN r.s_date END NULLS FIRST,
              CASE WHEN $7 = 'event' THEN r.s_event END COLLATE openemr_ci NULLS FIRST,
              CASE WHEN $7 = 'user' THEN r.s_user END COLLATE openemr_ci NULLS FIRST,
              CASE WHEN $7 = 'groupname' THEN r.s_groupname END COLLATE openemr_ci NULLS FIRST,
              CASE WHEN $7 = 'patient_id' THEN r.s_patient_id END NULLS FIRST,
              CASE WHEN $7 = 'success' THEN r.s_success END NULLS FIRST,
              CASE WHEN $7 = 'comments' THEN r.s_comments END COLLATE openemr_ci NULLS FIRST,
              CASE WHEN $7 = 'checksum' THEN r."checksum!" END COLLATE openemr_ci NULLS FIRST,
              r."log_id_hash!" DESC
            LIMIT $8"#,
        from,
        to,
        TS,
        filter(filters.user.as_ref()),
        filter(filters.patient.as_ref()),
        filter(filters.event.as_ref()),
        filters.sort_by.map_or("", SortBy::name),
        REPORT_ROWS + 1,
    )
    .fetch_all(&mut *conn)
    .await?;
    let checked = usize::try_from(REPORT_ROWS).unwrap_or(usize::MAX);
    let complete = rows.len() <= checked;
    rows.truncate(checked);
    let lines = rows
        .into_iter()
        .filter_map(|r| {
            ReportRow {
                id: r.id,
                log_id_hash: r.log_id_hash,
                date: r.date,
                event: r.event,
                category: r.category,
                user: r.user,
                groupname: r.groupname,
                comments: r.comments,
                user_notes: r.user_notes,
                patient_id: r.patient_id,
                success: r.success,
                crt_user: r.crt_user,
                log_from: r.log_from,
                menu_item_id: r.menu_item_id,
                ccda_doc_id: r.ccda_doc_id,
                checksum: r.checksum,
                checksum_api: r.checksum_api,
                api: [
                    r.a_log_id,
                    r.a_user_id,
                    r.a_client_id,
                    r.a_patient_id,
                    r.a_ip_address,
                    r.a_method,
                    r.a_request,
                    r.a_request_url,
                    r.a_request_body,
                    r.a_response,
                    r.a_created_time,
                ],
            }
            .verdict()
        })
        .collect();
    Ok(Report { lines, complete })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api() -> Api {
        Api {
            user_id: 9401,
            client_id: "Q1xV-client".to_owned(),
            patient_id: 42,
            ip_address: "198.51.100.7".to_owned(),
            method: "GET".to_owned(),
            request: "/fhir/Patient".to_owned(),
            request_url: Some("https://example.test/apis/default/fhir/Patient?_id=1".to_owned()),
            request_body: Some(String::new()),
            response: Some(r#"{"resourceType":"Bundle"}"#.to_owned()),
        }
    }

    // From PHP 8.6: tests/fixtures/audit-api-golden.php.
    #[test]
    fn api_checksums_match_openemrs() {
        assert_eq!(
            api().checksum(123, "2026-12-06 01:50:00"),
            "bed9fa6f2e56a54476b3bfa100740d242c6baf669ae50c099a2fec12954602e796aff8aaa99fba94e0bc7eff89c27d355edd1d876c16eafdba18022b35823b46"
        );
        let bare = Api {
            client_id: String::new(),
            patient_id: 0,
            request_url: None,
            request_body: None,
            response: Some("caf\u{e9}".to_owned()),
            ..api()
        };
        assert_eq!(
            bare.checksum(123, "2026-12-06 01:50:00"),
            "6e497f54d63daabeea57af002a70166c2831daf79fb71a9aac4cfc0acb47289714d23750255218eee33482d125a4747bdb4772aa818cdfe0d560672533d70a48"
        );
    }

    #[test]
    fn the_report_judges_rows_as_openemr_does() {
        let entry = Entry::new_event(
            "2026-12-06 01:50:00",
            "login",
            "lena",
            "Default",
            true,
            "ok",
        );
        let good = ReportRow {
            id: "7".to_owned(),
            log_id_hash: 7,
            date: entry.date.clone(),
            event: entry.event.clone(),
            category: "login".to_owned(),
            user: "lena".to_owned(),
            groupname: "Default".to_owned(),
            comments: entry.comments.clone(),
            success: "1".to_owned(),
            log_from: "open-emr".to_owned(),
            checksum: entry.checksum(),
            ..ReportRow::default()
        };
        assert_eq!(good.verdict(), None);
        assert_eq!(
            ReportRow {
                id: String::new(),
                ..good.clone()
            }
            .verdict(),
            Some(Tampered::Deleted { log_id: 7 })
        );
        assert_eq!(
            ReportRow {
                checksum: String::new(),
                user: "eve".to_owned(),
                ..good.clone()
            }
            .verdict(),
            None
        );
        let Some(Tampered::Changed {
            main: Some(m),
            api: None,
            ..
        }) = ReportRow {
            user: "eve".to_owned(),
            ..good.clone()
        }
        .verdict()
        else {
            panic!("an edited user is a Main failure");
        };
        assert_eq!(m.old, entry.checksum());
        // Legacy SHA-1 rows: PHP 8.6 gives this value, and it never equals the stored checksum.
        let legacy = ReportRow {
            date: "2019-01-02 03:04:05".to_owned(),
            event: "login".to_owned(),
            user: "admin".to_owned(),
            groupname: "Default".to_owned(),
            comments: "success".to_owned(),
            success: "1".to_owned(),
            checksum: "abc".to_owned(),
            ..good.clone()
        };
        let Some(Tampered::Changed { main: Some(m), .. }) = legacy.verdict() else {
            panic!("legacy rows always fail");
        };
        assert_eq!(m.new, "8adbe832643fc35e70f0e3c632b1c124bbf88091");
        // API rows.
        let a = api();
        let stored = a.checksum(7, &good.date);
        let mut with_api = ReportRow {
            checksum_api: stored.clone(),
            api: [
                "7".to_owned(),
                "9401".to_owned(),
                a.client_id.clone(),
                "42".to_owned(),
                a.ip_address.clone(),
                a.method.clone(),
                a.request.clone(),
                a.request_url.clone().unwrap_or_default(),
                String::new(),
                a.response.clone().unwrap_or_default(),
                good.date.clone(),
            ],
            ..good.clone()
        };
        assert_eq!(with_api.verdict(), None);
        with_api.api[9] = "{}".to_owned();
        let Some(Tampered::Changed {
            main: None,
            api: Some(m),
            ..
        }) = with_api.verdict()
        else {
            panic!("an edited response is an API failure");
        };
        assert_eq!(m.old, stored);
    }

    // From PHP 8.6: hash('sha3-512', implode('', $logData)) as LogTablesSink computes it.
    #[test]
    fn checksums_match_openemrs() {
        let ok = Entry::new_event(
            "2026-12-05 22:45:00",
            "login",
            "lena",
            "Default",
            true,
            "success: 198.51.100.7",
        );
        assert_eq!(ok.comments, "c3VjY2VzczogMTk4LjUxLjEwMC43");
        assert_eq!(
            ok.checksum(),
            "6de6b93877e129eaf3bdf34926f3980beef1f7ef8fdce437ae9658a7f080a705f8804340f6747a9ee1e2c4281810c89e73c7b93299d4f0c4a7cdac939e99d462"
        );
        let failed = Entry::new_event(
            "2026-12-05 22:46:01",
            "login",
            "mallory",
            "",
            false,
            "failure: 198.51.100.7. user not found",
        );
        assert_eq!(
            failed.comments,
            "ZmFpbHVyZTogMTk4LjUxLjEwMC43LiB1c2VyIG5vdCBmb3VuZA=="
        );
        assert_eq!(
            failed.checksum(),
            "634cbe3d97bc8c6c139dfc705520c1a14e84283db43e88bb42d9f510155d96e070e0bc3609e1bf08d0c6e1889f2dfc370790705924c789b97a8105a830d811cd"
        );
        let mut full = Entry::new_event(
            "2026-12-05 22:47:02",
            "auth",
            "lena",
            "Default",
            false,
            "Auth failure: 1.2.3.4. user password incorrect \u{e9}",
        );
        full.patient_id = Some(42);
        full.menu_item_id = Some(7);
        full.ccda_doc_id = Some(9);
        assert_eq!(
            full.comments,
            "QXV0aCBmYWlsdXJlOiAxLjIuMy40LiB1c2VyIHBhc3N3b3JkIGluY29ycmVjdCDDqQ=="
        );
        assert_eq!(
            full.checksum(),
            "9fb4de9aef3a00cfae28e63dde3ec8327d10739892960687b2b2bcf1e4dcf3509e98aa6dff92662f20dee66acac580a7cbb21531860909e9aee4bb0b344dd978"
        );
    }
}
