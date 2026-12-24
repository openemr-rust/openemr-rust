//! The verifier (`MG3.16`): every table of the source compared with the
//! target, value by value, in one canonical text form.
//!
//! The source's values are read and converted as the importer converts them
//! (`MG3.7`–`MG3.12`); the target's are formatted by PostgreSQL into the
//! same text. Rows are compared as multisets of their canonical values, so
//! a row matched by its key with one value changed shows as one row only in
//! the source and one only in the target, both named by key.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use futures_util::TryStreamExt as _;
use openemr_schema::Table;
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use sqlx::mysql::{MySqlConnectOptions, MySqlConnection};
use sqlx::{AssertSqlSafe, PgConnection, Row as _};

use crate::convert::{Kind, Target, convert};
use crate::files::FileCheck;
use crate::run::{Error, key_columns};
use crate::{mysql, postgres, schema, shape};

/// Keys listed per table and side; the rest are counted.
pub const LISTED: usize = 5;

/// One value's canonical text, or `None` for `NULL`.
type Canonical = Option<String>;

/// One table's comparison.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableCheck {
    /// Rows in the source table.
    pub source_rows: u64,
    /// Rows in the target table.
    pub target_rows: u64,
    /// Rows in the source with no equal row in the target.
    pub only_in_source: u64,
    /// Rows in the target with no equal row in the source.
    pub only_in_target: u64,
    /// The first [`LISTED`] keys of the rows only in the source.
    pub source_keys: Vec<String>,
    /// The first [`LISTED`] keys of the rows only in the target.
    pub target_keys: Vec<String>,
}

impl TableCheck {
    /// No difference.
    #[must_use]
    pub fn matches(&self) -> bool {
        self.only_in_source == 0 && self.only_in_target == 0 && self.source_rows == self.target_rows
    }
}

/// The verifier's report (`MG3.16`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Verification {
    /// Every compared table, by name.
    pub tables: BTreeMap<String, TableCheck>,
    /// Schema tables the source does not have, which the operator allowed;
    /// not compared (`MG3.5`).
    pub not_in_source: Vec<String>,
    /// The other schema tables the source does not have, or does not show
    /// its account; any one fails the verification.
    pub missing: Vec<String>,
    /// The document files (`MG3.14`).
    pub files: FileCheck,
}

impl Verification {
    /// Zero differences and no table missing unallowed, the only pass.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.missing.is_empty()
            && self.tables.values().all(TableCheck::matches)
            && self.files.passed()
    }
}

impl fmt::Display for Verification {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let differ = self.tables.values().filter(|t| !t.matches()).count();
        for (name, t) in self.tables.iter().filter(|(_, t)| !t.matches()) {
            writeln!(
                f,
                "{name}: source {} rows, target {} rows",
                t.source_rows, t.target_rows
            )?;
            if t.only_in_source > 0 {
                writeln!(
                    f,
                    "  {} only in the source: {}",
                    t.only_in_source,
                    t.source_keys.join("; ")
                )?;
            }
            if t.only_in_target > 0 {
                writeln!(
                    f,
                    "  {} only in the target: {}",
                    t.only_in_target,
                    t.target_keys.join("; ")
                )?;
            }
        }
        for name in &self.missing {
            writeln!(
                f,
                "{name}: not in the source, or its account may not read it; not compared (MG3.5)"
            )?;
        }
        for name in &self.not_in_source {
            writeln!(
                f,
                "{name}: not in the source, as allowed; not compared (MG3.5)"
            )?;
        }
        let d = &self.files;
        writeln!(
            f,
            "documents: {} files checked, {} encrypted not digested, {} deleted and {} expired not looked for, {} in CouchDB not checked, {} failed",
            d.checked, d.encrypted_unchecked, d.deleted, d.expired, d.in_couchdb, d.failed
        )?;
        for failure in &d.failures {
            writeln!(f, "  {failure}")?;
        }
        writeln!(
            f,
            "{} tables compared, {differ} differ; {} not in the source{}",
            self.tables.len(),
            self.missing.len() + self.not_in_source.len(),
            if self.passed() {
                "; verified"
            } else {
                "; NOT verified"
            }
        )
    }
}

/// The importer's converted value as canonical text.
#[must_use]
pub fn canonical(value: &Target) -> Canonical {
    match value {
        Target::Null => None,
        Target::Float(s) => Some(float(s)),
        other => Some(match postgres::json_value(other) {
            Value::String(s) => s,
            v => v.to_string(),
        }),
    }
}

/// A float by its value, so `1e20` and `1e+20` agree.
fn float(text: &str) -> String {
    text.parse::<f64>()
        .map_or_else(|_| text.to_owned(), |f| format!("{f:?}"))
}

/// The expression that formats `column` of `kind` as [`canonical`] does.
#[must_use]
pub fn target_expression(column: &str, kind: &Kind) -> String {
    let c = postgres::ident(column);
    match kind {
        Kind::Integer
        | Kind::Text(_)
        | Kind::Enum(_)
        | Kind::Uuid
        | Kind::Decimal
        | Kind::Float => {
            format!("{c}::text")
        }
        Kind::Binary => format!("'\\x' || encode({c}, 'hex')"),
        Kind::Date => format!("to_char({c}, 'YYYY-MM-DD')"),
        Kind::DateTime => format!("to_char({c}, 'YYYY-MM-DD HH24:MI:SS.US')"),
        Kind::Timestamp => {
            format!("to_char({c} AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS.US') || '+00'")
        }
        Kind::Time => format!("to_char('2000-01-01'::timestamp + {c}, 'HH24:MI:SS.US')"),
    }
}

fn key_text(key: &[usize], row: &[Canonical]) -> String {
    if key.is_empty() {
        return "(a row without a key)".into();
    }
    key.iter()
        .map(|&i| row[i].as_deref().unwrap_or("NULL"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// One row's SHA-256 over its canonical values, each written as a tag
/// byte (0 for `NULL`, 1 for text) and, for text, its length (8 bytes,
/// little-endian) and bytes, so no two rows share an encoding.
#[must_use]
pub fn row_hash(row: &[Canonical]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for value in row {
        match value {
            None => hasher.update([0]),
            Some(text) => {
                hasher.update([1]);
                hasher.update((text.len() as u64).to_le_bytes());
                hasher.update(text.as_bytes());
            }
        }
    }
    let mut out = [0; 32];
    out.copy_from_slice(&hasher.finalize());
    out
}

/// An order-independent digest of a multiset of rows: their count and the
/// 256-bit wrapping sum of their hashes. Equal multisets have equal
/// digests whatever order each side reads in, and a table needs no memory
/// beyond this.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Digest {
    /// How many rows were added.
    pub rows: u64,
    sum: [u64; 4],
}

impl Digest {
    /// The sum in lower-case hex, its lowest 64 bits first.
    #[must_use]
    pub fn hex(&self) -> String {
        self.sum.iter().fold(String::new(), |mut hex, limb| {
            use std::fmt::Write as _;
            let _ = write!(hex, "{limb:016x}");
            hex
        })
    }

    /// Count one row with `hash`.
    pub fn add(&mut self, hash: &[u8; 32]) {
        self.rows += 1;
        let mut carry = false;
        let (chunks, _) = hash.as_chunks::<8>();
        for (limb, chunk) in self.sum.iter_mut().zip(chunks) {
            let (partial, first) = limb.overflowing_add(u64::from_le_bytes(*chunk));
            let (total, second) = partial.overflowing_add(u64::from(carry));
            *limb = total;
            carry = first || second;
        }
    }
}

/// Each row's hash with its balance (source rows add, target rows take
/// away) and its key, for naming the rows that differ.
type Tally = BTreeMap<[u8; 32], (i64, String)>;

fn count(tally: &mut Tally, key: &[usize], row: &[Canonical], by: i64) {
    tally
        .entry(row_hash(row))
        .or_insert_with(|| (0, key_text(key, row)))
        .0 += by;
}

fn check_from(tally: Tally, source_rows: u64, target_rows: u64) -> TableCheck {
    let mut check = TableCheck {
        source_rows,
        target_rows,
        ..TableCheck::default()
    };
    for (n, key) in tally.into_values().filter(|(n, _)| *n != 0) {
        let (count, keys) = if n > 0 {
            (&mut check.only_in_source, &mut check.source_keys)
        } else {
            (&mut check.only_in_target, &mut check.target_keys)
        };
        *count += n.unsigned_abs();
        if keys.len() < LISTED {
            keys.push(key);
        }
    }
    check
}

/// Compare `source` and `target` rows of one table held in memory, as the
/// verifier's second pass does.
#[must_use]
pub fn compare(key: &[usize], source: &[Vec<Canonical>], target: &[Vec<Canonical>]) -> TableCheck {
    let mut tally = Tally::new();
    for row in source {
        count(&mut tally, key, row, 1);
    }
    for row in target {
        count(&mut tally, key, row, -1);
    }
    check_from(tally, source.len() as u64, target.len() as u64)
}

/// What reading one table needs.
struct Reader<'a> {
    table: &'a Table,
    name: String,
    columns: Vec<crate::convert::Column>,
    kinds: Vec<Kind>,
}

impl<'a> Reader<'a> {
    fn new(table: &'a Table) -> Result<Self, Error> {
        let columns = schema::columns(table).map_err(|e| Error::Schema(e.to_string()))?;
        Ok(Self {
            table,
            name: table.name.to_ascii_lowercase(),
            kinds: columns.iter().map(|c| c.kind.clone()).collect(),
            columns,
        })
    }

    /// Stream the source's rows, converted and canonical, into `each`.
    async fn source(
        &self,
        conn: &mut MySqlConnection,
        mut each: impl FnMut(&[Canonical]),
    ) -> Result<(), Error> {
        let sql = mysql::select_sql(self.table, &self.kinds);
        let mut stream = sqlx::query(AssertSqlSafe(sql)).fetch(conn);
        let mut position = 0;
        let mut values = Vec::with_capacity(self.kinds.len());
        let in_table = |e: mysql::Error| Error::SourceTable(self.name.clone(), e);
        while let Some(fetched) = stream.try_next().await.map_err(|e| in_table(e.into()))? {
            position += 1;
            values.clear();
            let row = mysql::decode(&fetched, self.table, &self.kinds).map_err(in_table)?;
            for ((value, column), definition) in
                row.into_iter().zip(&self.columns).zip(&self.table.columns)
            {
                let (target, _) = convert(column, value).map_err(|reason| Error::Refused {
                    table: self.name.clone(),
                    column: definition.name.to_ascii_lowercase(),
                    key: format!("#{position}"),
                    reason,
                })?;
                values.push(canonical(&target));
            }
            each(&values);
        }
        Ok(())
    }

    /// Stream the target's rows, formatted by PostgreSQL, into `each`.
    async fn target(
        &self,
        pg: &mut PgConnection,
        mut each: impl FnMut(&[Canonical]),
    ) -> Result<(), Error> {
        let list: Vec<String> = self
            .table
            .columns
            .iter()
            .zip(&self.kinds)
            .map(|(c, k)| target_expression(&c.name, k))
            .collect();
        let sql = format!(
            "SELECT {} FROM {}",
            list.join(", "),
            postgres::ident(&self.name)
        );
        let mut stream = sqlx::query(AssertSqlSafe(sql)).fetch(pg);
        let mut values = Vec::with_capacity(self.kinds.len());
        while let Some(row) = stream.try_next().await? {
            values.clear();
            for (i, kind) in self.kinds.iter().enumerate() {
                let value: Option<String> = row.try_get(i)?;
                values.push(if matches!(kind, Kind::Float) {
                    value.map(|s| float(&s))
                } else {
                    value
                });
            }
            each(&values);
        }
        Ok(())
    }
}

/// The digest of the target's rows of `table`, over the columns it lists.
///
/// # Errors
///
/// [`Error`] when the table cannot be read.
pub async fn target_digest(pg: &mut PgConnection, table: &Table) -> Result<Digest, Error> {
    let mut digest = Digest::default();
    Reader::new(table)?
        .target(pg, |row| digest.add(&row_hash(row)))
        .await?;
    Ok(digest)
}

/// Verify the source at `from` against `pg` for the schema `tables`, of
/// which the source may lack `allow_missing` (lower case, `MG3.5`), and the
/// document files under `site_dir` (`MG3.14`).
///
/// Each table is read once from each side into a [`Digest`]; only a table
/// whose digests differ is read again, to name its differing rows by key.
///
/// # Errors
///
/// [`Error`] when either side cannot be read, a source table or column is
/// not in the schema, or a source value is one the importer would have
/// refused.
pub async fn verify(
    from: &MySqlConnectOptions,
    pg: &mut PgConnection,
    tables: &[Table],
    allow_missing: &BTreeSet<String>,
    site_dir: &Path,
) -> Result<Verification, Error> {
    let mut source = crate::connection::open_source(from).await?;
    mysql::snapshot(&mut source).await?;
    let shape = shape::read(&mut source, tables, allow_missing).await?;
    let mut report = Verification {
        not_in_source: shape.allowed,
        missing: shape.missing,
        ..Verification::default()
    };
    for table in tables {
        let name = table.name.to_ascii_lowercase();
        if !shape.present.contains(&name) {
            continue;
        }
        let reader = Reader::new(table)?;
        let (mut from_source, mut from_target) = (Digest::default(), Digest::default());
        reader
            .source(&mut source, |row| from_source.add(&row_hash(row)))
            .await?;
        reader
            .target(pg, |row| from_target.add(&row_hash(row)))
            .await?;
        let check = if from_source == from_target {
            TableCheck {
                source_rows: from_source.rows,
                target_rows: from_target.rows,
                ..TableCheck::default()
            }
        } else {
            let key = key_columns(table);
            let mut tally = Tally::new();
            reader
                .source(&mut source, |row| count(&mut tally, &key, row, 1))
                .await?;
            reader
                .target(pg, |row| count(&mut tally, &key, row, -1))
                .await?;
            check_from(tally, from_source.rows, from_target.rows)
        };
        report.tables.insert(name, check);
    }
    report.files = crate::files::check(pg, site_dir).await?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::{Date, Time};

    fn row(values: &[Option<&str>]) -> Vec<Canonical> {
        values.iter().map(|v| v.map(str::to_owned)).collect()
    }

    #[test]
    fn values_have_one_canonical_form() {
        let d = Date {
            year: 99,
            month: 1,
            day: 2,
        };
        let t = Time {
            hour: 3,
            minute: 4,
            second: 5,
            micro: 0,
        };
        assert_eq!(canonical(&Target::Null), None);
        assert_eq!(canonical(&Target::Int(-7)).as_deref(), Some("-7"));
        assert_eq!(
            canonical(&Target::Bytes(vec![0, 255])).as_deref(),
            Some("\\x00ff")
        );
        assert_eq!(canonical(&Target::Date(d)).as_deref(), Some("0099-01-02"));
        assert_eq!(
            canonical(&Target::TimestampUtc(d, t)).as_deref(),
            Some("0099-01-02 03:04:05.000000+00")
        );
        assert_eq!(
            canonical(&Target::Float("1e20".into())),
            Some(float("1e+20"))
        );
        assert_eq!(
            canonical(&Target::Float("0.1".into())).as_deref(),
            Some("0.1")
        );
    }

    #[test]
    fn differing_rows_are_named_by_key_on_each_side() {
        let source = [
            row(&[Some("1"), Some("Ada")]),
            row(&[Some("2"), Some("Bob")]),
        ];
        let target = [
            row(&[Some("1"), Some("Ada")]),
            row(&[Some("2"), Some("Rob")]),
        ];
        let check = compare(&[0], &source, &target);
        assert!(!check.matches());
        assert_eq!((check.only_in_source, check.only_in_target), (1, 1));
        assert_eq!(
            (check.source_keys, check.target_keys),
            (vec!["2".to_owned()], vec!["2".to_owned()])
        );
        assert!(compare(&[0], &source, &source).matches());
    }

    #[test]
    fn the_digest_ignores_order_but_not_multiplicity() {
        let (a, b) = (row(&[Some("1"), None]), row(&[Some("1"), Some("")]));
        assert_ne!(row_hash(&a), row_hash(&b), "NULL is not ''");
        assert_ne!(
            row_hash(&row(&[Some("ab"), Some("c")])),
            row_hash(&row(&[Some("a"), Some("bc")]))
        );
        let digest = |rows: &[&Vec<Canonical>]| {
            let mut d = Digest::default();
            for r in rows {
                d.add(&row_hash(r));
            }
            d
        };
        assert_eq!(digest(&[&a, &b]), digest(&[&b, &a]));
        assert_ne!(digest(&[&a, &a, &b]), digest(&[&a, &b, &b]));
        assert_ne!(digest(&[&a]), digest(&[&b]));
        // The carry runs across limbs: all-ones plus one is zero, not ones.
        let mut d = Digest::default();
        d.add(&[0xff; 32]);
        let mut one = [0; 32];
        one[0] = 1;
        d.add(&one);
        assert_eq!(d.sum, [0; 4]);
    }

    #[test]
    fn a_missing_table_fails_unless_allowed_and_is_named() {
        let allowed = Verification {
            not_in_source: vec!["erx_ttl_touch".into()],
            ..Verification::default()
        };
        assert!(allowed.passed());
        let text = allowed.to_string();
        assert!(text.contains("erx_ttl_touch: not in the source"), "{text}");
        assert!(text.ends_with("1 not in the source; verified\n"), "{text}");
        let missing = Verification {
            missing: vec!["prescriptions".into()],
            ..allowed
        };
        assert!(!missing.passed());
        let text = missing.to_string();
        assert!(text.contains("prescriptions: not in the source"), "{text}");
        assert!(
            text.ends_with("2 not in the source; NOT verified\n"),
            "{text}"
        );
    }

    #[test]
    fn a_table_without_a_key_is_a_multiset() {
        let one = row(&[Some("x")]);
        let check = compare(&[], &[one.clone(), one.clone()], std::slice::from_ref(&one));
        assert_eq!((check.only_in_source, check.only_in_target), (1, 0));
        assert_eq!(check.source_keys, vec!["(a row without a key)".to_owned()]);
    }
}
