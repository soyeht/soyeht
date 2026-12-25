use crate::{Error, Result};
use serde_json::Value;
use soyeht_protocol::FileSymbolKind;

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

pub(crate) fn string<'a>(value: &'a Value, key: &'static str) -> Result<Option<&'a str>> {
    value
        .get(key)
        .map(|value| value.as_str().ok_or(Error::InvalidPayload(key)))
        .transpose()
}

/// `text` with at most `limit` characters: a longer one keeps its start and ends in `…`.
pub(crate) fn cut(text: &str, limit: usize) -> String {
    if text.chars().nth(limit).is_none() {
        return text.to_owned();
    }
    let kept = text.chars().take(limit.saturating_sub(1));
    kept.chain(std::iter::once('…')).collect()
}
