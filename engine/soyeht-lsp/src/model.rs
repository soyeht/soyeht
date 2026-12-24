use crate::{Error, Result};
use serde_json::Value;
use soyeht_protocol::{DiagnosticSeverity, FileSymbolKind, limits};

/// The longest `source` of a diagnostic, in characters: its `maxLength` in the contract.
const DIAGNOSTIC_SOURCE_CHARS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub uri: String,
    pub range: Range,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diagnostic {
    pub range: Range,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    pub name: String,
    pub kind: FileSymbolKind,
    pub range: Range,
    pub selection_range: Range,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range,
    pub text: String,
}

pub(crate) fn position(value: &Value) -> Result<Position> {
    Ok(Position {
        line: number(value, "line")?,
        character: number(value, "character")?,
    })
}

pub(crate) fn range(value: &Value) -> Result<Range> {
    Ok(Range {
        start: position(
            value
                .get("start")
                .ok_or(Error::InvalidPayload("range start"))?,
        )?,
        end: position(value.get("end").ok_or(Error::InvalidPayload("range end"))?)?,
    })
}

pub(crate) fn location(value: &Value) -> Result<Location> {
    Ok(Location {
        uri: text(value, "uri", 4096)?,
        range: range(
            value
                .get("range")
                .ok_or(Error::InvalidPayload("location range"))?,
        )?,
    })
}

pub(crate) fn diagnostic(value: &Value) -> Result<Diagnostic> {
    let severity = match value.get("severity").and_then(Value::as_u64).unwrap_or(3) {
        1 => DiagnosticSeverity::Error,
        2 => DiagnosticSeverity::Warning,
        3 => DiagnosticSeverity::Information,
        4 => DiagnosticSeverity::Hint,
        _ => return Err(Error::InvalidPayload("diagnostic severity")),
    };
    Ok(Diagnostic {
        range: range(
            value
                .get("range")
                .ok_or(Error::InvalidPayload("diagnostic range"))?,
        )?,
        severity,
        message: cut(
            string(value, "message")?.ok_or(Error::InvalidPayload("message"))?,
            limits::DIAGNOSTIC_MESSAGE_CHARS,
        ),
        source: cut(
            string(value, "source")?.unwrap_or_default(),
            DIAGNOSTIC_SOURCE_CHARS,
        ),
    })
}

pub(crate) fn symbol(value: &Value) -> Result<Symbol> {
    let kind = match value.get("kind").and_then(Value::as_u64) {
        Some(2) => FileSymbolKind::Module,
        Some(5) | Some(23) => FileSymbolKind::Type,
        Some(6) => FileSymbolKind::Method,
        Some(7) | Some(8) => FileSymbolKind::Property,
        Some(12) => FileSymbolKind::Function,
        Some(13) | Some(14) => FileSymbolKind::Variable,
        _ => return Err(Error::InvalidPayload("symbol kind")),
    };
    Ok(Symbol {
        name: text(value, "name", 512)?,
        kind,
        range: range(
            value
                .get("range")
                .ok_or(Error::InvalidPayload("symbol range"))?,
        )?,
        selection_range: range(
            value
                .get("selectionRange")
                .ok_or(Error::InvalidPayload("symbol selection range"))?,
        )?,
    })
}

pub(crate) fn edit(value: &Value) -> Result<TextEdit> {
    Ok(TextEdit {
        range: range(
            value
                .get("range")
                .ok_or(Error::InvalidPayload("edit range"))?,
        )?,
        text: text(value, "newText", 262_144)?,
    })
}

fn number(value: &Value, key: &'static str) -> Result<u32> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or(Error::InvalidPayload(key))
}

fn text(value: &Value, key: &'static str, max: usize) -> Result<String> {
    string(value, key)?
        .filter(|value| value.len() <= max)
        .map(str::to_owned)
        .ok_or(Error::InvalidPayload(key))
}

fn string<'a>(value: &'a Value, key: &'static str) -> Result<Option<&'a str>> {
    value
        .get(key)
        .map(|value| value.as_str().ok_or(Error::InvalidPayload(key)))
        .transpose()
}

/// `text` with at most `limit` characters: a longer one keeps its start and ends in `…`.
fn cut(text: &str, limit: usize) -> String {
    if text.chars().nth(limit).is_none() {
        return text.to_owned();
    }
    let kept = text.chars().take(limit.saturating_sub(1));
    kept.chain(std::iter::once('…')).collect()
}
