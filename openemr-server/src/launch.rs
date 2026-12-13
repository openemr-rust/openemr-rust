//! SMART launch tokens (`AC4.168`, `AC4.169`) and the launch context of a
//! token response (`AC4.133`, `SMARTSessionTokenContextBuilder`).

use serde_json::{Map, Value};

/// The intents a launch token may carry (`SMARTLaunchToken::VALID_INTENTS`).
pub const INTENTS: [&str; 6] = [
    "patient.demographics.dialog",
    "appointment.edit.dialog",
    "encounter.forms.dialog",
    "main.tab",
    "questionnaire.assessment.dialog",
    "patient.portal",
];

/// The portal's intent.
pub const PORTAL_INTENT: &str = "patient.portal";

/// The SMART style path under the OAuth base (`AC4.174`).
pub const STYLE_PATH: &str = "/smart/smart-style";

/// A launch token read (`SMARTLaunchToken::deserialize`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LaunchToken {
    /// `p`, the patient's UUID.
    pub patient: Option<Value>,
    /// `e`, the encounter's UUID.
    pub encounter: Option<Value>,
    /// `i`, a known intent.
    pub intent: Option<String>,
    /// `apt`, the appointment's UUID.
    pub appointment: Option<Value>,
    /// `fc`, fhirContext items, each once.
    pub fhir_context: Vec<Value>,
    /// `ctx`, the app context.
    pub app_context: Option<String>,
}

/// PHP's `empty()` of a decoded JSON value.
fn php_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty() || s == "0",
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
    }
}

/// A present, non-empty member.
fn member<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    object.get(key).filter(|v| !php_empty(v))
}

/// PHP's `FILTER_VALIDATE_URL`, near enough: a scheme, printable ASCII
/// without spaces, and a host unless the scheme is `mailto`, `news` or
/// `file`.
#[must_use]
pub fn php_valid_url(text: &str) -> bool {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_graphic()) {
        return false;
    }
    let Some((scheme, rest)) = text.split_once(':') else {
        return false;
    };
    let scheme_ok = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    if !scheme_ok {
        return false;
    }
    if ["mailto", "news", "file"].contains(&scheme.to_ascii_lowercase().as_str()) {
        return !rest.is_empty();
    }
    rest.strip_prefix("//")
        .map(|r| r.split(['/', '?', '#']).next().unwrap_or_default())
        .map(|authority| authority.rsplit('@').next().unwrap_or_default())
        .is_some_and(|host| !host.is_empty() && !host.starts_with(':'))
}

fn type_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_uppercase())
        && text.chars().all(|c| c.is_ascii_alphanumeric())
}

fn resource_id(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
}

/// Check a fhirContext item (`AC4.169`, `addFhirContextItem`).
///
/// # Errors
///
/// OpenEMR's reason when the item is invalid.
pub fn check_item(item: &Value) -> Result<(), &'static str> {
    let Value::Object(item) = item else {
        return Err("FHIR launch context item is invalid");
    };
    if item
        .keys()
        .any(|k| !["reference", "canonical", "identifier", "type", "role"].contains(&k.as_str()))
    {
        return Err("FHIR context item contains unsupported key");
    }
    let present = |key: &str| item.get(key).filter(|v| !v.is_null());
    let (reference, canonical, identifier) = (
        present("reference"),
        present("canonical"),
        present("identifier"),
    );
    if reference.is_none() && canonical.is_none() && identifier.is_none() {
        return Err("FHIR context item must include a reference, canonical, or identifier");
    }
    if let Some(reference) = reference {
        let Some((kind, id)) = reference.as_str().and_then(|r| r.split_once('/')) else {
            return Err("FHIR context resource reference is invalid");
        };
        if !type_name(kind) || !resource_id(id) {
            return Err("FHIR context resource reference is invalid");
        }
        let role = present("role")
            .and_then(Value::as_str)
            .filter(|r| !r.is_empty());
        if ["Patient", "Encounter"].contains(&kind) && role.is_none() {
            return Err("Patient and Encounter references are not permitted in fhirContext");
        }
    }
    if let Some(canonical) = canonical {
        let url = canonical
            .as_str()
            .map(|c| c.split('|').next().unwrap_or_default());
        if !url.is_some_and(php_valid_url) {
            return Err("FHIR context canonical is invalid");
        }
    }
    if let Some(identifier) = identifier
        && !matches!(identifier, Value::Array(a) if !a.is_empty())
        && !matches!(identifier, Value::Object(o) if !o.is_empty())
    {
        return Err("FHIR context identifier is invalid");
    }
    if let Some(kind) = item.get("type")
        && !kind.as_str().is_some_and(type_name)
    {
        return Err("FHIR context type is invalid");
    }
    if let Some(role) = item.get("role")
        && !role
            .as_str()
            .is_some_and(|r| !r.is_empty() && php_valid_url(r))
    {
        return Err("FHIR context role must be a non-empty absolute URI");
    }
    Ok(())
}

/// Read a launch token's decrypted JSON (`AC4.168`).
///
/// # Errors
///
/// The reason it does not read.
pub fn read(json: &[u8]) -> Result<LaunchToken, &'static str> {
    let Ok(Value::Object(object)) = serde_json::from_slice::<Value>(json) else {
        return Err("serialized token context must be a JSON object");
    };
    let mut token = LaunchToken {
        patient: member(&object, "p").cloned(),
        encounter: member(&object, "e").cloned(),
        intent: member(&object, "i")
            .and_then(Value::as_str)
            .filter(|i| INTENTS.contains(i))
            .map(str::to_owned),
        appointment: member(&object, "apt").cloned(),
        ..LaunchToken::default()
    };
    match object.get("fc") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => token_items(&mut token, items.iter())?,
        Some(Value::Object(items)) => token_items(&mut token, items.values())?,
        Some(_) => return Err("FHIR launch context must be an array"),
    }
    match object.get("ctx") {
        None | Some(Value::Null) => {}
        Some(Value::String(text)) => token.app_context = Some(text.clone()),
        Some(_) => return Err("SMART app context must be a string"),
    }
    Ok(token)
}

fn token_items<'a>(
    token: &mut LaunchToken,
    items: impl Iterator<Item = &'a Value>,
) -> Result<(), &'static str> {
    for item in items {
        check_item(item)?;
        if !token.fhir_context.contains(item) {
            token.fhir_context.push(item.clone());
        }
    }
    Ok(())
}

/// The context of an EHR launch (`getEHRLaunchContext`); `patient_login`
/// is the signed-in patient's UUID when a patient signed in.
///
/// # Errors
///
/// The reason, for `invalid_launch_context`.
pub fn ehr_context(
    token: &LaunchToken,
    style_url: &str,
    patient_login: Option<&str>,
) -> Result<Map<String, Value>, &'static str> {
    if let Some(patient) = patient_login {
        if token.patient.as_ref().and_then(Value::as_str) != Some(patient) {
            return Err("Launch context is not for the logged in patient");
        }
    } else if token.intent.as_deref() == Some(PORTAL_INTENT) {
        return Err("A patient portal launch must be used by its patient");
    }
    let mut context = Map::new();
    if let Some(patient) = &token.patient {
        context.insert("patient".into(), patient.clone());
        context.insert("need_patient_banner".into(), Value::Bool(false));
    }
    if let Some(encounter) = &token.encounter {
        context.insert("encounter".into(), encounter.clone());
    }
    if let Some(intent) = &token.intent {
        context.insert("intent".into(), Value::String(intent.clone()));
    }
    let mut fhir: Vec<Value> = Vec::new();
    if let Some(appointment) = &token.appointment {
        let id = match appointment {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        fhir.push(Value::String(format!("Appointment/{id}")));
    }
    fhir.extend(token.fhir_context.iter().cloned());
    if !fhir.is_empty() {
        context.insert("fhirContext".into(), Value::Array(fhir));
    }
    if let Some(app) = token.app_context.as_ref().filter(|a| !a.is_empty()) {
        context.insert("appContext".into(), Value::String(app.clone()));
    }
    context.insert(
        "smart_style_url".into(),
        Value::String(style_url.to_owned()),
    );
    Ok(context)
}

/// Which launch the scopes ask for: standalone (`launch/patient`) before
/// EHR (`launch`).
fn launch_kind(scopes: &[String]) -> Option<bool> {
    if scopes.iter().any(|s| s == "launch/patient") {
        Some(true)
    } else if scopes.iter().any(|s| s == "launch") {
        Some(false)
    } else {
        None
    }
}

/// The context of new tokens (`getContextForScopes`): for
/// `launch/patient`, the selected patient; for `launch`, the launch
/// token's, read by `ehr` (which is called only then).
///
/// # Errors
///
/// The reason, for `invalid_launch_context`.
pub fn context_for_scopes(
    scopes: &[String],
    selected_patient: Option<&str>,
    style_url: &str,
    ehr: impl FnOnce() -> Result<Map<String, Value>, &'static str>,
) -> Result<Map<String, Value>, &'static str> {
    match launch_kind(scopes) {
        Some(true) => {
            let mut context = Map::new();
            if let Some(patient) = selected_patient.filter(|p| !p.is_empty()) {
                context.insert("patient".into(), Value::String(patient.to_owned()));
                context.insert("need_patient_banner".into(), Value::Bool(true));
                context.insert(
                    "smart_style_url".into(),
                    Value::String(style_url.to_owned()),
                );
            }
            Ok(context)
        }
        Some(false) => ehr(),
        None => Ok(Map::new()),
    }
}

/// The context of refreshed tokens (`getContextForScopesWithExistingContext`).
#[must_use]
pub fn refreshed_context(
    existing: &Map<String, Value>,
    scopes: &[String],
    style_url: &str,
) -> Map<String, Value> {
    let mut context = Map::new();
    let mut keep = vec!["patient"];
    if let Some(standalone) = launch_kind(scopes) {
        context.insert("need_patient_banner".into(), Value::Bool(standalone));
        context.insert(
            "smart_style_url".into(),
            Value::String(style_url.to_owned()),
        );
        if !standalone {
            keep.extend(["encounter", "intent", "fhirContext", "appContext"]);
        }
    }
    for key in keep {
        if let Some(value) = existing.get(key).filter(|v| !v.is_null()) {
            context.insert(key.to_owned(), value.clone());
        }
    }
    context
}

/// A context as stored: a JSON object, or `[]` when empty (PHP's
/// `json_encode` of an empty array).
#[must_use]
pub fn stored(context: &Map<String, Value>) -> String {
    if context.is_empty() {
        "[]".to_owned()
    } else {
        Value::Object(context.clone()).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const STYLE: &str = "https://emr.example/oauth2/default/smart/smart-style";

    #[test]
    fn tokens_read_as_openemr_reads_them() {
        let token = read(br#"{"p":"pat","e":"enc","i":"main.tab","apt":"a1","fc":[{"reference":"Observation/o1"},{"reference":"Observation/o1"}],"ctx":"x"}"#)
            .expect("token");
        assert_eq!(token.fhir_context.len(), 1, "repeated items are kept once");
        let context = ehr_context(&token, STYLE, None).expect("context");
        assert_eq!(
            Value::Object(context),
            json!({"patient": "pat", "need_patient_banner": false, "encounter": "enc", "intent": "main.tab",
                   "fhirContext": ["Appointment/a1", {"reference": "Observation/o1"}], "appContext": "x", "smart_style_url": STYLE})
        );
        let odd = read(br#"{"p":"0","i":"elsewhere"}"#).expect("token");
        assert_eq!(
            (odd.patient, odd.intent),
            (None, None),
            "empty and unknown members are dropped"
        );
        assert!(read(b"[1]").is_err());
        assert!(read(br#"{"fc":"x"}"#).is_err());
        assert!(read(br#"{"ctx":3}"#).is_err());
        assert!(
            read(br#"{"fc":[{"reference":"Patient/p1"}]}"#).is_err(),
            "a patient reference needs a role"
        );
        assert!(
            read(br#"{"fc":[{"reference":"Patient/p1","role":"https://role.example/r"}]}"#).is_ok()
        );
        assert!(
            read(br#"{"fc":[{"canonical":"urn:x"}]}"#).is_err(),
            "PHP wants a host"
        );
        assert!(read(br#"{"fc":[{"identifier":[]}]}"#).is_err());
        assert!(read(br#"{"fc":[{"type":"Observation"}]}"#).is_err());
    }

    #[test]
    fn launches_match_the_signed_in_user() {
        let portal = read(br#"{"p":"pat","i":"patient.portal"}"#).expect("token");
        assert_eq!(
            ehr_context(&portal, STYLE, None),
            Err("A patient portal launch must be used by its patient")
        );
        assert!(ehr_context(&portal, STYLE, Some("pat")).is_ok());
        assert_eq!(
            ehr_context(&portal, STYLE, Some("other")),
            Err("Launch context is not for the logged in patient")
        );
    }

    #[test]
    fn scopes_choose_the_context() {
        let scopes = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let ehr = || Ok(Map::from_iter([("intent".to_owned(), json!("main.tab"))]));
        assert!(
            context_for_scopes(&scopes(&["openid"]), Some("p"), STYLE, ehr)
                .expect("none")
                .is_empty()
        );
        let standalone = context_for_scopes(
            &scopes(&["launch/patient", "launch"]),
            Some("p"),
            STYLE,
            ehr,
        )
        .expect("standalone");
        assert_eq!(
            Value::Object(standalone),
            json!({"patient": "p", "need_patient_banner": true, "smart_style_url": STYLE})
        );
        assert!(
            context_for_scopes(&scopes(&["launch/patient"]), None, STYLE, ehr)
                .expect("none")
                .is_empty()
        );
        assert_eq!(
            context_for_scopes(&scopes(&["launch"]), None, STYLE, ehr).expect("ehr")["intent"],
            "main.tab"
        );

        let existing = Map::from_iter([
            ("patient".to_owned(), json!("p")),
            ("intent".to_owned(), json!("main.tab")),
        ]);
        assert_eq!(
            Value::Object(refreshed_context(&existing, &scopes(&["openid"]), STYLE)),
            json!({"patient": "p"})
        );
        assert_eq!(
            Value::Object(refreshed_context(&existing, &scopes(&["launch"]), STYLE)),
            json!({"patient": "p", "intent": "main.tab", "need_patient_banner": false, "smart_style_url": STYLE})
        );
        assert_eq!(stored(&Map::new()), "[]");
    }

    #[test]
    fn urls_follow_php() {
        assert!(php_valid_url("https://role.example/r"));
        assert!(php_valid_url("mailto:a@b.example"));
        assert!(!php_valid_url("urn:x"));
        assert!(!php_valid_url("https:///x"));
        assert!(!php_valid_url("https://a b"));
    }
}

/// Properties over random input (the `tasks.md` "Fuzzing" item): a launch
/// token and its context come from the EHR side, decrypted.
#[cfg(test)]
mod properties {
    use super::{php_valid_url, read};
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn any_launch_json_is_read_without_a_panic(json in ".{0,64}|\\{(\"(p|e|i|apt|fc|ctx)\":(null|\"[a-z]{0,6}\"|\\[\\{\"type\":\"[A-Za-z]{0,6}\",\"reference\":\"[A-Za-z/0-9]{0,8}\"\\}\\]|\\{\\}|1),?){0,4}\\}") {
            let _ = read(json.as_bytes());
        }

        #[test]
        fn a_valid_url_has_a_scheme_and_no_space(text in ".{0,40}|[a-z]{1,6}://[a-z0-9.@:]{0,12}/?.{0,8}") {
            if php_valid_url(&text) {
                prop_assert!(text.contains(':'));
                prop_assert!(!text.contains(' '));
            }
        }
    }
}
