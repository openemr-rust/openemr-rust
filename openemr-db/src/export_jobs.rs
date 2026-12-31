//! Bulk data export jobs and their files (`fhir:FH7.332`–`FH7.341`), as
//! OpenEMR's `FhirExportJobService` and `Document` keep them.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::Error;
use crate::password::comb_uuid;

/// What `documents.foreign_reference_table` says of an export's file.
const REFERENCE: &str = "ExportJob";

/// An export asked for.
#[derive(Debug, Clone, Copy)]
pub struct New<'a> {
    /// The user's uuid, the token's `sub`.
    pub user: &'a str,
    /// The client.
    pub client: &'a str,
    /// The token's id.
    pub token: &'a str,
    /// The local time from which changes are wanted, if any.
    pub since: Option<&'a str>,
    /// The format asked for.
    pub format: &'a str,
    /// The request's address, cut to the column's 128 characters.
    pub request: &'a str,
    /// The resources, by commas.
    pub resources: &'a str,
}

/// A job as stored.
#[derive(Debug, Clone)]
pub struct Job {
    /// `export_job.id`.
    pub id: i64,
    /// Its uuid.
    pub uuid: Uuid,
    /// When it began, an instant with its offset.
    pub started: Option<String>,
    /// The request's address.
    pub request: String,
    /// Whether it has ended.
    pub complete: bool,
    /// Its files, as JSON.
    pub output: Option<String>,
    /// Its files of errors, as JSON.
    pub errors: Option<String>,
}

/// Store a new job, being processed.
///
/// # Errors
///
/// [`Error::Sqlx`] when a query fails.
pub async fn create(conn: &mut PgConnection, new: &New<'_>) -> Result<Job, Error> {
    let uuid = comb_uuid();
    sqlx::query!(
        "INSERT INTO uuid_registry (uuid, table_name, table_id, table_vertical, couchdb, \
           document_drive, mapped, created) \
         VALUES ($1, 'export_job', '', '', '', 0, 0, CURRENT_TIMESTAMP(0))",
        uuid
    )
    .execute(&mut *conn)
    .await?;
    let request: String = new.request.chars().take(128).collect();
    let row = sqlx::query!(
        r#"INSERT INTO export_job (uuid, user_id, client_id, access_token_id, status, start_time,
             resource_include_time, output_format, request_uri, resources)
           VALUES ($1, $2, $3, $4, 'processing', date_trunc('second', LOCALTIMESTAMP),
             $5::text::timestamp, $6, $7, $8)
           RETURNING id, to_char(start_time AT TIME ZONE current_setting('TimeZone'),
             'YYYY-MM-DD"T"HH24:MI:SSTZH:TZM') AS started"#,
        uuid,
        new.user,
        new.client,
        new.token,
        new.since,
        new.format,
        request,
        new.resources
    )
    .fetch_one(conn)
    .await?;
    Ok(Job {
        id: row.id,
        uuid,
        started: row.started,
        request,
        complete: false,
        output: None,
        errors: None,
    })
}

/// The job `uuid`, when `client` asked for it as `user`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn find(
    conn: &mut PgConnection,
    uuid: Uuid,
    client: &str,
    user: &str,
) -> Result<Option<Job>, Error> {
    let job = sqlx::query_as!(
        Job,
        r#"SELECT id, uuid AS "uuid!", request_uri AS request, output, errors,
             status = 'completed' AS "complete!",
             to_char(start_time AT TIME ZONE current_setting('TimeZone'),
               'YYYY-MM-DD"T"HH24:MI:SSTZH:TZM') AS started
           FROM export_job WHERE uuid = $1 AND client_id = $2 AND user_id = $3"#,
        uuid,
        client,
        user
    )
    .fetch_optional(conn)
    .await?;
    Ok(job)
}

/// The job `id` has ended, with the files `output` and `errors` name.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn complete(
    conn: &mut PgConnection,
    id: i64,
    output: &str,
    errors: &str,
) -> Result<(), Error> {
    sqlx::query!(
        "UPDATE export_job SET output = $2, errors = $3, status = 'completed' WHERE id = $1",
        id,
        output,
        errors
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Remove the job `id`.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<(), Error> {
    sqlx::query!("DELETE FROM export_job WHERE id = $1", id)
        .execute(conn)
        .await?;
    Ok(())
}

/// The category exports are filed in, whose access decides who may have them.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn category(conn: &mut PgConnection) -> Result<Option<i64>, Error> {
    let id = sqlx::query_scalar!(
        r#"SELECT id::bigint AS "id!" FROM categories
           WHERE name COLLATE openemr_ci = 'FHIR Export Document' ORDER BY id LIMIT 1"#
    )
    .fetch_optional(conn)
    .await?;
    Ok(id)
}

/// Tie the document `document` to `job`: of no patient, two directories
/// deep, and gone an hour after the job began (`FH7.338`).
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn attach(conn: &mut PgConnection, document: i64, job: i64) -> Result<(), Error> {
    sqlx::query!(
        "UPDATE documents SET foreign_reference_id = $2, foreign_reference_table = $3, \
           path_depth = 2, date_expires = \
             (SELECT start_time + interval '1 hour' FROM export_job WHERE id = $2) \
         WHERE id::bigint = $1",
        document,
        job,
        REFERENCE
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The number of the export's file `uuid`, neither deleted nor expired.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn file(conn: &mut PgConnection, uuid: Uuid) -> Result<Option<i64>, Error> {
    let id = sqlx::query_scalar!(
        r#"SELECT id::bigint AS "id!" FROM documents
           WHERE uuid = $1 AND foreign_reference_table = $2 AND deleted = 0
             AND date_expires > LOCALTIMESTAMP"#,
        uuid,
        REFERENCE
    )
    .fetch_optional(conn)
    .await?;
    Ok(id)
}

/// A file taken from its job.
#[derive(Debug, Clone)]
pub struct Taken {
    /// Where the file was written.
    pub url: Option<String>,
    /// How many of its directories are below `documents`.
    pub path_depth: Option<i16>,
}

/// Mark deleted the files of the job `of`, or, without one, every export's
/// that has expired; what is left to remove from the disk.
///
/// # Errors
///
/// [`Error::Sqlx`] when the query fails.
pub async fn take(conn: &mut PgConnection, of: Option<i64>) -> Result<Vec<Taken>, Error> {
    let taken = sqlx::query_as!(
        Taken,
        "UPDATE documents SET deleted = 1, foreign_reference_id = NULL, \
           foreign_reference_table = NULL \
         WHERE foreign_reference_table = $2 AND deleted = 0 \
           AND CASE WHEN $1::bigint IS NULL THEN date_expires <= LOCALTIMESTAMP \
             ELSE foreign_reference_id = $1 END \
         RETURNING url, path_depth",
        of,
        REFERENCE
    )
    .fetch_all(conn)
    .await?;
    Ok(taken)
}
