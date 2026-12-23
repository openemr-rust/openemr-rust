//! Patients as OpenEMR's `PatientService::search` returns them
//! (`spec/api` `AP6.44`–`AP6.46`).

use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use std::collections::HashMap;
use uuid::Uuid;

use crate::Error;
use crate::password::comb_uuid;
use crate::records::{Bind, Table, columns, objects, stored};

/// How a search value is compared with its column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    /// `LIKE '%value%'`, without regard to case or accents; `%` and `_`
    /// in the value are wildcards.
    Contains,
    /// The column, as text, equals the value exactly.
    Exact,
}

/// A patient search: conditions on `patient_data` columns (this schema's
/// names, the caller's constants), the sort, and the page.
#[derive(Debug, Clone, Default)]
pub struct Search {
    /// Column, comparison, and value; every one to hold.
    pub conditions: Vec<(&'static str, Match, String)>,
    /// Column and whether ascending, in order.
    pub sort: Vec<(&'static str, bool)>,
    /// At most this many patients, `0` for all.
    pub limit: i64,
    /// Skip this many.
    pub offset: i64,
}

/// The sort columns compared as text, without regard to case.
const TEXT_SORT: [&str; 15] = [
    "pubpid",
    "title",
    "fname",
    "lname",
    "mname",
    "sex",
    "street",
    "city",
    "state",
    "postal_code",
    "country_code",
    "phone_home",
    "phone_cell",
    "phone_biz",
    "email",
];

/// The ` WHERE …` of `search` on alias `t`, and its values. Patients
/// without a uuid are never found (`COUNT(DISTINCT uuid)` leaves them out).
fn where_sql(search: &Search) -> (String, Vec<Bind>) {
    let mut conditions = vec!["t.uuid IS NOT NULL".to_owned()];
    let mut binds = Vec::new();
    for (column, how, value) in &search.conditions {
        match how {
            Match::Contains => {
                binds.push(Bind::Text(format!("%{value}%")));
                conditions.push(format!(
                    "t.\"{column}\" COLLATE openemr_ci LIKE ${}",
                    binds.len()
                ));
            }
            Match::Exact => {
                binds.push(Bind::Text(value.clone()));
                conditions.push(format!("t.\"{column}\"::text = ${}", binds.len()));
            }
        }
    }
    (format!(" WHERE {}", conditions.join(" AND ")), binds)
}

/// The ` ORDER BY …` of `search`: MySQL's order (nulls first ascending,
/// text without regard to case), then the uuid.
fn order_sql(search: &Search) -> String {
    let mut terms: Vec<String> = search
        .sort
        .iter()
        .map(|(column, ascending)| {
            let collate = if TEXT_SORT.contains(column) {
                " COLLATE openemr_ci"
            } else {
                ""
            };
            let direction = if *ascending {
                "ASC NULLS FIRST"
            } else {
                "DESC NULLS LAST"
            };
            format!("t.\"{column}\"{collate} {direction}")
        })
        .collect();
    terms.push("t.uuid".to_owned());
    format!(" ORDER BY {}", terms.join(", "))
}

/// How many patients `search` finds, without its page.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn count(conn: &mut PgConnection, search: &Search) -> Result<i64, Error> {
    let (clause, binds) = where_sql(search);
    let select = format!("SELECT count(*) AS n FROM patient_data t{clause}");
    let rows = objects(conn, select, binds).await?;
    Ok(rows
        .first()
        .and_then(|r| r.get("n"))
        .and_then(Value::as_i64)
        .unwrap_or(0))
}

/// The patients of `search`'s page, and one more when there is one, in
/// order, each as [`hydrate`] makes it.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn page(
    conn: &mut PgConnection,
    search: &Search,
    date_format: u8,
) -> Result<Vec<Map<String, Value>>, Error> {
    let (clause, binds) = where_sql(search);
    let mut select = format!(
        "SELECT t.id FROM patient_data t{clause}{}",
        order_sql(search)
    );
    if search.limit > 0 {
        select = format!("{select} LIMIT {}", search.limit + 1);
    }
    if search.offset > 0 {
        select = format!("{select} OFFSET {}", search.offset);
    }
    let ids: Vec<i64> = objects(conn, select, binds)
        .await?
        .iter()
        .filter_map(|r| r.get("id").and_then(Value::as_i64))
        .collect();
    patients(conn, &ids, date_format).await
}

/// How a FHIR text search compares a value (`fhir:FH7.18`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Text {
    /// The start of the column, without regard to case or accents.
    Starts,
    /// Anywhere in it, likewise.
    Contains,
    /// The whole of it, likewise.
    Whole,
    /// The whole of it, with case.
    Exact,
}

/// How a birth date compares with a period (`fhir:FH7.19`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Born {
    /// Inside it.
    In,
    /// Outside it.
    Outside,
    /// After its end.
    After,
    /// Before its start.
    Before,
    /// From its start on.
    From,
    /// Up to its end.
    Until,
}

/// One condition of a FHIR search, true when any of its values holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Criterion {
    /// Any of the columns (the caller's constants) matches any value.
    Text(&'static [&'static str], Text, Vec<String>),
    /// The uuid is one of these.
    Uuid(Vec<Uuid>),
    /// Every one of the patient's columns, and of an active additional
    /// address, is empty (`true`), or one has a value (`false`)
    /// (`fhir:FH7.321`).
    Missing(&'static [&'static str], &'static [&'static str], bool),
    /// The patient's provider, a user with an NPI, has one of these uuids
    /// (`fhir:FH7.320`).
    Provider(Vec<Uuid>),
    /// Any of the patient's columns, or those of an active additional
    /// address, matches any value (`fhir:FH7.319`).
    Address(
        &'static [&'static str],
        &'static [&'static str],
        Text,
        Vec<String>,
    ),
    /// The birth date meets any of these: how, and the period's first and
    /// last day, `YYYY-MM-DD`.
    Born(Vec<(Born, String, String)>),
    /// The last change meets any of these: how, and the period's first and
    /// last instant, `YYYY-MM-DD HH:MM:SS.ffffff`, with the zone it was given
    /// in, if any (`fhir:FH7.312`).
    Changed(Vec<(Born, String, String)>),
}

/// `value` with `LIKE`'s wildcards made ordinary.
fn literal(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// The SQL for `column`, a date, meeting a period whose first and last days
/// are the bound values `a` and `b`.
pub(crate) fn day_sql(column: &str, how: Born, (a, b): (usize, usize)) -> String {
    let (a, b) = (format!("${a}::text::date"), format!("${b}::text::date"));
    // Both are mentioned, so that each bound value has a type.
    let both = format!("({a} <= {b})");
    let met = match how {
        Born::In => format!("{column} BETWEEN {a} AND {b}"),
        Born::Outside => format!("{column} NOT BETWEEN {a} AND {b}"),
        Born::After => format!("{column} > {b}"),
        Born::Before => format!("{column} < {a}"),
        Born::From => format!("{column} >= {a}"),
        Born::Until => format!("{column} <= {b}"),
    };
    format!("({met} AND {both})")
}

/// The SQL of the instant bound as `$n`, in the server's time: one given in
/// a zone is moved to the server's.
fn instant(n: usize, text: &str) -> String {
    const LOCAL: usize = "YYYY-MM-DD HH:MM:SS.ffffff".len();
    if text.len() > LOCAL {
        format!("(${n}::text::timestamptz AT TIME ZONE current_setting('TimeZone'))")
    } else {
        format!("${n}::text::timestamp")
    }
}

/// The SQL for `column`, a timestamp, meeting a period whose first and last
/// instants are `a` and `b`, as SQL.
pub(crate) fn instant_sql(column: &str, how: Born, (a, b): (&str, &str)) -> String {
    // Both are mentioned, so that each bound value has a type.
    let met = match how {
        Born::In => format!("{column} BETWEEN {a} AND {b}"),
        Born::Outside => format!("{column} NOT BETWEEN {a} AND {b}"),
        Born::After => format!("{column} > {b}"),
        Born::Before => format!("{column} < {a}"),
        Born::From => format!("{column} >= {a}"),
        Born::Until => format!("{column} <= {b}"),
    };
    format!("({met} AND {a} <= {b})")
}

/// The SQL of [`Criterion::Missing`] on alias `t`.
fn missing_sql(columns: &[&str], theirs: &[&str], missing: bool) -> String {
    let empty = |column: String| format!("({column} IS NULL OR trim({column}::text) = '')");
    let own: Vec<String> = columns
        .iter()
        .map(|c| empty(format!("t.\"{c}\"")))
        .collect();
    let listed: Vec<String> = theirs.iter().map(|c| empty(format!("a.\"{c}\""))).collect();
    let address = |test: String| {
        format!(
            "EXISTS (SELECT 1 FROM contact c \
               JOIN contact_address ca ON ca.contact_id = c.id AND ca.status = 'A' \
               JOIN addresses a ON a.id = ca.address_id \
               WHERE c.foreign_table_name = 'patient_data' AND c.foreign_id = t.pid \
               AND {test})"
        )
    };
    if missing {
        let mut all = own;
        if !listed.is_empty() {
            let none = format!("NOT {}", address("TRUE".to_owned()));
            all.push(format!(
                "({none} OR {})",
                address(format!("({})", listed.join(" AND ")))
            ));
        }
        format!("({})", all.join(" AND "))
    } else {
        let mut some: Vec<String> = own.iter().map(|e| format!("NOT {e}")).collect();
        if !listed.is_empty() {
            let filled: Vec<String> = listed.iter().map(|e| format!("NOT {e}")).collect();
            some.push(address(format!("({})", filled.join(" OR "))));
        }
        format!("({})", some.join(" OR "))
    }
}

/// The SQL of `criterion` on alias `t`, its values added to `binds`.
fn criterion_sql(criterion: &Criterion, binds: &mut Vec<Bind>) -> String {
    let mut bind = |value: Bind| {
        binds.push(value);
        binds.len()
    };
    let mut any = Vec::new();
    match criterion {
        Criterion::Text(columns, how, values) => {
            for value in values {
                let n = bind(Bind::Text(match how {
                    Text::Starts => format!("{}%", literal(value)),
                    Text::Contains => format!("%{}%", literal(value)),
                    Text::Whole => literal(value),
                    Text::Exact => value.clone(),
                }));
                for column in *columns {
                    any.push(match how {
                        Text::Exact => format!("t.\"{column}\"::text COLLATE \"C\" = ${n}"),
                        _ => format!("t.\"{column}\"::text COLLATE openemr_ci LIKE ${n}"),
                    });
                }
            }
        }
        Criterion::Address(columns, theirs, how, values) => {
            for value in values {
                let n = bind(Bind::Text(match how {
                    Text::Starts => format!("{}%", literal(value)),
                    Text::Contains => format!("%{}%", literal(value)),
                    Text::Whole => literal(value),
                    Text::Exact => value.clone(),
                }));
                let test = |column: String| match how {
                    Text::Exact => format!("{column}::text COLLATE \"C\" = ${n}"),
                    _ => format!("{column}::text COLLATE openemr_ci LIKE ${n}"),
                };
                for column in *columns {
                    any.push(test(format!("t.\"{column}\"")));
                }
                let listed: Vec<String> =
                    theirs.iter().map(|c| test(format!("a.\"{c}\""))).collect();
                any.push(format!(
                    "EXISTS (SELECT 1 FROM contact c \
                       JOIN contact_address ca ON ca.contact_id = c.id AND ca.status = 'A' \
                       JOIN addresses a ON a.id = ca.address_id \
                       WHERE c.foreign_table_name = 'patient_data' AND c.foreign_id = t.pid \
                       AND ({}))",
                    listed.join(" OR ")
                ));
            }
        }
        Criterion::Missing(columns, theirs, missing) => {
            any.push(missing_sql(columns, theirs, *missing));
        }
        Criterion::Provider(uuids) => {
            for uuid in uuids {
                let n = bind(Bind::Uuid(*uuid));
                any.push(format!(
                    "EXISTS (SELECT 1 FROM users u WHERE u.id = t.providerid \
                       AND u.npi IS NOT NULL AND u.npi <> '' AND u.uuid = ${n})"
                ));
            }
        }
        Criterion::Uuid(uuids) => {
            for uuid in uuids {
                any.push(format!("t.uuid = ${}", bind(Bind::Uuid(*uuid))));
            }
        }
        Criterion::Born(periods) => {
            for (how, first, last) in periods {
                let a = bind(Bind::Text(first.clone()));
                let b = bind(Bind::Text(last.clone()));
                any.push(day_sql("t.dob", *how, (a, b)));
            }
        }
        Criterion::Changed(periods) => {
            for (how, first, last) in periods {
                let a = instant(bind(Bind::Text(first.clone())), first);
                let b = instant(bind(Bind::Text(last.clone())), last);
                any.push(instant_sql("t.last_updated", *how, (&a, &b)));
            }
        }
    }
    if any.is_empty() {
        "FALSE".to_owned()
    } else {
        format!("({})", any.join(" OR "))
    }
}

/// The patients meeting every criterion, in the order of `order` (each a
/// `patient_data` column, the caller's constant, and whether ascending, as
/// MySQL orders them: nulls first going up, text without regard to case) and
/// then by uuid, at most `limit` of them after `offset` (both `0` for
/// all), each as [`hydrate`] makes it (`fhir:FH7.318`).
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn matching(
    conn: &mut PgConnection,
    criteria: &[Criterion],
    order: &[(&'static str, bool)],
    (limit, offset): (i64, i64),
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    let mut conditions = vec!["t.uuid IS NOT NULL".to_owned()];
    for criterion in criteria {
        conditions.push(criterion_sql(criterion, &mut binds));
    }
    let mut sorted: Vec<String> = order
        .iter()
        .map(|(column, up)| {
            let text = !matches!(*column, "dob" | "last_updated" | "date" | "regdate");
            let collated = if text { " COLLATE openemr_ci" } else { "" };
            let how = if *up {
                "ASC NULLS FIRST"
            } else {
                "DESC NULLS LAST"
            };
            format!("t.\"{column}\"{collated} {how}")
        })
        .collect();
    sorted.push("t.uuid".to_owned());
    let mut select = format!(
        "SELECT t.id FROM patient_data t WHERE {} ORDER BY {}",
        conditions.join(" AND "),
        sorted.join(", ")
    );
    if limit > 0 {
        select = format!("{select} LIMIT {limit} OFFSET {}", offset.max(0));
    }
    let ids: Vec<i64> = objects(conn, select, binds)
        .await?
        .iter()
        .filter_map(|r| r.get("id").and_then(Value::as_i64))
        .collect();
    patients(conn, &ids, 0).await
}

/// The patient whose uuid is `uuid`, as [`hydrate`] makes it.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn by_uuid(
    conn: &mut PgConnection,
    uuid: Uuid,
    date_format: u8,
) -> Result<Option<Map<String, Value>>, Error> {
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM patient_data WHERE uuid = $1")
        .bind(uuid)
        .fetch_all(&mut *conn)
        .await?;
    Ok(patients(conn, &ids, date_format).await?.into_iter().next())
}

/// The patients with `ids`, in that order.
async fn patients(
    conn: &mut PgConnection,
    ids: &[i64],
    date_format: u8,
) -> Result<Vec<Map<String, Value>>, Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let select = format!(
        "SELECT {}, (SELECT u.uuid::text FROM users u WHERE u.id = t.providerid \
           AND u.npi IS NOT NULL AND u.npi <> '') AS provider_uuid \
         FROM patient_data t WHERE t.id = ANY($1)",
        columns(conn, Table::PatientData).await?.join(", ")
    );
    let rows = objects(conn, select, vec![Bind::Ints(ids.to_vec())]).await?;
    let by_id: HashMap<i64, &Map<String, Value>> = rows
        .iter()
        .filter_map(|r| Some((r.get("id")?.as_i64()?, r)))
        .collect();
    let mut out = Vec::new();
    for id in ids {
        let Some(&row) = by_id.get(id) else {
            continue;
        };
        let pid = row.get("pid").and_then(Value::as_i64).unwrap_or(0);
        let histories = objects(
            conn,
            "SELECT h.uuid::text AS uuid, h.history_type_key AS kind, \
                    h.previous_name_first, h.previous_name_prefix, h.previous_name_middle, \
                    h.previous_name_last, h.previous_name_suffix, \
                    to_char(h.previous_name_enddate, 'YYYY-MM-DD') AS previous_name_enddate \
               FROM patient_history h WHERE h.pid = $1 ORDER BY h.id"
                .to_owned(),
            vec![Bind::Int(pid)],
        )
        .await?;
        let addresses = objects(
            conn,
            "SELECT a.id, c.id AS contact_id, ca.id AS contact_address_id, \
                    COALESCE(to_char(ca.period_start, 'YYYY-MM-DD HH24:MI:SS'), \
                             to_char(CURRENT_DATE, 'YYYY-MM-DD') || ' 00:00:00') AS period_start, \
                    to_char(ca.period_end, 'YYYY-MM-DD HH24:MI:SS') AS period_end, \
                    COALESCE(ca.type, 'both') AS type, COALESCE(ca.\"use\", 'home') AS \"use\", \
                    0 AS priority, COALESCE(a.line1, '') AS line1, COALESCE(a.line2, '') AS line2, \
                    COALESCE(a.city, '') AS city, COALESCE(a.district, '') AS district, \
                    COALESCE(a.state, '') AS state, COALESCE(a.zip, '') AS postal_code, \
                    COALESCE(a.country, '') AS country_code \
               FROM contact c \
               JOIN contact_address ca ON c.id = ca.contact_id \
               JOIN addresses a ON ca.address_id = a.id \
              WHERE ca.status = 'A' AND c.foreign_table_name = 'patient_data' AND c.foreign_id = $1 \
              ORDER BY ca.id"
                .to_owned(),
            vec![Bind::Int(pid)],
        )
        .await?;
        out.push(hydrate(row.clone(), &histories, &addresses, date_format));
    }
    Ok(out)
}

/// The suffix written at the end of a last name (`AP6.45`): its last word,
/// after at least one other.
fn suffix_in(lname: &str) -> Option<&'static str> {
    let mut words = lname
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty());
    words.next()?;
    let last = words.next_back()?;
    let titles = ["Jr", "Jr.", "Sr", "Sr."];
    // In capitals only: "Ii", for one, is a surname.
    let numerals = ["II", "III", "IV"];
    titles
        .into_iter()
        .find(|t| t.eq_ignore_ascii_case(last))
        .or_else(|| numerals.into_iter().find(|n| *n == last))
}

/// PHP's `empty` for a value from the database.
fn php_empty(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.is_empty() || s == "0",
        Some(Value::Number(n)) => n.as_f64() == Some(0.0),
        Some(Value::Bool(b)) => !b,
        Some(_) => false,
    }
}

/// The text of `key` in `row`, `""` when null or absent.
fn text<'a>(row: &'a Map<String, Value>, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or("")
}

/// A previous name as `PatientNameHistoryService::formatPreviousName`
/// writes it, `date_format` the `date_display_format` global.
#[must_use]
pub fn formatted_name(name: &Map<String, Value>, date_format: u8) -> String {
    let date = text(name, "previous_name_enddate");
    let date = if date == "0000-00-00" {
        String::new()
    } else if date.len() < 10 {
        date.to_owned()
    } else {
        let (y, m, d) = (&date[0..4], &date[5..7], &date[8..10]);
        match date_format {
            1 => format!("{m}/{d}/{y}"),
            2 => format!("{d}/{m}/{y}"),
            _ => format!("{y}-{m}-{d}"),
        }
    };
    let part = |key: &str| (!php_empty(name.get(key))).then(|| text(name, key));
    let mut out = String::new();
    if let Some(prefix) = part("previous_name_prefix") {
        out.push_str(prefix);
        out.push(' ');
    }
    out.push_str(text(name, "previous_name_first"));
    match part("previous_name_middle") {
        Some(middle) => {
            out.push(' ');
            out.push_str(middle);
            out.push(' ');
        }
        None => out.push(' '),
    }
    out.push_str(text(name, "previous_name_last"));
    if let Some(suffix) = part("previous_name_suffix") {
        out.push(' ');
        out.push_str(suffix);
    }
    if !date.is_empty() && date != "0" {
        out.push(' ');
        out.push_str(&date);
    }
    out.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A patient row made into OpenEMR's record (`hydrateSearchResultsFromQueryResource`):
/// the suffix, `provider_uuid`, the name history, and the addresses, each
/// once (`AP6.45`).
#[must_use]
pub fn hydrate(
    mut patient: Map<String, Value>,
    histories: &[Map<String, Value>],
    addresses: &[Map<String, Value>],
    date_format: u8,
) -> Map<String, Value> {
    if php_empty(patient.get("suffix")) {
        let found = suffix_in(text(&patient, "lname"));
        patient.insert("suffix".to_owned(), found.map_or(Value::Null, |s| json!(s)));
    }
    let provider = patient.remove("provider_uuid").unwrap_or(Value::Null);
    patient.insert("provider_uuid".to_owned(), provider);
    let mut initial = Map::new();
    for (key, value) in [
        ("id", Value::Null),
        ("contact_id", Value::Null),
        ("contact_address_id", Value::Null),
        (
            "period_start",
            patient.get("date").cloned().unwrap_or(Value::Null),
        ),
        ("period_end", Value::Null),
        ("type", json!("both")),
        ("use", json!("home")),
        ("priority", json!(0)),
    ] {
        initial.insert(key.to_owned(), value);
    }
    for (key, column) in [
        ("line1", "street"),
        ("line2", "street_line_2"),
        ("city", "city"),
        ("district", "county"),
        ("state", "state"),
        ("postal_code", "postal_code"),
        ("country_code", "country_code"),
    ] {
        let value = patient
            .get(column)
            .filter(|v| !v.is_null())
            .cloned()
            .unwrap_or(json!(""));
        initial.insert(key.to_owned(), value);
    }
    let mut names = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for history in histories
        .iter()
        .filter(|h| text(h, "kind") == "name_history")
    {
        if let Some(uuid) = history.get("uuid").and_then(Value::as_str) {
            if seen.contains(&uuid) {
                continue;
            }
            seen.push(uuid);
        }
        let mut name = Map::new();
        for key in [
            "previous_name_first",
            "previous_name_prefix",
            "previous_name_middle",
            "previous_name_last",
            "previous_name_suffix",
            "previous_name_enddate",
        ] {
            name.insert(
                key.to_owned(),
                history.get(key).cloned().unwrap_or(Value::Null),
            );
        }
        let formatted = formatted_name(&name, date_format);
        name.insert("formatted_name".to_owned(), json!(formatted));
        names.push(Value::Object(name));
    }
    let mut all_addresses = vec![Value::Object(initial)];
    all_addresses.extend(addresses.iter().cloned().map(Value::Object));
    patient.insert("previous_names".to_owned(), Value::Array(names));
    patient.insert("addresses".to_owned(), Value::Array(all_addresses));
    patient
}

/// The `patient_data` columns, each with the name OpenEMR's schema gives
/// it (`DOB`, `providerID`, …) and this schema's.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn column_names(conn: &mut PgConnection) -> Result<Vec<(String, String)>, Error> {
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns \
          WHERE table_schema = current_schema() AND table_name = 'patient_data' ORDER BY ordinal_position",
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(names
        .into_iter()
        .map(|name| {
            let upstream = match name.as_str() {
                "dob" => "DOB".to_owned(),
                "referrerid" => "referrerID".to_owned(),
                "providerid" => "providerID".to_owned(),
                "ref_providerid" => "ref_providerID".to_owned(),
                _ => name.clone(),
            };
            (upstream, name)
        })
        .collect())
}

/// The database's time now, `YYYY-MM-DD HH:MM:SS`, and its date today.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn now(conn: &mut PgConnection) -> Result<(String, String), Error> {
    Ok(sqlx::query_as(
        "SELECT to_char(LOCALTIMESTAMP, 'YYYY-MM-DD HH24:MI:SS'), to_char(CURRENT_DATE, 'YYYY-MM-DD')",
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// The next `pid` (`PatientService::getFreshPid`): one more than the
/// largest, else `1`; the caller's until its transaction ends
/// (`AP6.135`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn fresh_pid(conn: &mut PgConnection) -> Result<i64, Error> {
    crate::records::take_turn(conn, crate::records::Numbered::Patients).await?;
    let pid: Option<i64> = sqlx::query_scalar("SELECT max(pid) + 1 FROM patient_data")
        .fetch_one(&mut *conn)
        .await?;
    Ok(pid.unwrap_or(1))
}

/// The `patient_data` row of `pid`, every column under OpenEMR's names.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn row_by_pid(
    conn: &mut PgConnection,
    pid: i64,
) -> Result<Option<Map<String, Value>>, Error> {
    let select = format!(
        "SELECT {} FROM patient_data t WHERE t.pid = $1",
        columns(conn, Table::PatientData).await?.join(", ")
    );
    Ok(objects(conn, select, vec![Bind::Int(pid)])
        .await?
        .into_iter()
        .next())
}

/// The `pid` of the patient whose uuid is `uuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn pid_by_uuid(conn: &mut PgConnection, uuid: Uuid) -> Result<Option<i64>, Error> {
    Ok(
        sqlx::query_scalar("SELECT pid FROM patient_data WHERE uuid = $1")
            .bind(uuid)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// Insert a patient of `values` (this schema's column names, from
/// [`column_names`]) with a new COMB uuid recorded in `uuid_registry`;
/// the uuid.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn insert(
    conn: &mut PgConnection,
    values: &[(String, Option<String>)],
) -> Result<Uuid, Error> {
    let uuid = comb_uuid();
    let mut names = Vec::new();
    let mut expressions = Vec::new();
    for (index, (column, _)) in values.iter().enumerate() {
        names.push(format!("\"{}\"", column.replace('"', "\"\"")));
        expressions.push(stored(conn, Table::PatientData, column, index + 1).await?);
    }
    names.push("uuid".to_owned());
    expressions.push(format!("${}", values.len() + 1));
    // Safe: the columns are the catalogue's, quoted; values are bound.
    let sql = format!(
        "INSERT INTO patient_data ({}) VALUES ({})",
        names.join(", "),
        expressions.join(", ")
    );
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
    for (_, value) in values {
        query = query.bind(value.clone());
    }
    query.bind(uuid).execute(&mut *conn).await?;
    sqlx::query(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created) \
         VALUES ($1, 'patient_data', 'id', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
    )
    .bind(uuid)
    .execute(&mut *conn)
    .await?;
    Ok(uuid)
}

/// Set `values` (this schema's column names) on the patient `pid`, and
/// fill the portal login name when `portal` (`backfillPortalLoginUsername`).
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn update(
    conn: &mut PgConnection,
    values: &[(String, Option<String>)],
    pid: i64,
    portal: bool,
) -> Result<(), Error> {
    let mut sets = Vec::new();
    for (index, (column, _)) in values.iter().enumerate() {
        let quoted = format!("\"{}\"", column.replace('"', "\"\""));
        sets.push(format!(
            "{quoted} = {}",
            stored(conn, Table::PatientData, column, index + 1).await?
        ));
    }
    if !sets.is_empty() {
        // Safe: the columns are the catalogue's, quoted; values are bound.
        let sql = format!(
            "UPDATE patient_data SET {} WHERE pid = ${}",
            sets.join(", "),
            values.len() + 1
        );
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for (_, value) in values {
            query = query.bind(value.clone());
        }
        query.bind(pid).execute(&mut *conn).await?;
    }
    if portal {
        sqlx::query(
            "UPDATE patient_access_onsite SET portal_login_username = portal_username \
              WHERE pid = $1 AND COALESCE(portal_login_username, '') = ''",
        )
        .bind(pid)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// The session's offset from UTC, `+hh:mm`, and this moment a year ago, for
/// times written as OpenEMR writes them (`fhir:FH7.15`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn offset(conn: &mut PgConnection) -> Result<(String, String), Error> {
    Ok(sqlx::query_as(
        "SELECT to_char(now(), 'TZH:TZM'), \
                to_char(LOCALTIMESTAMP - interval '1 year', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS')",
    )
    .fetch_one(conn)
    .await?)
}

/// The instant `text`, given in a zone, in the server's time as
/// `YYYY-MM-DD HH:MM:SS.ffffff` (`fhir:FH7.312`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn local_instant(conn: &mut PgConnection, text: &str) -> Result<String, Error> {
    Ok(sqlx::query_scalar(
        "SELECT to_char($1::text::timestamptz AT TIME ZONE current_setting('TimeZone'), \
                'YYYY-MM-DD HH24:MI:SS.US')",
    )
    .bind(text)
    .fetch_one(conn)
    .await?)
}

/// PHP's reading of an active flag (`PatientActiveStatus::toBool`).
#[must_use]
pub fn to_bool(value: &Value) -> bool {
    match value {
        Value::Bool(b) => *b,
        Value::Number(n) => {
            n.as_i64().is_some_and(|i| i != 0) || n.as_u64().is_some_and(|u| u != 0)
        }
        Value::String(s) => {
            let s = s.trim().to_lowercase();
            !matches!(s.as_str(), "" | "0" | "false" | "no" | "off")
        }
        _ => false,
    }
}

/// The `YYYY-MM-DD` a date or timestamp text begins with, when a real date
/// (`PatientActiveStatus::dateOnly`).
#[must_use]
pub fn date_only(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    let head = text.get(..10)?;
    let b = head.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if !(digits(0..4) && b[4] == b'-' && digits(5..7) && b[7] == b'-' && digits(8..10)) {
        return None;
    }
    let (y, m, d): (u32, u32, u32) = (
        head[0..4].parse().ok()?,
        head[5..7].parse().ok()?,
        head[8..10].parse().ok()?,
    );
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (y >= 1 && (1..=days).contains(&d)).then(|| head.to_owned())
}

/// Settle a write's active status (`PatientActiveStatus::apply`,
/// `AP6.47`): `changes` the fields to write, `current` the stored row
/// (empty for a new patient), `today` `YYYY-MM-DD`.
pub fn settle_status(changes: &mut Map<String, Value>, current: &Map<String, Value>, today: &str) {
    const STATUS: [&str; 4] = [
        "active",
        "inactive_reason",
        "inactive_date",
        "deceased_date",
    ];
    if !STATUS.iter().any(|k| changes.contains_key(*k)) {
        return;
    }
    let deceased = date_only(
        changes
            .get("deceased_date")
            .or_else(|| current.get("deceased_date")),
    );
    let was_active = current.get("active").is_none_or(to_bool);
    let active = changes.get("active").map_or(was_active, to_bool) && deceased.is_none();
    changes.insert("active".to_owned(), json!(i32::from(active)));
    if active {
        changes.insert("inactive_reason".to_owned(), json!(""));
        changes.insert("inactive_date".to_owned(), Value::Null);
        return;
    }
    let reason = match changes.get("inactive_reason") {
        Some(given) => given.clone(),
        None if was_active => json!(""),
        None => current.get("inactive_reason").cloned().unwrap_or(json!("")),
    };
    let mut reason = reason.as_str().map_or_else(String::new, |s| {
        s.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0b'])
            .to_owned()
    });
    if reason.is_empty() && deceased.is_some() {
        "deceased".clone_into(&mut reason);
    }
    let given_date = match changes.get("inactive_date") {
        Some(given) => date_only(Some(given)),
        None if was_active => None,
        None => date_only(current.get("inactive_date")),
    };
    let date = given_date.or(deceased).unwrap_or_else(|| today.to_owned());
    changes.insert("inactive_reason".to_owned(), json!(reason));
    changes.insert("inactive_date".to_owned(), json!(date));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => Map::new(),
        }
    }

    #[test]
    fn the_active_status_is_settled_as_openemr_settles_it() {
        let settle = |changes: Value, current: Value| {
            let mut changes = map(changes);
            settle_status(&mut changes, &map(current), "2026-12-06");
            Value::Object(changes)
        };
        assert_eq!(
            settle(json!({"fname": "A"}), json!({})),
            json!({"fname": "A"})
        );
        assert_eq!(
            settle(
                json!({"active": "no", "inactive_reason": " moved "}),
                json!({})
            ),
            json!({"active": 0, "inactive_reason": "moved", "inactive_date": "2026-12-06"})
        );
        assert_eq!(
            settle(json!({"deceased_date": "2025-03-04"}), json!({"active": 1})),
            json!({"deceased_date": "2025-03-04", "active": 0, "inactive_reason": "deceased", "inactive_date": "2025-03-04"})
        );
        assert_eq!(
            settle(
                json!({"active": 1}),
                json!({"active": 0, "deceased_date": "2025-03-04 00:00:00", "inactive_reason": "deceased", "inactive_date": "2025-03-04"})
            ),
            json!({"active": 0, "inactive_reason": "deceased", "inactive_date": "2025-03-04"})
        );
        assert_eq!(
            settle(
                json!({"active": true, "deceased_date": ""}),
                json!({"active": 0})
            ),
            json!({"active": 1, "deceased_date": "", "inactive_reason": "", "inactive_date": null})
        );
        assert!(!to_bool(&json!(1.0)));
        assert_eq!(date_only(Some(&json!("2023-02-29"))), None);
    }

    #[test]
    fn suffixes_come_from_the_column_or_the_end_of_the_last_name() {
        let row = |lname: &str, suffix: Value| {
            map(json!({"lname": lname, "suffix": suffix, "provider_uuid": null}))
        };
        let suffix = |p: Map<String, Value>| hydrate(p, &[], &[], 0)["suffix"].clone();
        for (lname, found) in [
            ("Goldpat Jr.", "Jr."),
            ("Goldpat jr", "Jr"),
            ("Smith, Sr.", "Sr."),
            ("Smith III", "III"),
            ("Smith IV", "IV"),
        ] {
            assert_eq!(suffix(row(lname, json!(""))), json!(found), "{lname}");
        }
        // Not a word of its own, not last, or the whole surname.
        for lname in [
            "Ivanova",
            "Ishii",
            "Hawaii Jrado",
            "Jr. Smith",
            "IV",
            "Ii",
            "Smith Ii",
            "Sr",
        ] {
            assert_eq!(suffix(row(lname, Value::Null)), Value::Null, "{lname}");
        }
        assert_eq!(suffix(row("Smith Jr.", json!("MD"))), json!("MD"));
        assert_eq!(suffix(row("Smith", json!("0"))), Value::Null);
    }

    #[test]
    fn previous_names_are_formatted_as_openemr_formats_them() {
        let name = map(json!({
            "previous_name_prefix": "Ms.", "previous_name_first": "Alice", "previous_name_middle": "",
            "previous_name_last": "O'Old & <Co>", "previous_name_suffix": "0", "previous_name_enddate": "2020-05-06"
        }));
        assert_eq!(
            formatted_name(&name, 0),
            "Ms. Alice O'Old &amp; &lt;Co&gt; 2020-05-06"
        );
        assert_eq!(
            formatted_name(&name, 1),
            "Ms. Alice O'Old &amp; &lt;Co&gt; 05/06/2020"
        );
        assert_eq!(
            formatted_name(&name, 2),
            "Ms. Alice O'Old &amp; &lt;Co&gt; 06/05/2020"
        );
    }

    #[test]
    fn each_address_and_previous_name_is_listed_once() {
        let patient = map(
            json!({"lname": "X", "suffix": "", "date": "2026-01-02 03:04:05", "provider_uuid": null}),
        );
        let history = |uuid: Value, kind: &str| {
            map(json!({"uuid": uuid, "kind": kind, "previous_name_first": "A"}))
        };
        let histories = [
            history(json!("u1"), "name_history"),
            history(Value::Null, "name_history"),
            history(json!("u3"), "care_team_history"),
        ];
        let addresses = [map(json!({"id": 1})), map(json!({"id": 2}))];
        let out = hydrate(patient, &histories, &addresses, 0);
        assert_eq!(out["previous_names"].as_array().map(Vec::len), Some(2));
        let ids: Vec<Value> = out["addresses"]
            .as_array()
            .expect("addresses")
            .iter()
            .map(|a| a["id"].clone())
            .collect();
        assert_eq!(ids, vec![Value::Null, json!(1), json!(2)]);
        let keys: Vec<&String> = out.keys().collect();
        assert_eq!(
            keys,
            [
                "lname",
                "suffix",
                "date",
                "provider_uuid",
                "previous_names",
                "addresses"
            ]
        );
    }
}
