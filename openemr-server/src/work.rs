//! What the work of every API request shares: a write is one transaction
//! (`AP6.132`), a failure's cause is logged, and a panic is an answer.

use axum::http::StatusCode;
use axum::response::Response;
use futures_util::FutureExt as _;
use sqlx::{Postgres, Transaction};

use crate::api::{failure, server_error};
use crate::api_documents::NewFile;

/// Why something failed, in words that hold no value from a request or a
/// row: a database's own message can quote one (`W0.30`).
pub(crate) trait Cause {
    /// The cause.
    fn cause(&self) -> String;

    /// How many characters a column holds, when a text was longer.
    fn too_long(&self) -> Option<String> {
        None
    }

    /// Whether a value sent is a number or date the database does not take.
    fn unreadable(&self) -> bool {
        false
    }

    /// Whether a text held a NUL, which PostgreSQL's cannot.
    fn holds_nul(&self) -> bool {
        false
    }
}

impl Cause for sqlx::Error {
    fn cause(&self) -> String {
        match self {
            Self::Database(error) => format!(
                "database error {}, table {}, constraint {}",
                error.code().unwrap_or_default(),
                error.table().unwrap_or("-"),
                error.constraint().unwrap_or("-"),
            ),
            Self::ColumnDecode { index, .. } => format!("column {index} could not be read"),
            Self::Decode(_) => "a value could not be read".to_owned(),
            Self::Encode(_) => "a value could not be sent".to_owned(),
            other => other.to_string(),
        }
    }

    fn too_long(&self) -> Option<String> {
        let error = self.as_database_error()?;
        (error.code()? == "22001").then(|| {
            // "value too long for type character varying(255)"
            let digits = error.message().rsplit('(').next().unwrap_or_default();
            digits.chars().filter(char::is_ascii_digit).collect()
        })
    }

    fn unreadable(&self) -> bool {
        // numeric_value_out_of_range, invalid_datetime_format,
        // datetime_field_overflow and invalid_text_representation.
        self.as_database_error().is_some_and(|error| {
            matches!(
                error.code().as_deref(),
                Some("22003" | "22007" | "22008" | "22P02")
            )
        })
    }

    fn holds_nul(&self) -> bool {
        // character_not_in_repertoire: text from Rust is UTF-8, so only a
        // NUL is not in it.
        self.as_database_error()
            .is_some_and(|error| error.code().as_deref() == Some("22021"))
    }
}

impl Cause for openemr_db::Error {
    fn unreadable(&self) -> bool {
        matches!(self, Self::Sqlx(error) if error.unreadable())
    }

    fn cause(&self) -> String {
        match self {
            Self::Sqlx(error) => error.cause(),
            other => other.to_string(),
        }
    }

    fn too_long(&self) -> Option<String> {
        match self {
            Self::Sqlx(error) => error.too_long(),
            _ => None,
        }
    }

    fn holds_nul(&self) -> bool {
        matches!(self, Self::Sqlx(error) if error.holds_nul())
    }
}

impl Cause for openemr_db::site_keys::KeyError {
    fn cause(&self) -> String {
        match self {
            Self::Sqlx(error) => error.cause(),
            // Its messages name a key's label, never its bytes.
            other => other.to_string(),
        }
    }
}

impl Cause for crate::api_documents::Failure {
    fn cause(&self) -> String {
        match self {
            Self::Db(error) => error.cause(),
            Self::Sqlx(error) => error.cause(),
            Self::Key(error) => error.cause(),
            Self::File(kind) => format!("a document file could not be written: {kind}"),
        }
    }

    fn too_long(&self) -> Option<String> {
        match self {
            Self::Db(error) => error.too_long(),
            Self::Sqlx(error) => error.too_long(),
            _ => None,
        }
    }

    fn holds_nul(&self) -> bool {
        match self {
            Self::Db(error) => error.holds_nul(),
            Self::Sqlx(error) => error.holds_nul(),
            _ => false,
        }
    }
}

impl Cause for axum::Error {
    fn cause(&self) -> String {
        self.to_string()
    }
}

impl Cause for axa::Error {
    fn cause(&self) -> String {
        self.to_string()
    }
}

impl Cause for tokio::task::JoinError {
    fn cause(&self) -> String {
        // Its own text quotes the panic's message.
        if self.is_panic() {
            "the request's task panicked"
        } else {
            "the request's task was cancelled"
        }
        .to_owned()
    }
}

/// OpenEMR's "Server Error", the cause logged (`AP6.133`); a text longer
/// than its column, or one that holds a NUL, is the request's own fault, and
/// is told (`AP6.136`, `AP6.143`).
#[allow(
    clippy::needless_pass_by_value,
    reason = "it is given to `map_err`, which passes the error itself"
)]
pub(crate) fn failed<E: Cause>(error: E) -> Response {
    if let Some(most) = error.too_long() {
        tracing::warn!(cause = %error.cause(), "a text was too long");
        let message = format!("A text is too long: the field it is for takes {most} characters");
        return failure(StatusCode::BAD_REQUEST, &message, 0);
    }
    if error.holds_nul() {
        tracing::warn!("a text held a NUL");
        let message = "A text holds a NUL character, which can't be stored or searched for";
        return failure(StatusCode::BAD_REQUEST, message, 0);
    }
    tracing::error!(cause = %error.cause(), "request failed");
    let mut answer = server_error();
    if error.unreadable() {
        answer.extensions_mut().insert(Unreadable);
    }
    answer
}

/// On the "Server Error" of a value the database did not take; of a write,
/// [`settle`] answers it as the request's fault (`AP6.144`).
#[derive(Debug, Clone, Copy)]
struct Unreadable;

/// On an answer that is an error though the write it answers is whole.
#[derive(Debug, Clone, Copy)]
struct Kept;

/// `answer`, an error OpenEMR gives after it has stored all it was asked to
/// (`AP6.67`, `AP6.91`): the write stays.
pub(crate) fn kept(mut answer: Response) -> Response {
    answer.extensions_mut().insert(Kept);
    answer
}

/// Whether what was written for `answer` stays (`AP6.132`).
fn stays(answer: &Response) -> bool {
    let status = answer.status();
    !(status.is_client_error() || status.is_server_error())
        || answer.extensions().get::<Kept>().is_some()
}

/// End a write's transaction as its answer says (`AP6.132`): kept when the
/// answer is a success, undone when it is a refusal or a failure. The file it
/// wrote goes the same way (`AP6.137`): dropped here, it is removed.
pub(crate) async fn settle(mut tx: Transaction<'_, Postgres>, mut answer: Response) -> Response {
    let file = answer.extensions_mut().remove::<NewFile>();
    if !stays(&answer) {
        if let Err(error) = tx.rollback().await {
            tracing::error!(cause = %error.cause(), "a refused write was not rolled back at once");
        }
        if answer.extensions().get::<Unreadable>().is_some() {
            let message = "A number or date is not one the field it is for takes";
            return failure(StatusCode::UNPROCESSABLE_ENTITY, message, 0);
        }
        return answer;
    }
    // PostgreSQL answers the COMMIT of a transaction in which a statement
    // failed by rolling it back, without an error; any statement tells.
    if let Err(error) = sqlx::query("SELECT 1").execute(&mut *tx).await {
        return failed(error);
    }
    match tx.commit().await {
        Ok(()) => {
            if let Some(file) = file {
                file.keep();
            }
            answer
        }
        Err(error) => {
            if let Some(file) = file.filter(|_| in_doubt(&error)) {
                tracing::error!(
                    file = file.name(),
                    "a file is kept that may have no document"
                );
                file.keep();
            }
            failed(error)
        }
    }
}

/// Whether a `COMMIT` that failed with `error` may have landed all the same:
/// the database did not say that it refused it.
fn in_doubt(error: &sqlx::Error) -> bool {
    error.as_database_error().is_none()
}

/// `work`, or `None` when it panicked: the request is then still answered
/// and audited (`AU5.19`). A transaction it held is rolled back.
pub(crate) async fn unpanicked<T>(work: impl Future<Output = T>) -> Option<T> {
    let done = std::panic::AssertUnwindSafe(work).catch_unwind().await;
    if done.is_err() {
        tracing::error!("a request's work panicked");
    }
    done.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database's answer with an SQLSTATE, as PostgreSQL words it.
    #[derive(Debug)]
    struct Said(&'static str, &'static str);

    impl std::fmt::Display for Said {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.1)
        }
    }

    impl std::error::Error for Said {}

    impl sqlx::error::DatabaseError for Said {
        fn message(&self) -> &str {
            self.1
        }
        fn code(&self) -> Option<std::borrow::Cow<'_, str>> {
            Some(self.0.into())
        }
        fn kind(&self) -> sqlx::error::ErrorKind {
            sqlx::error::ErrorKind::Other
        }
        fn as_error(&self) -> &(dyn std::error::Error + Send + Sync + 'static) {
            self
        }
        fn as_error_mut(&mut self) -> &mut (dyn std::error::Error + Send + Sync + 'static) {
            self
        }
        fn into_error(self: Box<Self>) -> Box<dyn std::error::Error + Send + Sync + 'static> {
            self
        }
    }

    /// What the checks say of `error`: too long, unreadable, holding a NUL.
    fn told(error: &impl Cause) -> (Option<String>, bool, bool) {
        (error.too_long(), error.unreadable(), error.holds_nul())
    }

    /// `AP6.144`: only the database's own word that a value is at fault makes
    /// it the request's fault, however the error is wrapped.
    #[test]
    fn a_failure_is_the_requests_only_as_the_database_says() {
        let long = "value too long for type character varying(255)";
        let nothing = (None, false, false);
        for (code, expected) in [
            ("22001", (Some("255".to_owned()), false, false)),
            ("22003", (None, true, false)),
            ("22007", (None, true, false)),
            ("22008", (None, true, false)),
            ("22P02", (None, true, false)),
            ("22021", (None, false, true)),
            ("23505", nothing.clone()),
        ] {
            let error = || sqlx::Error::Database(Box::new(Said(code, long)));
            assert_eq!(told(&error()), expected, "{code}");
            let db = openemr_db::Error::Sqlx(error());
            assert_eq!(told(&db), expected, "{code}");
            // A document's failure is never a number's or a date's.
            let filed = (expected.0.clone(), false, expected.2);
            let stored = crate::api_documents::Failure::Sqlx(error());
            assert_eq!(told(&stored), filed, "{code}");
            let stored = crate::api_documents::Failure::Db(db);
            assert_eq!(told(&stored), filed, "{code}");
            assert_eq!(
                stored.cause(),
                format!("database error {code}, table -, constraint -")
            );
        }
        // A site key is the server's own, whatever the database says of it.
        let key = openemr_db::site_keys::KeyError::Sqlx(sqlx::Error::Database(Box::new(Said(
            "22001", long,
        ))));
        assert_eq!(told(&key), nothing);
        assert_eq!(key.cause(), "database error 22001, table -, constraint -");
        // The frameworks' own words, which hold no value of ours.
        let closed = || std::io::Error::other("connection closed");
        assert_eq!(axum::Error::new(closed()).cause(), closed().to_string());
        let said = axa::Error::Message("no session".to_owned());
        assert_eq!(said.cause(), "no session");
        let lost = sqlx::Error::Decode("22P02".into());
        assert_eq!(told(&openemr_db::Error::Sqlx(lost)), nothing);
        let file = crate::api_documents::Failure::File(std::io::ErrorKind::StorageFull);
        assert_eq!(told(&file), nothing);
    }

    #[test]
    fn a_cause_names_no_value() {
        let error = sqlx::Error::Decode("Ada Lovelace".into());
        assert!(!openemr_db::Error::Sqlx(error).cause().contains("Ada"));
    }

    /// `AP6.133`: a failure's words in the log quote nothing: not a panic's
    /// message, nor a value that could not be read or sent.
    #[tokio::test]
    async fn every_cause_leaves_the_value_out() {
        let panicked = tokio::spawn(async { panic!("Ada Lovelace") });
        assert_eq!(
            panicked.await.expect_err("a panic").cause(),
            "the request's task panicked"
        );
        let cancelled = tokio::spawn(std::future::pending::<()>());
        cancelled.abort();
        assert_eq!(
            cancelled.await.expect_err("cancelled").cause(),
            "the request's task was cancelled"
        );
        let column = sqlx::Error::ColumnDecode {
            index: "lname".to_owned(),
            source: "Ada Lovelace".into(),
        };
        assert_eq!(column.cause(), "column lname could not be read");
        assert_eq!(column.too_long(), None);
        let sent = sqlx::Error::Encode("Ada Lovelace".into());
        assert_eq!(
            crate::api_documents::Failure::Sqlx(sent).cause(),
            "a value could not be sent"
        );
        let file = crate::api_documents::Failure::File(std::io::ErrorKind::StorageFull);
        assert_eq!(file.too_long(), None);
        assert!(
            file.cause()
                .starts_with("a document file could not be written")
        );
    }

    #[test]
    fn an_error_undoes_the_write_unless_it_was_whole() {
        assert!(!stays(&server_error()));
        assert!(!stays(&failure(StatusCode::BAD_REQUEST, "no", 0)));
        assert!(stays(&kept(server_error())));
        assert!(stays(&Response::default()));
    }

    #[test]
    fn a_commit_that_was_not_answered_is_in_doubt() {
        let lost = std::io::Error::from(std::io::ErrorKind::ConnectionReset);
        assert!(in_doubt(&sqlx::Error::Io(lost)));
    }

    #[tokio::test]
    async fn a_panic_is_no_answer() {
        assert_eq!(unpanicked(async { 1 }).await, Some(1));
        let panics = async {
            assert!(std::hint::black_box(false), "a test's own panic");
        };
        assert_eq!(unpanicked(panics).await, None);
    }
}
