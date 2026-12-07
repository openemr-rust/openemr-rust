//! The standard API's patient employer route (`AP6.98`–`AP6.101`), as
//! OpenEMR's `EmployerRestController` answers it
//! (`src/RestControllers/EmployerRestController.php`).

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use openemr_db::employers::{self, Search};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api_insurance_companies::{Parameters, linked, parameters};
use crate::api_patients::paged_links;
use crate::api_records::processing;
use crate::search_values::{codes, period};

/// The searches `parameters` make; `None` for a name that is not one, or
/// a value its parameter does not take (`AP6.99`).
fn searches(parameters: &Parameters) -> Option<Vec<Search>> {
    let mut out = Vec::new();
    for (name, _, values) in parameters {
        // An array within the array is no value.
        if name != "puuid" && values.iter().any(|(key, _)| key.contains('[')) {
            return None;
        }
        let texts = values.iter().map(|(_, v)| v.as_str());
        let terms = || texts.clone().flat_map(codes).collect();
        let periods = || texts.clone().map(period).collect::<Option<Vec<_>>>();
        out.push(match name.as_str() {
            "puuid" => continue,
            "pid" => {
                for value in texts.clone() {
                    let code = value.rsplit('|').next().unwrap_or_default();
                    Uuid::parse_str(code).ok()?;
                }
                Search::Nothing
            }
            "name" => Search::Name(texts.clone().map(str::to_owned).collect()),
            "occupation" => Search::Code("occupation", terms()),
            "industry" => Search::Code("industry", terms()),
            "start_date" => Search::Date("start_date", periods()?),
            "end_date" => Search::Date("end_date", periods()?),
            _ => return None,
        });
    }
    Some(out)
}

/// `GET /api/patient/:puuid/employer` (`AP6.98`): `base` is the site
/// address and the request's path.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub async fn list(
    conn: &mut PgConnection,
    base: &str,
    puuid: &str,
    raw_query: Option<&str>,
) -> Result<Response, openemr_db::Error> {
    // `AP6.7`.
    let Some(patient) = Uuid::try_parse(puuid).ok().filter(|_| puuid.len() == 36) else {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({"validationErrors": {"uuid": ["Invalid UUID format"]}})),
        )
            .into_response());
    };
    let parameters = parameters(raw_query);
    let Some(searches) = searches(&parameters) else {
        return Ok(processing(
            StatusCode::BAD_REQUEST,
            json!({"search": ["invalid or unsupported search parameter"]}),
            json!([]),
            json!([]),
        ));
    };
    let data: Vec<Value> = employers::search(conn, patient, &searches)
        .await?
        .into_iter()
        .map(Value::Object)
        .collect();
    Ok(processing(
        StatusCode::OK,
        json!([]),
        Value::Array(data),
        paged_links(base, &linked(&parameters), (0, 0, false)),
    ))
}
