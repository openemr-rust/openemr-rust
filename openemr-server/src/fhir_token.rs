//! The values of a FHIR token search parameter, matched with the codes of a
//! resource as it is sent (`spec/fhir` `FH7.349`): FHIR's
//! `code`, `system|code`, `system|` and `|code`.

use serde_json::Value;

/// One value of a token parameter.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Token {
    /// The system asked for, `""` for a code with none; `None` for any.
    system: Option<String>,
    /// The code, or `None` for any of the system's.
    code: Option<String>,
}

impl Token {
    fn holds(&self, system: Option<&str>, code: &str) -> bool {
        self.system
            .as_deref()
            .is_none_or(|asked| asked == system.unwrap_or_default())
            && self
                .code
                .as_deref()
                .is_none_or(|asked| asked.eq_ignore_ascii_case(code))
    }
}

/// The values of a token parameter; one that names neither a system nor a
/// code is passed over.
pub(crate) fn tokens(values: &[&str]) -> Vec<Token> {
    let some = |text: &str| (!text.is_empty()).then(|| text.to_owned());
    values
        .iter()
        .filter_map(|value| match value.split_once('|') {
            None => some(value).map(|code| (None, Some(code))),
            Some(("", "")) => None,
            Some((system, code)) => Some((Some(system.to_owned()), some(code))),
        })
        .map(|(system, code)| Token { system, code })
        .collect()
}

/// Whether `code` of `system`, or of none, is one of `tokens`.
pub(crate) fn is_one(system: Option<&str>, code: &str, tokens: &[Token]) -> bool {
    tokens.iter().any(|token| token.holds(system, code))
}

/// Whether a coding of `concept`, a `CodeableConcept`, is one of `tokens`.
pub(crate) fn coded(concept: &Value, tokens: &[Token]) -> bool {
    let codings = concept["coding"].as_array().into_iter().flatten();
    codings.into_iter().any(|coding| {
        coding["code"]
            .as_str()
            .is_some_and(|code| is_one(coding["system"].as_str(), code, tokens))
    })
}

#[cfg(test)]
mod tests {
    use super::{coded, tokens};
    use serde_json::json;

    #[test]
    fn a_token_is_a_code_a_system_or_both() {
        let sent = json!({ "coding": [
            { "system": "http://snomed.info/sct", "code": "44054006" },
            { "system": "http://hl7.org/fhir/sid/icd-10-cm", "code": "E11.9" },
        ], "text": "Synthetic" });
        for (asked, found) in [
            ("E11.9", true),
            ("e11.9", true),
            ("E11", false),
            ("http://hl7.org/fhir/sid/icd-10-cm|E11.9", true),
            ("http://snomed.info/sct|E11.9", false),
            ("http://snomed.info/sct|", true),
            ("http://loinc.org|", false),
            ("|E11.9", false),
            ("|", false),
            ("Synthetic", false),
        ] {
            assert_eq!(coded(&sent, &tokens(&[asked])), found, "{asked}");
        }
        assert!(coded(&sent, &tokens(&["x", "44054006"])), "either");
        let bare = json!({ "coding": [{ "code": "a" }] });
        assert!(coded(&bare, &tokens(&["|a"])));
        assert!(!coded(&json!({ "text": "a" }), &tokens(&["a"])));
    }
}
