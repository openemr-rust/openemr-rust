//! Average blood pressures (`fhir:FH7.155`–`FH7.157`), made when asked for
//! from the readings that are there.

use openemr_db::fhir_vitals::{self, Source};
use openemr_db::{fhir_averages, records};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::resource::CODES;
use crate::fhir_encounter::{Asking, coding, given, instant, may_see};
use crate::fhir_search::full_uuid;

/// The code of an average blood pressure.
pub(super) const CODE: &str = "96607-7";

const LOINC: &str = "http://loinc.org";
const PROFILE: &str =
    "http://hl7.org/fhir/us/core/StructureDefinition/us-core-average-blood-pressure";

/// Which readings an average is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Span {
    LastFive,
    ThreeDays,
    Encounter,
}

impl Span {
    /// How its id is kept, after the code.
    const fn key(self) -> &'static str {
        match self {
            Self::LastFive => "96607-7&calculation=bp-MeanLast5",
            Self::ThreeDays => "96607-7&calculation=bp-Mean3Day",
            Self::Encounter => "96607-7&calculation=bp-MeanEncounter",
        }
    }

    const fn words(self) -> &'static str {
        match self {
            Self::LastFive => "Mean of the last five readings",
            Self::ThreeDays => "Mean of the readings of the last three days",
            Self::Encounter => "Mean of the readings of the encounter",
        }
    }
}

/// An average to be made: of what, whose, and from which readings.
struct Average<'a> {
    span: Span,
    patient: Uuid,
    encounter: Option<Uuid>,
    readings: Vec<&'a Map<String, Value>>,
}

/// The mean of one pressure, to a tenth.
fn mean(readings: &[&Map<String, Value>], key: &str) -> Option<f64> {
    let values: Vec<f64> = readings
        .iter()
        .filter_map(|r| given(r, key)?.parse().ok())
        .collect();
    let count = u32::try_from(values.len()).ok().filter(|n| *n > 0)?;
    let mean = values.iter().sum::<f64>() / f64::from(count);
    Some((mean * 10.0).round() / 10.0)
}

/// The averages of one patient's `readings`, the latest first (`FH7.155`).
fn averages<'a>(patient: Uuid, readings: &[&'a Map<String, Value>]) -> Vec<Average<'a>> {
    let of = |span, encounter, readings: Vec<&'a Map<String, Value>>| Average {
        span,
        patient,
        encounter,
        readings,
    };
    let mut out = vec![
        of(
            Span::LastFive,
            None,
            readings.iter().take(5).copied().collect(),
        ),
        of(
            Span::ThreeDays,
            None,
            readings
                .iter()
                .filter(|r| given(r, "recent").is_some())
                .copied()
                .collect(),
        ),
    ];
    let mut seen = Vec::new();
    for reading in readings {
        let Some(encounter) = given(reading, "euuid").and_then(full_uuid) else {
            continue;
        };
        if seen.contains(&encounter) {
            continue;
        }
        seen.push(encounter);
        let held = readings
            .iter()
            .filter(|r| given(r, "euuid").and_then(full_uuid) == Some(encounter))
            .copied()
            .collect();
        out.push(of(Span::Encounter, Some(encounter), held));
    }
    out.retain(|average| !average.readings.is_empty());
    out
}

/// The first and last times of the readings.
fn period<'a>(readings: &[&'a Map<String, Value>]) -> Option<(&'a str, &'a str)> {
    let mut dates: Vec<&str> = readings.iter().filter_map(|r| given(r, "date")).collect();
    dates.sort_unstable();
    Some((dates.first()?, dates.last()?))
}

/// The resource of an average (`FH7.156`) as the observation `id`, made from
/// the observations `sources`.
fn resource(average: &Average<'_>, id: Uuid, sources: &[Uuid], offset: &str) -> Value {
    let profiles = ["", "|7.0.0", "|8.0.0"].map(|v| format!("{PROFILE}{v}"));
    let category = "http://terminology.hl7.org/CodeSystem/observation-category";
    let named = "Blood pressure panel mean systolic and mean diastolic";
    let components: Vec<Value> = [
        ("systolic", "96608-5", "Systolic blood pressure mean"),
        ("diastolic", "96609-3", "Diastolic blood pressure mean"),
    ]
    .into_iter()
    .filter_map(|(key, code, name)| {
        Some(json!({
            "code": { "coding": [coding(LOINC, code, Some(name))] },
            "valueQuantity": {
                "value": mean(&average.readings, key)?,
                "unit": "mm[Hg]",
                "system": "http://unitsofmeasure.org",
                "code": "mm[Hg]",
            },
        }))
    })
    .collect();
    let mut out = json!({
        "resourceType": "Observation",
        "id": id.to_string(),
        "meta": { "versionId": "1", "profile": profiles },
        "status": "final",
        "category": [{ "coding": [coding(category, "vital-signs", Some("Vital Signs"))] }],
        "code": {
            "coding": [coding(LOINC, CODE, Some(named))],
            "text": average.span.words(),
        },
        "subject": { "reference": format!("Patient/{}", average.patient) },
        "component": components,
        "derivedFrom": sources
            .iter()
            .map(|s| json!({ "reference": format!("Observation/{s}") }))
            .collect::<Vec<_>>(),
    });
    if let Some(encounter) = average.encounter {
        out["encounter"] = json!({ "reference": format!("Encounter/{encounter}") });
    }
    if let Some((start, end)) = period(&average.readings) {
        out["effectivePeriod"] =
            json!({ "start": instant(start, offset), "end": instant(end, offset) });
        out["meta"]["lastUpdated"] = json!(instant(end, offset));
    }
    out
}

/// The readings `asking` may see, for the patients in every set of
/// `patients`; or, for a read by id, those the average could be of.
async fn visible(
    conn: &mut PgConnection,
    (patients, ids): (&[Vec<Uuid>], &[Vec<Uuid>]),
    asking: Asking<'_>,
) -> Result<Vec<Map<String, Value>>, openemr_db::Error> {
    let mut patients = patients.to_vec();
    let mut encounter = None;
    if let Some(wanted) = ids.first() {
        let Some(id) = wanted.first() else {
            return Ok(Vec::new());
        };
        if let Some((patient, _)) =
            fhir_vitals::observation(conn, Source::PatientAverage, *id).await?
        {
            patients.push(vec![patient]);
        } else if let Some((held, _)) =
            fhir_vitals::observation(conn, Source::EncounterAverage, *id).await?
        {
            encounter = Some(held);
        } else {
            return Ok(Vec::new());
        }
    }
    let mut out = Vec::new();
    for reading in fhir_averages::readings(conn, &patients, encounter).await? {
        let shown = match asking {
            Asking::Staff(username) => may_see(conn, username, &reading).await?,
            Asking::Patient(_) => true,
        };
        if shown {
            out.push(reading);
        }
    }
    Ok(out)
}

/// The id of an average, and those of the blood pressures it is made from.
async fn identified(
    conn: &mut PgConnection,
    average: &Average<'_>,
) -> Result<Option<(Uuid, Vec<Uuid>)>, openemr_db::Error> {
    let (source, target) = match average.encounter {
        Some(encounter) => (Source::EncounterAverage, encounter),
        None => (Source::PatientAverage, average.patient),
    };
    let made = fhir_vitals::observation_ids(conn, source, target, &[average.span.key()]).await?;
    let Some(pressure) = CODES.iter().position(|c| *c == "85354-9") else {
        return Ok(None);
    };
    let mut sources = Vec::new();
    for reading in &average.readings {
        if let Some(form) = given(reading, "form_uuid").and_then(full_uuid) {
            let ids = fhir_vitals::observation_ids(conn, Source::Vitals, form, &CODES).await?;
            sources.extend(ids.get(pressure).copied());
        }
    }
    Ok(made.first().map(|id| (*id, sources)))
}

/// The average blood pressures of the search that `asking` may see, each with
/// the day its readings begin.
pub(super) async fn made(
    conn: &mut PgConnection,
    (patients, ids): (&[Vec<Uuid>], &[Vec<Uuid>]),
    asking: Asking<'_>,
    offset: &str,
) -> Result<Vec<(String, Value)>, openemr_db::Error> {
    records::fill_missing_uuids(conn, records::Table::FormVitals).await?;
    let readings = visible(conn, (patients, ids), asking).await?;
    let mut out = Vec::new();
    for group in readings.chunk_by(|a, b| a.get("puuid") == b.get("puuid")) {
        let Some(patient) = group
            .first()
            .and_then(|r| given(r, "puuid"))
            .and_then(full_uuid)
        else {
            continue;
        };
        let group: Vec<&Map<String, Value>> = group.iter().collect();
        for average in averages(patient, &group) {
            let Some((id, sources)) = identified(conn, &average).await? else {
                continue;
            };
            if !ids.iter().all(|set| set.contains(&id)) {
                continue;
            }
            let began = period(&average.readings).map_or_default(|(start, _)| start.to_owned());
            out.push((began, resource(&average, id, &sources, offset)));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{Span, averages, mean};
    use serde_json::{Map, Value, json};
    use uuid::Uuid;

    #[test]
    fn each_average_is_of_its_own_readings() {
        let encounter = "9a0e0000-0000-4000-8000-000000000001";
        let rows: Vec<Map<String, Value>> = (0..7)
            .map(|n| {
                let mut row = json!({"systolic": (100 + n).to_string(), "date": "d"});
                if n == 6 {
                    row["euuid"] = json!(encounter);
                    row["recent"] = json!("1");
                }
                row.as_object().expect("object").clone()
            })
            .collect();
        let rows: Vec<&Map<String, Value>> = rows.iter().collect();
        let made = averages(Uuid::nil(), &rows);
        let sizes: Vec<(Span, usize)> = made.iter().map(|a| (a.span, a.readings.len())).collect();
        assert_eq!(
            sizes,
            [
                (Span::LastFive, 5),
                (Span::ThreeDays, 1),
                (Span::Encounter, 1)
            ]
        );
        assert_eq!(mean(&rows[..3], "systolic"), Some(101.0));
        assert_eq!(mean(&rows[..2], "systolic"), Some(100.5));
        assert!(averages(Uuid::nil(), &[]).is_empty());
    }
}
