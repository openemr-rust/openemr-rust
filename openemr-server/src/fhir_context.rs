//! The one patient a request in a patient's context may reach
//! (`fhir:FH7.26`), as OpenEMR's `BearerTokenAuthorizationStrategy` binds it.

use openemr_core::access::Wanted;
use openemr_db::api_access;
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::Caller;

/// A uuid in its written form.
fn written(text: &str) -> Option<Uuid> {
    Uuid::try_parse(text).ok().filter(|_| text.len() == 36)
}

/// The `patient` of a stored launch context.
fn named(context: &str) -> Option<Uuid> {
    let context: Value = serde_json::from_str(context).ok()?;
    written(context.get("patient")?.as_str()?)
}

/// Whether a stored launch context names a patient, readable or not.
fn names_one(context: &str) -> bool {
    match serde_json::from_str::<Value>(context) {
        Ok(context) => {
            !matches!(context.get("patient"), None | Some(Value::Null)) && context["patient"] != ""
        }
        Err(_) => !context.trim().is_empty(),
    }
}

/// Whether the caller's token was launched for a patient.
fn launched(caller: &Caller) -> bool {
    caller
        .scopes
        .iter()
        .any(|s| s == "launch/patient" || s == "launch")
}

/// Whether a token for which [`patient`] finds none is meant for one all the
/// same (`FH7.351`): one who is gone, or whom the user may no longer see.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn lost(
    conn: &mut PgConnection,
    caller: &Caller,
) -> Result<bool, openemr_db::Error> {
    if caller.role != "users" || !launched(caller) {
        return Ok(caller.role == "patient");
    }
    let context = api_access::token_context(conn, &caller.token_id).await?;
    Ok(context.as_deref().is_some_and(names_one))
}

/// The token's patient, if it has one.
///
/// # Errors
///
/// [`openemr_db::Error`] when the database fails.
pub(crate) async fn patient(
    conn: &mut PgConnection,
    caller: &Caller,
) -> Result<Option<Uuid>, openemr_db::Error> {
    if caller.role == "patient" {
        return Ok(written(&caller.subject));
    }
    if caller.role != "users" || !launched(caller) {
        return Ok(None);
    }
    let context = api_access::token_context(conn, &caller.token_id).await?;
    let Some(patient) = context.as_deref().and_then(named) else {
        return Ok(None);
    };
    // Only while the user may still see patients, and the patient exists.
    let may =
        openemr_db::access::check(conn, &caller.username, "patients", "demo", Wanted::Any).await?;
    if may && api_access::is_patient(conn, patient).await? {
        Ok(Some(patient))
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::{named, names_one};

    #[test]
    fn only_a_written_uuid_binds_a_patient() {
        let uuid = "00000000-0000-4000-8000-000000009801";
        assert!(named(&format!(r#"{{"patient":"{uuid}"}}"#)).is_some());
        for context in [
            "[]",
            "{}",
            "",
            r#"{"patient":""}"#,
            r#"{"patient":9801}"#,
            r#"{"patient":"00000000000040008000000000009801"}"#,
        ] {
            assert!(named(context).is_none(), "{context}");
        }
    }

    /// `FH7.351`: a context that names a patient, even one that cannot be
    /// read, is a limit; one that names none is not.
    #[test]
    fn a_context_names_a_patient_or_none() {
        for none in ["", "{}", "null", r#"{"patient":null}"#, r#"{"patient":""}"#] {
            assert!(!names_one(none), "{none}");
        }
        for one in [r#"{"patient":"x"}"#, r#"{"patient":7}"#, r#"{"patient":"#] {
            assert!(names_one(one), "{one}");
        }
    }
}
