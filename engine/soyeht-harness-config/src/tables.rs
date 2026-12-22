//! The TOML format: blocks of tables written at the end of the file.
//!
//! A table header starts a new scope, so a block at the end takes nothing from what is above it.
//! A removal is accepted only when what is left means the same as the file without our tables;
//! a key the person added under one of our headers fails that, and the entry stays.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use toml_edit::{Document, Item, Table};

use crate::text::{Source, line_ending, line_of, line_start};
use crate::{
    Insertion, Kept, Prior, Reason, Record, Refusal, Removal, Signature, State, Written, signature,
};

const HOOKS: &str = "hooks";
const SERVERS: &str = "mcp_servers";

/// One block as written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Block {
    /// The exact text added, with the line breaks that separate it.
    text: String,
    /// The block alone, to know what it defines.
    block: String,
}

/// A step of the way to a value: a key, or an element of an array of tables.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Key(String),
    At(usize),
}

type Path = Vec<Step>;

/// What a block defines.
enum Target {
    /// A table with a header of its own.
    Table(Path, Value),
    /// An element of the array of tables at the path.
    Element(Path, Value),
}

impl Target {
    fn path(&self) -> &Path {
        match self {
            Self::Table(path, _) | Self::Element(path, _) => path,
        }
    }
}

fn parse(text: &str) -> Result<Document<&str>, Refusal> {
    Document::parse(text).map_err(|error| {
        let line = line_of(text, error.span().map_or(0, |span| span.start));
        let reason = if error.message().contains("duplicate key") {
            Reason::DuplicateKey
        } else {
            Reason::DoesNotParse
        };
        Refusal::new(line, reason)
    })
}

fn open(file: &[u8]) -> Result<Source<'_>, Refusal> {
    let source = Source::read(file)?;
    parse(source.text)?;
    Ok(source)
}

fn item_value(item: &Item) -> Value {
    match item {
        Item::None => Value::Null,
        Item::Value(value) => plain(value),
        Item::Table(table) => table_value(table),
        Item::ArrayOfTables(tables) => Value::Array(tables.iter().map(table_value).collect()),
    }
}

fn table_value(table: &Table) -> Value {
    let members = table.iter();
    Value::Object(
        members
            .map(|(key, item)| (key.to_owned(), item_value(item)))
            .collect(),
    )
}

fn plain(value: &toml_edit::Value) -> Value {
    use toml_edit::Value as Toml;
    match value {
        Toml::String(text) => Value::from(text.value().as_str()),
        Toml::Integer(number) => Value::from(*number.value()),
        Toml::Boolean(flag) => Value::from(*flag.value()),
        // JSON has no infinity and no date: their text compares the same way.
        Toml::Float(number) => Value::from(number.value().to_string()),
        Toml::Datetime(date) => Value::from(date.value().to_string()),
        Toml::Array(array) => Value::Array(array.iter().map(plain).collect()),
        Toml::InlineTable(table) => Value::Object(
            table
                .iter()
                .map(|(key, value)| (key.to_owned(), plain(value)))
                .collect(),
        ),
    }
}

/// The value of a text `parse` accepted.
fn value_of(text: &str) -> Value {
    parse(text).map_or(Value::Null, |document| table_value(document.as_table()))
}

/// The tables with a header and the array elements that a block defines.
fn targets(table: &Table, path: &mut Path, out: &mut Vec<Target>) {
    for (key, item) in table.iter() {
        path.push(Step::Key(key.to_owned()));
        match item {
            Item::Table(inner) if inner.is_implicit() => targets(inner, path, out),
            Item::Table(inner) => out.push(Target::Table(path.clone(), table_value(inner))),
            Item::ArrayOfTables(tables) => {
                for one in tables.iter() {
                    out.push(Target::Element(path.clone(), table_value(one)));
                }
            }
            _ => {}
        }
        path.pop();
    }
}

/// A block's targets; `None` when it is not a block of tables that starts with a header.
fn block_targets(block: &str) -> Option<Vec<Target>> {
    let first = block
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'));
    if !first.is_some_and(|line| line.starts_with('[')) {
        return None;
    }
    let document = parse(block).ok()?;
    let mut out = Vec::new();
    targets(document.as_table(), &mut Vec::new(), &mut out);
    Some(out)
}

fn lookup<'a>(value: &'a Value, path: &[Step]) -> Option<&'a Value> {
    path.iter().try_fold(value, |value, step| match step {
        Step::Key(key) => value.get(key),
        Step::At(index) => value.get(index),
    })
}

/// Where a target is in `document`, as it was written.
fn locate(document: &Value, target: &Target) -> Option<Path> {
    match target {
        Target::Table(path, value) => (lookup(document, path) == Some(value)).then(|| path.clone()),
        Target::Element(path, value) => {
            let index = lookup(document, path)?
                .as_array()?
                .iter()
                .rposition(|one| one == value)?;
            Some([path.clone(), vec![Step::At(index)]].concat())
        }
    }
}

/// Whether something of ours stands where a target was written, though not as written.
fn edited(document: &Value, target: &Target, ours: &[Signature]) -> Option<Path> {
    match target {
        Target::Table(path, _) => lookup(document, path).map(|_| path.clone()),
        Target::Element(path, _) => {
            let index = lookup(document, path)?
                .as_array()?
                .iter()
                .position(|one| signature::group(one, ours))?;
            Some([path.clone(), vec![Step::At(index)]].concat())
        }
    }
}

/// The document without the values at `paths`, and without the containers that leaves empty.
fn without(document: &Value, paths: &[Path]) -> Value {
    let mut value = document.clone();
    let mut paths = paths.to_vec();
    // From the last, so that an element's removal does not move the ones still to be removed.
    paths.sort();
    for path in paths.iter().rev() {
        take(&mut value, path);
    }
    pruned(value)
}

fn take(value: &mut Value, path: &[Step]) {
    match (path, value) {
        ([Step::Key(key)], Value::Object(map)) => {
            map.remove(key);
        }
        ([Step::At(index)], Value::Array(all)) if *index < all.len() => {
            all.remove(*index);
        }
        ([Step::Key(key), rest @ ..], Value::Object(map)) => {
            if let Some(inner) = map.get_mut(key) {
                take(inner, rest);
            }
        }
        ([Step::At(index), rest @ ..], Value::Array(all)) => {
            if let Some(inner) = all.get_mut(*index) {
                take(inner, rest);
            }
        }
        _ => {}
    }
}

/// A header's table goes with its header, so an empty container says nothing about the file.
fn pruned(value: Value) -> Value {
    let empty = |value: &Value| match value {
        Value::Object(map) => map.is_empty(),
        Value::Array(all) => all.is_empty(),
        _ => false,
    };
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, value)| (key, pruned(value)))
                .filter(|(_, value)| !empty(value))
                .collect::<Map<_, _>>(),
        ),
        Value::Array(all) => Value::Array(all.into_iter().map(pruned).collect()),
        other => other,
    }
}

/// The line starts of every table header, by the path of its table.
fn headers(text: &str, table: &Table, path: &mut Path, out: &mut BTreeMap<usize, Path>) {
    for (key, item) in table.iter() {
        path.push(Step::Key(key.to_owned()));
        match item {
            Item::Table(inner) => header(text, inner, path, out),
            Item::ArrayOfTables(tables) => {
                for (index, one) in tables.iter().enumerate() {
                    path.push(Step::At(index));
                    header(text, one, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
        path.pop();
    }
}

fn header(text: &str, table: &Table, path: &mut Path, out: &mut BTreeMap<usize, Path>) {
    if let Some(span) = table.span()
        && !table.is_implicit()
        && !table.is_dotted()
    {
        out.insert(line_start(text, span.start), path.clone());
    }
    headers(text, table, path, out);
}

fn header_lines(text: &str) -> BTreeMap<usize, Path> {
    let mut out = BTreeMap::new();
    if let Ok(document) = parse(text) {
        headers(text, document.as_table(), &mut Vec::new(), &mut out);
    }
    out
}

/// The first line of the value at `path` in the file as given.
fn line_at(text: &str, path: &Path) -> usize {
    header_lines(text)
        .into_iter()
        .find(|(_, at)| at.starts_with(path))
        .map_or_else(
            || {
                let key = path.iter().find_map(|step| match step {
                    Step::Key(key) => Some(key.as_str()),
                    Step::At(_) => None,
                });
                let span = parse(text)
                    .ok()
                    .and_then(|document| document.as_table().get(key?).and_then(Item::span));
                line_of(text, span.map_or(0, |span| span.start))
            },
            |(start, _)| line_of(text, start),
        )
}

fn kept(text: &str, path: &Path) -> Kept {
    let keys: Vec<&str> = path
        .iter()
        .filter_map(|step| match step {
            Step::Key(key) => Some(key.as_str()),
            Step::At(_) => None,
        })
        .collect();
    Kept {
        at: keys.join("."),
        line: line_at(text, path),
    }
}

/// `text` without the headers at or under `paths` and their keys. The comments and blank lines
/// after a table stay; one blank line before it goes.
fn cut(text: &str, paths: &[Path]) -> String {
    let all: Vec<(usize, Path)> = header_lines(text).into_iter().collect();
    let mut out = text.to_owned();
    for (index, (start, at)) in all.iter().enumerate().rev() {
        if !paths.iter().any(|path| at.starts_with(path)) {
            continue;
        }
        let mut end = all.get(index + 1).map_or(text.len(), |(next, _)| *next);
        while end > *start {
            let last = line_start(text, end - 1);
            let line = text[last..end].trim();
            if !(line.is_empty() || line.starts_with('#')) {
                break;
            }
            end = last;
        }
        let before = &text[..*start];
        let blank = ["\r\n\r\n", "\n\n"]
            .iter()
            .find(|gap| before.ends_with(*gap))
            .map_or(0, |gap| gap.len() / 2);
        out.replace_range(start - blank..end, "");
    }
    out
}

/// The line of the first thing in the file that the block cannot be added to.
fn conflict(text: &str, there: &Table, adding: &Table) -> Option<Refusal> {
    for (key, item) in adding.iter() {
        let Some(found) = there.get(key) else {
            continue;
        };
        let at = |reason| {
            let span = found
                .span()
                .or_else(|| there.key(key).and_then(toml_edit::Key::span));
            Some(Refusal::new(
                line_of(text, span.map_or(0, |span| span.start)),
                reason,
            ))
        };
        match (item, found) {
            (Item::Table(inner), Item::Table(table)) if inner.is_implicit() => {
                if let Some(refusal) = conflict(text, table, inner) {
                    return Some(refusal);
                }
            }
            (Item::Table(_), Item::Table(_)) => return at(Reason::NameTaken),
            (Item::ArrayOfTables(_), Item::ArrayOfTables(_)) => {}
            _ => return at(Reason::HooksShape),
        }
    }
    None
}

/// Where the handlers and server tables of `ours` are.
fn matching(document: &Value, ours: &[Signature]) -> Vec<Path> {
    let key = |name: &str| Step::Key(name.to_owned());
    let mut out = Vec::new();
    if let Some(servers) = document.get(SERVERS).and_then(Value::as_object) {
        for (name, server) in servers {
            if signature::handler(server, ours) {
                out.push(vec![key(SERVERS), key(name)]);
            }
        }
    }
    let events = document.get(HOOKS).and_then(Value::as_object);
    for (event, elements) in events.into_iter().flatten() {
        let elements = elements.as_array().into_iter().flatten();
        for (index, element) in elements.enumerate() {
            let path = vec![key(HOOKS), key(event), Step::At(index)];
            let inner = element.get(HOOKS).and_then(Value::as_array);
            let mine: Vec<usize> = inner
                .into_iter()
                .flatten()
                .enumerate()
                .filter(|(_, one)| signature::handler(one, ours))
                .map(|(at, _)| at)
                .collect();
            let all = !mine.is_empty() && inner.is_some_and(|inner| inner.len() == mine.len());
            if signature::handler(element, ours) || all {
                out.push(path);
            } else {
                out.extend(
                    mine.into_iter()
                        .map(|at| [path.clone(), vec![key(HOOKS), Step::At(at)]].concat()),
                );
            }
        }
    }
    out
}

pub(crate) fn insert(
    file: Option<&[u8]>,
    blocks: &[String],
    ours: &[Signature],
) -> Result<Insertion, Refusal> {
    let (given, prior) = Source::adding(file)?;
    let document = parse(given.text)?;
    let before = table_value(document.as_table());
    if let Some(path) = matching(&before, ours).first() {
        let line = line_at(given.text, path);
        return Err(Refusal::new(line, Reason::AlreadyPresent));
    }
    let end = line_ending(given.text);
    let ends_open = prior == Prior::Content && !given.text.ends_with('\n');
    let mut text = given.text.to_owned();
    let mut added = Vec::new();
    let mut written = Vec::new();
    for block in blocks {
        let block = format!("{}\n", block.replace("\r\n", "\n").trim_end());
        let Some(defines) = block_targets(&block) else {
            return Err(Refusal::new(1, Reason::BadEntry));
        };
        let adding = parse(&block)?;
        if let Some(refusal) = conflict(given.text, document.as_table(), adding.as_table()) {
            return Err(refusal);
        }
        let now = value_of(&text);
        if defines.iter().any(|one| locate(&now, one).is_some()) {
            let line = defines.first().map_or(1, |one| line_at(&text, one.path()));
            return Err(Refusal::new(line, Reason::AlreadyPresent));
        }
        let separator = if text.trim().is_empty() {
            String::new()
        } else if !text.ends_with('\n') {
            format!("{end}{end}")
        } else if text.ends_with("\n\n") || text.ends_with("\n\r\n") {
            String::new()
        } else {
            end.to_owned()
        };
        let mut body = block.replace('\n', end);
        if ends_open {
            body.truncate(body.len() - end.len());
        }
        let new = format!("{separator}{body}");
        added.push(text.len()..text.len() + new.len());
        text.push_str(&new);
        written.push(Block { text: new, block });
    }
    // The last word on whether the blocks fit this file.
    if parse(&text).is_err() {
        return Err(Refusal::new(1, Reason::HooksShape));
    }
    Ok(Insertion {
        bytes: given.bytes(&text),
        added,
        record: Record {
            prior,
            ours: ours.to_vec(),
            written: Written::Toml(written),
        },
    })
}

/// `text` without the values at `paths`, by the exact recorded text when that works and else by
/// their headers. `None` when neither leaves the same meaning.
fn removed(text: &str, paths: &[Path], recorded: Option<&str>) -> Option<String> {
    let wanted = without(&value_of(text), paths);
    let exact = recorded.and_then(|recorded| {
        let at = text.rfind(recorded)?;
        let mut out = text.to_owned();
        out.replace_range(at..at + recorded.len(), "");
        Some(out)
    });
    exact
        .into_iter()
        .chain(std::iter::once_with(|| cut(text, paths)))
        .find(|candidate| {
            parse(candidate)
                .is_ok_and(|document| pruned(table_value(document.as_table())) == wanted)
        })
}

pub(crate) fn remove(file: &[u8], record: &Record, blocks: &[Block]) -> Result<Removal, Refusal> {
    let source = open(file)?;
    let mut text = source.text.to_owned();
    let mut left = Vec::new();
    for block in blocks.iter().rev() {
        for target in block_targets(&block.block).unwrap_or_default() {
            let now = value_of(&text);
            if let Some(path) = locate(&now, &target) {
                match removed(&text, std::slice::from_ref(&path), Some(&block.text)) {
                    Some(out) => text = out,
                    None => left.push(kept(source.text, &path)),
                }
            } else if let Some(path) = edited(&now, &target, &record.ours) {
                left.push(kept(source.text, &path));
            }
        }
    }
    let empty = text.trim().is_empty();
    Ok(source.removal(&record.prior, &text, empty, left))
}

pub(crate) fn remove_matching(file: &[u8], ours: &[Signature]) -> Result<Removal, Refusal> {
    let source = open(file)?;
    // From the last path, so that the ones still to do keep their places. One that cannot be cut
    // (written inline) is passed over and reported.
    let mut paths = matching(&value_of(source.text), ours);
    paths.sort();
    let mut text = source.text.to_owned();
    let mut left = Vec::new();
    for path in paths.iter().rev() {
        match removed(&text, std::slice::from_ref(path), None) {
            Some(out) => text = out,
            None => left.push(kept(source.text, path)),
        }
    }
    Ok(source.removal(&Prior::Content, &text, false, left))
}

pub(crate) fn state(file: &[u8], record: &Record, blocks: &[Block]) -> Result<State, Refusal> {
    let source = open(file)?;
    let document = value_of(source.text);
    let mut state = State::Intact;
    for block in blocks {
        for target in block_targets(&block.block).unwrap_or_default() {
            if locate(&document, &target).is_some() {
                continue;
            }
            if edited(&document, &target, &record.ours).is_some() {
                return Ok(State::Changed);
            }
            state = State::Missing;
        }
    }
    Ok(state)
}
