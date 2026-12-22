//! Which handlers are Soyeht's. Both formats are read as JSON values for this.

use serde_json::Value;

use crate::Signature;

/// The keys that hold a handler's command line.
const COMMAND_KEYS: [&str; 3] = ["command", "commandWindows", "command_windows"];

/// Whether this handler or server table runs a program of `ours`.
pub(crate) fn handler(value: &Value, ours: &[Signature]) -> bool {
    ours.iter().any(|signature| {
        COMMAND_KEYS
            .iter()
            .filter_map(|key| value.get(key).and_then(Value::as_str))
            .any(|command| matches(value, command, signature))
    })
}

/// Whether this element of an event's array is, or holds, a handler of `ours`.
pub(crate) fn group(value: &Value, ours: &[Signature]) -> bool {
    handler(value, ours)
        || value
            .get("hooks")
            .and_then(Value::as_array)
            .is_some_and(|inner| inner.iter().any(|one| handler(one, ours)))
}

fn matches(value: &Value, command: &str, signature: &Signature) -> bool {
    let Some(marker) = &signature.marker else {
        return command == signature.program;
    };
    let in_arguments = command == signature.program
        && value
            .get("args")
            .and_then(Value::as_array)
            .is_some_and(|args| args.iter().any(|one| one.as_str() == Some(marker)));
    in_arguments || (has_word(command, &signature.program) && has_word(command, marker))
}

/// Whether a command line names `word` as a whole, not as a part of a longer path or name.
fn has_word(line: &str, word: &str) -> bool {
    let joins = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '\\');
    !word.is_empty()
        && line.match_indices(word).any(|(at, _)| {
            !line[..at].chars().next_back().is_some_and(joins)
                && !line[at + word.len()..].chars().next().is_some_and(joins)
        })
}
