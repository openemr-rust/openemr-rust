//! Bulk data export (`fhir:FH7.332`–`FH7.341`), as OpenEMR's
//! `FhirOperationExportRestController` runs it: within the request, each
//! resource a search whose results are written to a file, a line each.

use std::fmt::Write as _;
use std::time::Duration;

use axa::AppContext;
use axum::Json;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use openemr_core::scope::{Groups, Scope};
use openemr_db::export_jobs::{self, Job, New};
use openemr_db::site_keys::SiteKeys;
use serde_json::{Value, json};
use sqlx::PgConnection;
use tokio::time::Instant;
use uuid::Uuid;

use crate::api::Caller;
use crate::api_documents::{self, ExportFile, Failure, file_of};
use crate::fhir::{limited_to, search_for_export};
use crate::fhir_revinclude;
use crate::fhir_search::{by_patient_changed, full_uuid};
use crate::oauth::{SITE, Settings};
use crate::work::failed;

/// The resources exported (`FH7.335`): those whose service in OpenEMR is an
/// `IFhirExportableResourceService`, and how a group limits each.
const EXPORTED: [(&str, Limit); 28] = [
    ("AllergyIntolerance", Limit::Patient),
    ("Appointment", Limit::Patient),
    ("CarePlan", Limit::Patient),
    ("CareTeam", Limit::Patient),
    ("Condition", Limit::Patient),
    ("Coverage", Limit::Patient),
    ("Device", Limit::Patient),
    ("DiagnosticReport", Limit::Patient),
    ("DocumentReference", Limit::Patient),
    ("Encounter", Limit::Patient),
    ("Goal", Limit::Patient),
    ("Group", Limit::Patient),
    ("Immunization", Limit::Patient),
    ("Location", Limit::Homes),
    ("Media", Limit::Patient),
    ("MedicationDispense", Limit::Patient),
    ("MedicationRequest", Limit::Patient),
    ("Observation", Limit::Patient),
    ("Organization", Limit::None),
    ("Patient", Limit::Id),
    ("Person", Limit::None),
    ("Practitioner", Limit::None),
    ("Procedure", Limit::Patient),
    ("Provenance", Limit::None),
    ("RelatedPerson", Limit::Patient),
    ("ServiceRequest", Limit::Patient),
    ("Specimen", Limit::Patient),
    ("ValueSet", Limit::None),
];

/// How an export of a group limits a resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Limit {
    /// By `patient`.
    Patient,
    /// By `_id`: the patients themselves.
    Id,
    /// The facilities and the patients' own homes.
    Homes,
    /// Not at all: the resource is of no patient.
    None,
}

/// The formats OpenEMR takes for `_outputFormat`; each gives the same file.
const FORMATS: [&str; 3] = ["application/fhir+ndjson", "application/ndjson", "ndjson"];

/// How long an export may run before what is left is reported as an error.
const LONGEST: Duration = Duration::from_mins(2);

/// Whether `pattern` is a route of this module.
pub(crate) fn is_route(pattern: &str) -> bool {
    pattern.ends_with("/$export") || pattern.ends_with("/$bulkdata-status")
}

/// An `OperationOutcome` of the error `text`.
fn outcome(text: &str) -> Value {
    json!({
        "resourceType": "OperationOutcome",
        "issue": [{
            "severity": "error",
            "code": "processing",
            "details": { "text": text },
        }],
    })
}

fn refused(status: StatusCode, text: &str) -> Response {
    (status, Json(outcome(text))).into_response()
}

/// What an export's query asks for.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    format: Option<String>,
    since: Option<String>,
    kinds: Vec<String>,
}

/// The query's parameters, the last of each counting, as PHP reads it.
/// `_type` is the specification's name and `type` OpenEMR's (`FH7.334`).
fn asked(query: Option<&str>) -> Asked {
    let mut out = Asked::default();
    let mut kinds = String::new();
    for (key, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        match key.as_ref() {
            "_outputFormat" => out.format = Some(value.into_owned()),
            "_since" => out.since = Some(value.into_owned()).filter(|v| !v.is_empty()),
            "_type" | "type" => kinds = value.into_owned(),
            _ => {}
        }
    }
    for kind in kinds.split(',').map(str::trim).filter(|k| !k.is_empty()) {
        if !out.kinds.iter().any(|k| k == kind) {
            out.kinds.push(kind.to_owned());
        }
    }
    out
}

/// Whether `scopes` let a system read every `kind`: a scope limited to some
/// categories does not (`FH7.335`).
fn readable(scopes: &[String], kind: &str) -> bool {
    Scope::parse(&format!("system/{kind}.read")).is_ok_and(|scope| {
        Groups::new(scopes.iter().map(String::as_str)).contains(&scope)
            && limited_to(scopes, &scope).is_none()
    })
}

/// The resources to export, or the refusal (`FH7.335`).
fn wanted(scopes: &[String], asked: Vec<String>) -> Result<Vec<String>, String> {
    if let Some(kind) = asked.iter().find(|kind| !readable(scopes, kind)) {
        // The name is the request's own: only letters of it are repeated.
        let named: String = kind.chars().filter(char::is_ascii_alphabetic).collect();
        return Err(format!(
            "AccessToken does not grant access to resource {named}"
        ));
    }
    if !asked.is_empty() {
        return Ok(asked);
    }
    let all: Vec<String> = EXPORTED
        .iter()
        .filter(|(kind, _)| readable(scopes, kind))
        .map(|(kind, _)| (*kind).to_owned())
        .collect();
    if all.is_empty() {
        let none = "AccessToken does not grant access to any supported system resources";
        return Err(none.to_owned());
    }
    Ok(all)
}

/// The search that exports a resource, for the group's `patients` if any.
fn query_of(limit: Limit, since: Option<&str>, patients: Option<&[String]>) -> String {
    let mut query = form_urlencoded::Serializer::new(String::new());
    if let Some(patients) = patients {
        match limit {
            Limit::Patient => {
                query.append_pair("patient", &patients.join(","));
            }
            Limit::Id => {
                query.append_pair("_id", &patients.join(","));
            }
            Limit::Homes | Limit::None => {}
        }
    }
    if let Some(since) = since {
        query.append_pair("_lastUpdated", &format!("ge{since}"));
    }
    query.finish()
}

/// `resources` as a file: a line each.
fn lines(resources: &[Value]) -> String {
    let mut out = String::new();
    for resource in resources {
        let _ = writeln!(out, "{resource}");
    }
    out
}

/// An export being run.
struct Run<'a> {
    ctx: &'a AppContext,
    keys: &'a SiteKeys,
    username: &'a str,
    scopes: &'a [String],
    base: &'a str,
    category: i64,
    job: &'a Job,
    since: Option<&'a str>,
    /// The group's patients, when it is a group's.
    patients: Option<&'a [String]>,
}

impl Run<'_> {
    /// Store `content` as a file of the job, and what the job says of it.
    async fn store(&self, kind: &str, name: &str, content: &str) -> Result<Value, Failure> {
        let mut tx = self.ctx.db.begin().await?;
        let file = ExportFile {
            job: self.job.id,
            category: self.category,
            name,
            owner: self.username,
            content: content.as_bytes(),
        };
        let (uuid, on_disk) = api_documents::store_export(&mut tx, self.keys, &file).await?;
        tx.commit().await?;
        on_disk.keep();
        Ok(json!({ "type": kind, "url": format!("{}/Binary/{uuid}", self.base) }))
    }

    async fn store_error(&self, text: &str) -> Result<Value, Failure> {
        let kind = "OperationOutcome";
        let name = format!("{kind}-{}-{}.ndjson", self.job.uuid, Uuid::new_v4());
        self.store(kind, &name, &lines(&[outcome(text)])).await
    }

    /// The resources of `kind`, and their provenance when `provenance`;
    /// `None` when they could not be read.
    async fn found(
        &self,
        conn: &mut PgConnection,
        (kind, limit): (&str, Limit),
        provenance: bool,
    ) -> Option<(Vec<Value>, Vec<Value>)> {
        // A group of no one has nothing of a patient's: a search for no
        // patient would be a search for all of them.
        if self.patients.is_some_and(<[String]>::is_empty)
            && matches!(limit, Limit::Patient | Limit::Id)
        {
            return Some((Vec::new(), Vec::new()));
        }
        // OpenEMR gives specimens no time of change to search by.
        let since = self.since.filter(|_| kind != "Specimen");
        let query = query_of(limit, since, self.patients);
        let homes = self.patients.filter(|_| limit == Limit::Homes);
        let caller = (self.username, self.scopes);
        let mut answer = search_for_export(conn, self.keys, caller, (kind, &query), homes).await?;
        // An appointment's provenance is not exported, as in OpenEMR.
        if provenance && !["Appointment", "Person"].contains(&kind) {
            answer = fhir_revinclude::include(conn, kind, "", answer)
                .await
                .ok()?;
        }
        if answer.status() != StatusCode::OK {
            return None;
        }
        let body = axum::body::to_bytes(answer.into_body(), usize::MAX)
            .await
            .ok()?;
        let mut bundle: Value = serde_json::from_slice(&body).ok()?;
        let entries = match bundle.get_mut("entry").map(Value::take) {
            Some(Value::Array(entries)) => entries,
            _ => Vec::new(),
        };
        Some(
            entries
                .into_iter()
                .map(|mut entry| entry["resource"].take())
                .partition(|resource| resource["resourceType"] == kind),
        )
    }

    /// Every resource of `kinds` to its file (`FH7.336`, `FH7.337`): the
    /// job's files, and those of its errors.
    async fn all(&self, kinds: &[String]) -> Result<(Vec<Value>, Vec<Value>), Failure> {
        let ends = Instant::now() + LONGEST;
        let with_provenance = kinds.iter().any(|kind| kind == "Provenance");
        let mut provenance = Vec::new();
        let (mut output, mut errors) = (Vec::new(), Vec::new());
        for kind in kinds {
            if kind == "Provenance" {
                continue;
            }
            let Some(exported) = EXPORTED.iter().find(|(known, _)| known == kind) else {
                let text = "Resource does not support this export operation";
                errors.push(self.store_error(text).await?);
                continue;
            };
            if Instant::now() >= ends {
                errors.push(self.store_error("Export process timed out").await?);
                continue;
            }
            let found = {
                let mut conn = self.ctx.db.acquire().await?;
                self.found(&mut conn, *exported, with_provenance).await
            };
            let Some((resources, of_them)) = found else {
                let text = format!(
                    "An unknown system error occurred during the export for resource {kind}"
                );
                errors.push(self.store_error(&text).await?);
                continue;
            };
            provenance.extend(of_them);
            if !resources.is_empty() {
                let name = format!("{kind}-{}.ndjson", self.job.uuid);
                output.push(self.store(kind, &name, &lines(&resources)).await?);
            }
        }
        if !provenance.is_empty() {
            let name = format!("Provenance-{}.ndjson", self.job.uuid);
            let content = lines(&provenance);
            output.push(self.store("Provenance", &name, &content).await?);
        }
        Ok((output, errors))
    }
}

/// The patients of the group `id`, none when there is no such group.
async fn members(
    conn: &mut PgConnection,
    keys: &SiteKeys,
    caller: (&str, &[String]),
    id: &str,
) -> Vec<String> {
    let Some(id) = full_uuid(id) else {
        return Vec::new();
    };
    let query = format!("_id={id}");
    let Some(answer) = search_for_export(conn, keys, caller, ("Group", &query), None).await else {
        return Vec::new();
    };
    let Ok(body) = axum::body::to_bytes(answer.into_body(), usize::MAX).await else {
        return Vec::new();
    };
    let bundle: Value = serde_json::from_slice(&body).unwrap_or_default();
    let members = bundle.pointer("/entry/0/resource/member");
    members
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| m.pointer("/entity/reference")?.as_str())
        .filter_map(|reference| reference.strip_prefix("Patient/"))
        .map(str::to_owned)
        .collect()
}

/// Remove from the disk the files `taken` from their job.
fn remove(keys: &SiteKeys, taken: &[export_jobs::Taken]) {
    for file in taken {
        let url = file.url.as_deref().unwrap_or_default();
        let Some(path) = file_of(keys.site_dir(), url, file.path_depth) else {
            continue;
        };
        if let Err(error) = std::fs::remove_file(&path) {
            tracing::error!(cause = %error.kind(), "an export's file was not removed");
        }
        // The job's own directory, once it is empty.
        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

/// Whether the headers are those an export needs (`FH7.333`).
fn headers_problem(headers: &HeaderMap) -> Option<&'static str> {
    let is =
        |name: &str, wanted: &str| headers.get(name).and_then(|v| v.to_str().ok()) == Some(wanted);
    if !is("accept", "application/fhir+json") {
        return Some("'Accept' header invalid");
    }
    (!is("prefer", "respond-async")).then_some("'Prefer' header invalid")
}

/// `GET …/$export` (`FH7.333`–`FH7.338`).
async fn start(
    (ctx, settings): (&AppContext, &Settings),
    (caller, keys): (&Caller, &SiteKeys),
    (path, query, group): (&str, Option<&str>, Option<&str>),
    headers: &HeaderMap,
) -> Result<Response, Failure> {
    if let Some(problem) = headers_problem(headers) {
        return Ok(refused(StatusCode::BAD_REQUEST, problem));
    }
    let asked = asked(query);
    let since = asked.since.map(|s| s.replace(' ', "+"));
    let mut conn = ctx.db.acquire().await?;
    let since_local = match &since {
        None => None,
        Some(since) => {
            let changed = ("_lastUpdated".to_owned(), format!("ge{since}"));
            let bad = "Invalid date format for _since parameter";
            let Ok(mut search) = by_patient_changed(&[changed]) else {
                return Ok(refused(StatusCode::BAD_REQUEST, bad));
            };
            search.localize(&mut conn).await?;
            match search.changed.as_slice() {
                [one] if one.len() == 1 => Some(one[0].1.clone()),
                _ => return Ok(refused(StatusCode::BAD_REQUEST, bad)),
            }
        }
    };
    let kinds = match wanted(&caller.scopes, asked.kinds) {
        Ok(kinds) => kinds,
        Err(text) => return Ok(refused(StatusCode::UNAUTHORIZED, &text)),
    };
    let format = asked.format.as_deref().unwrap_or(FORMATS[0]);
    if !FORMATS.contains(&format) {
        return Ok(refused(StatusCode::BAD_REQUEST, "outputFormat is invalid"));
    }
    let Some(category) = export_jobs::category(&mut conn).await? else {
        tracing::error!("there is no category for exports");
        let text = "An internal server error occurred";
        return Ok(refused(StatusCode::INTERNAL_SERVER_ERROR, text));
    };
    remove(keys, &export_jobs::take(&mut conn, None).await?);
    let base = format!("{}/apis/{SITE}/fhir", settings.site_address);
    let request = match query {
        Some(query) => format!("{}/apis/{SITE}{path}?{query}", settings.site_address),
        None => format!("{}/apis/{SITE}{path}", settings.site_address),
    };
    let new = New {
        user: &caller.subject,
        client: caller.client(),
        token: &caller.token_id,
        since: since_local.as_deref(),
        format,
        request: &request,
        resources: &kinds.join(","),
    };
    let job = export_jobs::create(&mut conn, &new).await?;
    let who = (caller.username.as_str(), caller.scopes.as_slice());
    let patients = match group {
        Some(id) => Some(members(&mut conn, keys, who, id).await),
        None => None,
    };
    drop(conn);
    let run = Run {
        ctx,
        keys,
        username: &caller.username,
        scopes: &caller.scopes,
        base: &base,
        category,
        job: &job,
        since: since.as_deref(),
        patients: patients.as_deref(),
    };
    let ran = run.all(&kinds).await;
    let mut conn = ctx.db.acquire().await?;
    let (output, errors) = match ran {
        Ok(ran) => ran,
        Err(error) => {
            // Nobody is told of the job: its files are not left behind.
            remove(keys, &export_jobs::take(&mut conn, Some(job.id)).await?);
            export_jobs::delete(&mut conn, job.id).await?;
            return Err(error);
        }
    };
    let (output, errors) = (Value::Array(output), Value::Array(errors));
    export_jobs::complete(&mut conn, job.id, &output.to_string(), &errors.to_string()).await?;
    let status = format!("{base}/$bulkdata-status?job={}", job.uuid);
    Ok((
        StatusCode::ACCEPTED,
        [
            (header::CONTENT_LOCATION, status),
            (header::CONTENT_TYPE, "application/json".to_owned()),
        ],
    )
        .into_response())
}

/// `GET` and `DELETE /fhir/$bulkdata-status` (`FH7.339`, `FH7.340`).
async fn status(
    ctx: &AppContext,
    (caller, keys): (&Caller, &SiteKeys),
    query: Option<&str>,
    delete: bool,
) -> Result<Response, Failure> {
    let named = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .filter(|(key, _)| key == "job")
        .last()
        .map(|(_, value)| value.into_owned())
        .filter(|value| !value.is_empty());
    let Some(named) = named else {
        let text = "The 'job' query parameter is required";
        return Ok(refused(StatusCode::BAD_REQUEST, text));
    };
    let mut conn = ctx.db.acquire().await?;
    let job = match full_uuid(&named) {
        Some(uuid) => export_jobs::find(&mut conn, uuid, caller.client(), &caller.subject).await?,
        None => None,
    };
    let Some(job) = job else {
        let text = "The job id you submitted was not found";
        return Ok(refused(StatusCode::NOT_FOUND, text));
    };
    if delete {
        let mut tx = sqlx::Connection::begin(&mut *conn).await?;
        let taken = export_jobs::take(&mut tx, Some(job.id)).await?;
        export_jobs::delete(&mut tx, job.id).await?;
        tx.commit().await?;
        remove(keys, &taken);
        return Ok(StatusCode::ACCEPTED.into_response());
    }
    if !job.complete {
        return Ok(StatusCode::ACCEPTED.into_response());
    }
    let listed = |stored: Option<&str>| -> Value {
        stored
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_else(|| json!([]))
    };
    Ok(Json(json!({
        "transactionTime": job.started,
        "request": job.request,
        "requiresAccessToken": true,
        "output": listed(job.output.as_deref()),
        "error": listed(job.errors.as_deref()),
    }))
    .into_response())
}

/// The answer to an export's routes, once the scope is held and the ACL
/// allows.
pub(crate) async fn answer(
    ctx: &AppContext,
    who: (&Caller, &SiteKeys),
    (method, path, query): (&str, &str, Option<&str>),
    params: &[&str],
    headers: &HeaderMap,
) -> Response {
    let answered = async {
        let settings = {
            let mut conn = ctx.db.acquire().await?;
            Settings::read(&mut conn).await?
        };
        if !settings.system_scopes {
            return Ok(StatusCode::NOT_IMPLEMENTED.into_response());
        }
        if path.ends_with("/$bulkdata-status") {
            return status(ctx, who, query, method == "DELETE").await;
        }
        let asked = (path, query, params.first().copied());
        start((ctx, &settings), who, asked, headers).await
    };
    answered
        .await
        .unwrap_or_else(|error: Failure| failed(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scopes(held: &[&str]) -> Vec<String> {
        held.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_last_parameter_counts_and_a_type_is_exported_once() {
        let asked = asked(Some(
            "_type=Goal&type=Patient,Condition,Patient,&_since=2026&_outputFormat=ndjson",
        ));
        assert_eq!(asked.kinds, ["Patient", "Condition"], "FH7.334");
        assert_eq!(asked.since.as_deref(), Some("2026"));
        assert_eq!(asked.format.as_deref(), Some("ndjson"));
        assert_eq!(super::asked(None), Asked::default());
    }

    #[test]
    fn only_whole_scopes_export() {
        let held = scopes(&[
            "system/Patient.rs",
            "system/Goal.read",
            "system/Condition.rs?category=problem-list-item",
            "user/Encounter.read",
        ]);
        assert_eq!(
            wanted(&held, Vec::new()).expect("some"),
            ["Goal", "Patient"],
            "FH7.335"
        );
        for refused in ["Condition", "Encounter", "Nonsense"] {
            let asked = vec!["Patient".to_owned(), refused.to_owned()];
            let why = wanted(&held, asked).expect_err(refused);
            assert!(why.ends_with(refused), "{why}");
        }
        assert!(wanted(&scopes(&["user/Patient.read"]), Vec::new()).is_err());
    }

    #[test]
    fn a_group_limits_what_is_of_a_patient() {
        let group = ["a".to_owned(), "b".to_owned()];
        let of = |limit, since| query_of(limit, since, Some(&group));
        assert_eq!(of(Limit::Patient, None), "patient=a%2Cb");
        assert_eq!(
            of(Limit::Id, Some("2026-01-01T00:00:00+00:00")),
            "_id=a%2Cb&_lastUpdated=ge2026-01-01T00%3A00%3A00%2B00%3A00"
        );
        assert_eq!(of(Limit::None, None), "");
        assert_eq!(query_of(Limit::Patient, None, None), "");
    }

    #[test]
    fn a_file_is_a_resource_a_line() {
        let text = lines(&[json!({"a": "x\ny"}), json!({"b": 1})]);
        assert_eq!(text, "{\"a\":\"x\\ny\"}\n{\"b\":1}\n", "FH7.336");
    }

    #[test]
    fn an_export_is_asked_for_asynchronously() {
        let mut headers = HeaderMap::new();
        assert_eq!(headers_problem(&headers), Some("'Accept' header invalid"));
        let fhir = "application/fhir+json".parse().expect("value");
        headers.insert(header::ACCEPT, fhir);
        assert_eq!(headers_problem(&headers), Some("'Prefer' header invalid"));
        headers.insert("prefer", "respond-async".parse().expect("value"));
        assert_eq!(headers_problem(&headers), None);
    }
}
