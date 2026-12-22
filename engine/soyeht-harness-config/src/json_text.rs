//! Strict JSON as text: where each value is, and how a new one is written in the file's style.

use std::collections::HashSet;
use std::fmt;
use std::ops::Range;

use serde::de::{Deserialize, Deserializer, Error as _, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use serde_json::value::RawValue;

use crate::text::{indent_of, line_ending};
use crate::{Reason, Refusal};

/// An element of an array, or a member of an object.
pub(crate) struct Child {
    pub key: Option<String>,
    /// Where the member starts (its key), or the element.
    pub start: usize,
    pub value: Range<usize>,
}

/// Refuses a text that is not strict JSON or has a key twice in one object.
pub(crate) fn check(text: &str) -> Result<(), Refusal> {
    serde_json::from_str::<Unique>(text)
        .map(|_| ())
        .map_err(|error| {
            // The only data error is the one `Unique` raises.
            let reason = if error.is_data() {
                Reason::DuplicateKey
            } else {
                Reason::DoesNotParse
            };
            Refusal::new(error.line().max(1), reason)
        })
}

/// The range of the document's value, without the white space around it.
pub(crate) fn root(text: &str) -> Range<usize> {
    let space = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n');
    let start = text.len() - text.trim_start_matches(space).len();
    start..text.trim_end_matches(space).len().max(start)
}

/// The elements or members of the array or object at `node`; none for any other value.
pub(crate) fn children(text: &str, node: &Range<usize>) -> Vec<Child> {
    let slice = &text[node.clone()];
    let values: Vec<(Option<String>, &RawValue)> = match slice.as_bytes().first() {
        Some(b'[') => serde_json::from_str::<Vec<&RawValue>>(slice)
            .map(|elements| elements.into_iter().map(|one| (None, one)).collect())
            .unwrap_or_default(),
        Some(b'{') => serde_json::from_str::<Members>(slice)
            .map(|members| {
                let keyed = members.0.into_iter();
                keyed.map(|(key, value)| (Some(key), value)).collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let mut previous = node.start + 1;
    values
        .into_iter()
        .map(|(key, raw)| {
            let at = raw.get().as_ptr() as usize - text.as_ptr() as usize;
            let value = at..at + raw.get().len();
            let gap = &text[previous..];
            let start =
                previous + gap.len() - gap.trim_start_matches([' ', '\t', '\r', '\n', ',']).len();
            previous = value.end;
            Child { key, start, value }
        })
        .collect()
}

/// The value of member `key` of the object at `node`.
pub(crate) fn member(text: &str, node: &Range<usize>, key: &str) -> Option<Range<usize>> {
    children(text, node)
        .into_iter()
        .find(|child| child.key.as_deref() == Some(key))
        .map(|child| child.value)
}

pub(crate) fn value_of(text: &str) -> Value {
    // The callers pass slices of a text `check` accepted.
    serde_json::from_str(text).unwrap_or(Value::Null)
}

/// How the file is written.
pub(crate) struct Style {
    line_ending: &'static str,
    unit: String,
    /// The whole file is on one line and holds something.
    compact: bool,
}

impl Style {
    pub(crate) fn of(text: &str) -> Self {
        let unit = text
            .lines()
            .filter_map(|line| {
                let rest = line.trim_start_matches([' ', '\t']);
                let indent = &line[..line.len() - rest.len()];
                (!indent.is_empty() && !rest.is_empty()).then_some(indent)
            })
            .min_by_key(|indent| indent.len())
            .unwrap_or("  ")
            .to_owned();
        Self {
            line_ending: line_ending(text),
            unit,
            compact: !text.contains('\n') && !children(text, &root(text)).is_empty(),
        }
    }

    /// The splice that appends `key: value` (or the element `value`) to the container at `node`:
    /// the range it replaces and the new text. `value` is valid JSON text, whose order is kept.
    pub(crate) fn append(
        &self,
        text: &str,
        node: &Range<usize>,
        key: Option<&str>,
        value: &str,
    ) -> (Range<usize>, String) {
        let existing = children(text, node);
        let outer = indent_of(text, node.start);
        let Some(last) = existing.last() else {
            let interior = node.start + 1..node.end - 1;
            if self.compact {
                return (interior, self.item(key, value, None));
            }
            let inner = format!("{outer}{}", self.unit);
            let item = self.item(key, value, Some(&inner));
            let end = self.line_ending;
            return (interior, format!("{end}{inner}{item}{end}{outer}"));
        };
        let at = last.value.end..last.value.end;
        let own_line = text[node.start..last.start].contains('\n');
        if self.compact {
            (at, format!(",{}", self.item(key, value, None)))
        } else if own_line {
            let inner = indent_of(text, last.start);
            let item = self.item(key, value, Some(inner));
            (at, format!(",{}{inner}{item}", self.line_ending))
        } else {
            (at, format!(", {}", self.item(key, value, None)))
        }
    }

    fn item(&self, key: Option<&str>, value: &str, indent: Option<&str>) -> String {
        let value = self.render(value, indent);
        match key {
            Some(key) => {
                let colon = if self.compact { ":" } else { ": " };
                format!("{}{colon}{value}", Value::from(key))
            }
            None => value,
        }
    }

    /// `value` on lines below `indent`, or on one line when there is none.
    fn render(&self, value: &str, indent: Option<&str>) -> String {
        let node = root(value);
        let (open, close) = match value.as_bytes().get(node.start) {
            Some(b'{') => ('{', '}'),
            Some(b'[') => ('[', ']'),
            _ => return value[node].to_owned(),
        };
        let inner = indent.map(|indent| format!("{indent}{}", self.unit));
        let items: Vec<String> = children(value, &node)
            .into_iter()
            .map(|child| {
                let item = self.item(child.key.as_deref(), &value[child.value], inner.as_deref());
                match &inner {
                    Some(inner) => format!("{}{inner}{item}", self.line_ending),
                    None => item,
                }
            })
            .collect();
        match indent {
            Some(indent) if !items.is_empty() => {
                let end = self.line_ending;
                format!("{open}{}{end}{indent}{close}", items.join(","))
            }
            _ => {
                let comma = if self.compact { "," } else { ", " };
                format!("{open}{}{close}", items.join(comma))
            }
        }
    }
}

struct Members<'a>(Vec<(String, &'a RawValue)>);

impl<'de: 'a, 'a> Deserialize<'de> for Members<'a> {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        struct Collect;
        impl<'de> Visitor<'de> for Collect {
            type Value = Members<'de>;
            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut members = Vec::new();
                while let Some(member) = map.next_entry::<String, &'de RawValue>()? {
                    members.push(member);
                }
                Ok(Members(members))
            }
        }
        source.deserialize_map(Collect)
    }
}

/// Any JSON value in which no object names a key twice.
struct Unique;

impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        source.deserialize_any(Unique)
    }
}

impl<'de> Visitor<'de> for Unique {
    type Value = Unique;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("a JSON value")
    }

    fn visit_bool<E>(self, _: bool) -> Result<Self, E> {
        Ok(Unique)
    }
    fn visit_i64<E>(self, _: i64) -> Result<Self, E> {
        Ok(Unique)
    }
    fn visit_u64<E>(self, _: u64) -> Result<Self, E> {
        Ok(Unique)
    }
    fn visit_f64<E>(self, _: f64) -> Result<Self, E> {
        Ok(Unique)
    }
    fn visit_str<E>(self, _: &str) -> Result<Self, E> {
        Ok(Unique)
    }
    fn visit_unit<E>(self) -> Result<Self, E> {
        Ok(Unique)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self, A::Error> {
        while seq.next_element::<Unique>()?.is_some() {}
        Ok(Unique)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self, A::Error> {
        let mut keys = HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !keys.insert(key) {
                return Err(A::Error::custom("duplicate key"));
            }
            map.next_value::<Unique>()?;
        }
        Ok(Unique)
    }
}
