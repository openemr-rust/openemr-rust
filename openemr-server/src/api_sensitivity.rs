//! What of a patient's chart the standard API leaves out for a user who may
//! not see the visit it belongs to (`AP6.138`), as the FHIR API does
//! (`fhir:FH7.33`).

use std::collections::HashMap;

use openemr_core::access::Wanted;
use openemr_db::{access, encounters};
use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api_patients::empty_text;

/// What one user may see, each sensitivity asked of the ACL once.
#[derive(Debug)]
pub struct Sight<'a> {
    username: &'a str,
    known: HashMap<String, bool>,
}

impl<'a> Sight<'a> {
    /// The sight of the user `username`.
    #[must_use]
    pub fn of(username: &'a str) -> Self {
        Self {
            username,
            known: HashMap::new(),
        }
    }

    /// Whether the user may see a visit marked `sensitivity`: any may see one
    /// that is not marked.
    ///
    /// # Errors
    ///
    /// [`openemr_db::Error`] when the database fails.
    pub async fn sees(
        &mut self,
        conn: &mut PgConnection,
        sensitivity: Option<&str>,
    ) -> Result<bool, openemr_db::Error> {
        let Some(sensitivity) = sensitivity.filter(|s| !empty_text(s)) else {
            return Ok(true);
        };
        if let Some(&known) = self.known.get(sensitivity) {
            return Ok(known);
        }
        let may = access::check(
            conn,
            self.username,
            "sensitivities",
            sensitivity,
            Wanted::Any,
        )
        .await?;
        self.known.insert(sensitivity.to_owned(), may);
        Ok(may)
    }

    /// Whether the user may see the visit numbered `eid`, a number as MySQL
    /// reads the path's text.
    ///
    /// # Errors
    ///
    /// [`openemr_db::Error`] when the database fails.
    pub async fn sees_number(
        &mut self,
        conn: &mut PgConnection,
        eid: f64,
    ) -> Result<bool, openemr_db::Error> {
        for sensitivity in encounters::sensitivities_of_number(conn, eid).await? {
            if !self.sees(conn, Some(&sensitivity)).await? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Those of `rows` whose visit, its uuid under `key`, the user may see.
    ///
    /// # Errors
    ///
    /// [`openemr_db::Error`] when the database fails.
    pub async fn seen(
        &mut self,
        conn: &mut PgConnection,
        rows: Vec<Map<String, Value>>,
        key: &str,
    ) -> Result<Vec<Map<String, Value>>, openemr_db::Error> {
        let visit = |row: &Map<String, Value>| {
            row.get(key)
                .and_then(Value::as_str)
                .and_then(|text| Uuid::parse_str(text).ok())
        };
        let visits: Vec<Uuid> = rows.iter().filter_map(visit).collect();
        let marked = encounters::sensitivities(conn, &visits).await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let sensitivity = visit(&row).and_then(|uuid| marked.get(&uuid));
            if self.sees(conn, sensitivity.map(String::as_str)).await? {
                out.push(row);
            }
        }
        Ok(out)
    }

    /// Those of the `lists` rows `rows` whose visit, if they are linked to
    /// one, the user may see.
    ///
    /// # Errors
    ///
    /// [`openemr_db::Error`] when the database fails.
    pub async fn seen_issues(
        &mut self,
        conn: &mut PgConnection,
        rows: Vec<Map<String, Value>>,
    ) -> Result<Vec<Map<String, Value>>, openemr_db::Error> {
        let id = |row: &Map<String, Value>| row.get("id").and_then(Value::as_i64);
        let ids: Vec<i64> = rows.iter().filter_map(id).collect();
        let marked = encounters::sensitivities_of_issues(conn, &ids).await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let sensitivity = id(&row).and_then(|id| marked.get(&id));
            if self.sees(conn, sensitivity.map(String::as_str)).await? {
                out.push(row);
            }
        }
        Ok(out)
    }
}
