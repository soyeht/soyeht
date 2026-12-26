//! What a server finds in a document. It says all of it again each time, so what cannot be read is
//! left out alone, and what is too much is left out by its weight: errors stay before warnings, and
//! warnings before the rest.

use crate::model::{Range, cut, range};
use serde_json::Value;
use soyeht_protocol::{DiagnosticSeverity, limits};

/// The most diagnostics of one document that are kept.
const KEPT: usize = crate::client::RESULT_LIMIT;
/// The longest `source` of a diagnostic, in characters: its `maxLength` in the contract.
const SOURCE_CHARS: usize = 128;

#[derive(Debug, Clone, PartialEq)]
pub struct Diagnostic {
    pub range: Range,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub source: String,
}

/// What the server found in the document `uri`.
#[derive(Debug, Clone, PartialEq)]
pub struct Publication {
    pub uri: String,
    /// The document version the server computed these diagnostics for, when it named one.
    pub version: Option<i64>,
    /// The errors, then the warnings, then the rest, each in the order the server gave them.
    pub diagnostics: Vec<Diagnostic>,
    /// The diagnostics left out because there were too many.
    pub omitted: usize,
    /// The diagnostics left out because they could not be read.
    pub unreadable: usize,
}

/// `None` when it does not say which document it is about, or has no list.
pub(crate) fn publication(params: &Value) -> Option<Publication> {
    let uri = params.get("uri")?.as_str()?;
    let version = params.get("version").and_then(Value::as_i64);
    let values = params.get("diagnostics")?.as_array()?;
    let mut diagnostics: Vec<_> = values.iter().filter_map(diagnostic).collect();
    let unreadable = values.len() - diagnostics.len();
    diagnostics.sort_by_key(|diagnostic| match diagnostic.severity {
        DiagnosticSeverity::Error => 0,
        DiagnosticSeverity::Warning => 1,
        _ => 2,
    });
    let omitted = diagnostics.len().saturating_sub(KEPT);
    diagnostics.truncate(KEPT);
    Some(Publication {
        uri: uri.to_owned(),
        version,
        diagnostics,
        omitted,
        unreadable,
    })
}

fn diagnostic(value: &Value) -> Option<Diagnostic> {
    // One with no severity, or one nobody knows, is still a message about the text.
    let severity = match value.get("severity").and_then(Value::as_u64) {
        Some(1) => DiagnosticSeverity::Error,
        Some(2) => DiagnosticSeverity::Warning,
        Some(4) => DiagnosticSeverity::Hint,
        _ => DiagnosticSeverity::Information,
    };
    let Ok(range) = range(value.get("range")?) else {
        return None;
    };
    let message = value.get("message")?.as_str()?;
    if message.trim().is_empty() {
        return None;
    }
    // A source is a label: one that is no text is no reason to lose the message.
    let source = value.get("source").and_then(Value::as_str);
    Some(Diagnostic {
        range,
        severity,
        message: cut(message, limits::DIAGNOSTIC_MESSAGE_CHARS),
        source: cut(source.unwrap_or_default(), SOURCE_CHARS),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn published(diagnostics: Value) -> Publication {
        publication(&json!({"uri":"file:///workspace/main.rs","diagnostics":diagnostics})).unwrap()
    }

    fn messages(publication: &Publication) -> Vec<&str> {
        let diagnostics = publication.diagnostics.iter();
        diagnostics
            .map(|diagnostic| diagnostic.message.as_str())
            .collect()
    }

    fn saying(message: &str) -> Value {
        let place = json!({"line":1,"character":2});
        json!({"range":{"start":place,"end":place},"severity":1,"message":message,"source":"fake"})
    }

    #[test]
    fn a_message_over_the_limit_is_cut_and_the_others_are_kept() {
        let limit = limits::DIAGNOSTIC_MESSAGE_CHARS;
        let exact = "界".repeat(limit);
        let publication = published(json!([
            saying("first"),
            saying(&"é".repeat(limit + 1)),
            // Under the limit in characters and three times over it in bytes.
            saying(&exact),
            saying("last"),
        ]));
        let cut = format!("{}…", "é".repeat(limit - 1));
        assert_eq!(messages(&publication), ["first", &cut, &exact, "last"]);
        assert_eq!(cut.chars().count(), limit);
        assert_eq!(publication.omitted, 0);
    }

    #[test]
    fn a_long_source_is_cut_and_the_diagnostic_is_kept() {
        let mut value = saying("message");
        value["source"] = json!("é".repeat(129));
        let publication = published(json!([value]));
        assert_eq!(
            publication.diagnostics[0].source,
            format!("{}…", "é".repeat(127))
        );
    }

    #[test]
    fn too_many_diagnostics_lose_the_last_ones_and_say_how_many() {
        let all: Vec<_> = (0..KEPT + 3)
            .map(|index| saying(&index.to_string()))
            .collect();
        let publication = published(json!(all));
        assert_eq!(publication.diagnostics.len(), KEPT);
        let last = (KEPT - 1).to_string();
        assert_eq!(publication.diagnostics[KEPT - 1].message, last);
        assert_eq!(publication.omitted, 3);
    }

    #[test]
    fn errors_stay_and_then_warnings_when_there_is_too_much() {
        let of = |severity: u64, message: &str| {
            let mut value = saying(message);
            value["severity"] = json!(severity);
            value
        };
        let mut all: Vec<_> = (0..KEPT).map(|_| of(4, "hint")).collect();
        all.extend(["error 1", "error 2", "error 3"].map(|message| of(1, message)));
        all.insert(9, of(2, "warning"));
        let publication = published(json!(all));
        assert_eq!(
            messages(&publication)[..5],
            ["error 1", "error 2", "error 3", "warning", "hint"]
        );
        assert_eq!(
            (publication.diagnostics.len(), publication.omitted),
            (KEPT, 4)
        );
    }

    #[test]
    fn a_diagnostic_that_cannot_be_read_costs_only_itself() {
        let with = |name: &str, value: Value| {
            let mut diagnostic = saying("bad");
            diagnostic[name] = value;
            diagnostic
        };
        let bad = [
            with("range", Value::Null),
            with(
                "range",
                json!({"start":{"line":-1,"character":0},"end":{"line":0,"character":0}}),
            ),
            with("message", Value::Null),
            with("message", json!(" ")),
            json!("text"),
        ];
        let count = bad.len();
        let mut all = vec![saying("first")];
        all.extend(bad);
        all.push(saying("last"));
        let publication = published(json!(all));
        assert_eq!(messages(&publication), ["first", "last"]);
        assert_eq!((publication.unreadable, publication.omitted), (count, 0));
    }

    #[test]
    fn a_source_or_a_severity_that_says_nothing_does_not_cost_the_message() {
        for severity in [Value::Null, json!(5), json!("error")] {
            let mut value = saying("message");
            value["source"] = Value::Null;
            value["severity"] = severity;
            let publication = published(json!([value]));
            let [diagnostic] = &publication.diagnostics[..] else {
                panic!("{publication:?}");
            };
            let severity = DiagnosticSeverity::Information;
            assert_eq!((&diagnostic.severity, &*diagnostic.source), (&severity, ""));
        }
    }

    #[test]
    fn a_publication_keeps_its_version_when_present() {
        let with = publication(&json!({"uri":"file:///a","version":3,"diagnostics":[]})).unwrap();
        assert_eq!(with.version, Some(3));
        let without = publication(&json!({"uri":"file:///a","diagnostics":[]})).unwrap();
        assert_eq!(without.version, None);
    }

    #[test]
    fn a_publication_with_no_address_or_no_list_is_none() {
        for params in [
            json!({"diagnostics":[]}),
            json!({"uri":"file:///a","diagnostics":null}),
        ] {
            assert_eq!(publication(&params), None);
        }
    }
}
