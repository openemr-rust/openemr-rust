//! Patients' stated preferences, as OpenEMR's two preference observation
//! services read them
//! (`src/Services/FHIR/Observation/FhirObservation*PreferenceService.php`).

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::fhir_conditions::within;
use crate::records::objects;

/// What the preference is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Which treatments are wanted.
    Treatment,
    /// How care is wanted.
    CareExperience,
}

impl Kind {
    const fn table(self) -> &'static str {
        match self {
            Self::Treatment => "patient_treatment_intervention_preferences",
            Self::CareExperience => "patient_care_experience_preferences",
        }
    }
}

/// The preferences of `kind` whose uuid is in every set of `ids` and whose
/// patient is in every set of `patients`, the latest first.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn search(
    conn: &mut PgConnection,
    kind: Kind,
    ids: &[Vec<Uuid>],
    patients: &[Vec<Uuid>],
) -> Result<Vec<Map<String, Value>>, Error> {
    let mut binds = Vec::new();
    // Safe: the table is a constant.
    let mut query = format!(
        "SELECT x.uuid::text AS uuid, p.uuid::text AS puuid, x.observation_code AS code, \
           x.observation_code_text AS code_text, x.value_type, x.value_code, \
           x.value_code_system, x.value_display, x.value_text, x.value_boolean::text AS value_boolean, \
           to_char(x.effective_datetime, 'YYYY-MM-DD HH24:MI:SS') AS date, x.status, x.note \
         FROM {} x JOIN patient_data p ON p.pid = x.patient_id WHERE x.uuid IS NOT NULL",
        kind.table()
    );
    for set in ids {
        within(&mut query, &mut binds, &["x.uuid"], set);
    }
    for set in patients {
        within(&mut query, &mut binds, &["p.uuid"], set);
    }
    query.push_str(" ORDER BY x.effective_datetime DESC, x.id DESC");
    objects(conn, query, binds).await
}
