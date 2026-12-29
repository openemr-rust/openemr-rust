//! What FHIR's observations of vitals and social history need beyond the
//! records: the uuid of each observation (`UuidMapping`) and an encounter's
//! sensitivity.

use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

use crate::Error;
use crate::password::comb_uuid;

/// The records several observations come from, each with its category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// `form_vitals`.
    Vitals,
    /// `history_data`.
    History,
    /// A `patient_data` row.
    Patient,
    /// `form_history_sdoh`.
    Screening,
    /// A patient, for an average of their readings.
    PatientAverage,
    /// An encounter, for the average of its readings.
    EncounterAverage,
}

impl Source {
    const fn table(self) -> &'static str {
        match self {
            Self::Vitals => "form_vitals",
            Self::EncounterAverage => "form_encounter",
            Self::History => "history_data",
            Self::Patient | Self::PatientAverage => "patient_data",
            Self::Screening => "form_history_sdoh",
        }
    }

    const fn category(self) -> &'static str {
        match self {
            Self::Vitals | Self::PatientAverage | Self::EncounterAverage => "vital-signs",
            Self::History | Self::Patient | Self::Screening => "social-history",
        }
    }

    /// The observation code in a stored `uuid_mapping.resource_path`
    /// (`FH7.59`). A pressure average's key includes its calculation.
    #[must_use]
    pub fn observation_code(self, path: &str) -> Option<String> {
        let (mut category, mut code, mut calculation) = (None, None, None);
        for (name, value) in form_urlencoded::parse(path.as_bytes()) {
            match name.as_ref() {
                "category" => category = Some(value),
                "code" => code = Some(value),
                "calculation" => calculation = Some(value),
                // PHP array values cannot identify a single reading.
                key if key.starts_with("category[")
                    || key.starts_with("code[")
                    || key.starts_with("calculation[") =>
                {
                    return None;
                }
                _ => {}
            }
        }
        if category.as_deref() != Some(self.category()) {
            return None;
        }
        let code = code.filter(|value| !value.is_empty())?;
        if matches!(self, Self::PatientAverage | Self::EncounterAverage) {
            let kind = calculation.filter(|value| !value.is_empty())?;
            return (code == "96607-7").then(|| format!("{code}&calculation={kind}"));
        }
        Some(code.into_owned())
    }
}

/// The uuid of each of the observations `codes` of the record `form` of
/// `source`, in that order, made where there is none.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn observation_ids(
    conn: &mut PgConnection,
    source: Source,
    form: Uuid,
    codes: &[&str],
) -> Result<Vec<Uuid>, Error> {
    let mut tx = conn.begin().await?;
    // One maker at a time for a form, so no observation gets two uuids.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
        .bind(form.to_string())
        .execute(&mut *tx)
        .await?;
    let found: Vec<(String, Uuid)> = sqlx::query_as(
        "SELECT resource_path, uuid FROM uuid_mapping \
          WHERE target_uuid = $1 AND resource = 'Observation' AND \"table\" = $2 \
            AND resource_path IS NOT NULL ORDER BY id",
    )
    .bind(form)
    .bind(source.table())
    .fetch_all(&mut *tx)
    .await?;
    let mut mapped = std::collections::HashMap::new();
    for (path, uuid) in found {
        if let Some(code) = source.observation_code(&path) {
            mapped.entry(code).or_insert(uuid);
        }
    }
    let mut out = Vec::with_capacity(codes.len());
    for &code in codes {
        if let Some(uuid) = mapped.get(code) {
            out.push(*uuid);
            continue;
        }
        let uuid = comb_uuid();
        sqlx::query(
            "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, document_drive, mapped, created) \
             VALUES ($1, $2, 'uuid', '', '', 0, 1, CURRENT_TIMESTAMP(0))",
        )
        .bind(uuid)
        .bind(source.table())
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO uuid_mapping (uuid, resource, resource_path, \"table\", target_uuid, created) \
             VALUES ($1, 'Observation', $2, $3, $4, CURRENT_TIMESTAMP(0))",
        )
        .bind(uuid)
        .bind(format!("category={}&code={code}", source.category()))
        .bind(source.table())
        .bind(form)
        .execute(&mut *tx)
        .await?;
        mapped.insert(code.to_owned(), uuid);
        out.push(uuid);
    }
    tx.commit().await?;
    Ok(out)
}

/// The record and the code of the observation `uuid`, when it is one of
/// `source`'s.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn observation(
    conn: &mut PgConnection,
    source: Source,
    uuid: Uuid,
) -> Result<Option<(Uuid, String)>, Error> {
    let found: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT target_uuid, resource_path FROM uuid_mapping \
          WHERE uuid = $1 AND resource = 'Observation' AND \"table\" = $2 \
            AND resource_path IS NOT NULL ORDER BY id LIMIT 1",
    )
    .bind(uuid)
    .bind(source.table())
    .fetch_optional(conn)
    .await?;
    Ok(found.and_then(|(record, path)| Some((record, source.observation_code(&path)?))))
}

/// The sensitivity of the encounter `uuid`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn sensitivity(conn: &mut PgConnection, uuid: Uuid) -> Result<Option<String>, Error> {
    Ok(sqlx::query_scalar::<_, Option<String>>(
        "SELECT sensitivity FROM form_encounter WHERE uuid = $1 LIMIT 1",
    )
    .bind(uuid)
    .fetch_optional(conn)
    .await?
    .flatten())
}
