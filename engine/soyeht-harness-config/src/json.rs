//! The JSON format: elements of the event arrays under `hooks`.

use std::ops::Range;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::json_text::{Child, Style, check, children, member, root, value_of};
use crate::text::{Buffer, Source, line_ending, line_of};
use crate::{
    Hook, Insertion, Kept, Prior, Reason, Record, Refusal, Removal, Signature, State,
    Written as AnyWritten, signature,
};

const HOOKS: &str = "hooks";

/// What a JSON insertion wrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Written {
    /// The containers that were not there, as key paths, outermost first.
    created: Vec<Vec<String>>,
    /// The white space inside each container that was there and empty.
    interiors: Vec<(Vec<String>, String)>,
    /// Each element's event and its text as written.
    elements: Vec<(String, String)>,
}

impl Written {
    fn interior(&self, path: &[&str]) -> &str {
        self.interiors
            .iter()
            .find(|(at, _)| at.iter().map(String::as_str).eq(path.iter().copied()))
            .map_or("", |(_, interior)| interior)
    }
}

/// Parses a file whose root is an object and whose `hooks`, when there, is an object too.
fn open(file: &[u8]) -> Result<Source<'_>, Refusal> {
    let source = Source::read(file)?;
    check(source.text)?;
    let top = root(source.text);
    if source.text.as_bytes().get(top.start) != Some(&b'{') {
        return Err(Refusal::new(
            line_of(source.text, top.start),
            Reason::RootNotObject,
        ));
    }
    if let Some(hooks) = member(source.text, &top, HOOKS)
        && source.text.as_bytes()[hooks.start] != b'{'
    {
        return Err(Refusal::new(
            line_of(source.text, hooks.start),
            Reason::HooksShape,
        ));
    }
    Ok(source)
}

/// The range of the container at a key path from the root.
fn locate(text: &str, path: &[&str]) -> Option<Range<usize>> {
    path.iter()
        .try_fold(root(text), |node, key| member(text, &node, key))
}

/// The events under `hooks` that are arrays, with their elements.
fn events(text: &str) -> Vec<(String, Vec<Child>)> {
    let Some(hooks) = locate(text, &[HOOKS]) else {
        return Vec::new();
    };
    children(text, &hooks)
        .into_iter()
        .filter(|event| text.as_bytes()[event.value.start] == b'[')
        .map(|event| {
            let elements = children(text, &event.value);
            (event.key.unwrap_or_default(), elements)
        })
        .collect()
}

pub(crate) fn insert(
    file: Option<&[u8]>,
    hooks: &[Hook],
    ours: &[Signature],
) -> Result<Insertion, Refusal> {
    let (given, prior) = Source::adding(file)?;
    let blank = prior != Prior::Content;
    let mut buffer = if blank {
        let end = line_ending(given.text);
        Buffer::new_file(format!("{{}}{end}"))
    } else {
        open(file.unwrap_or_default())?;
        Buffer::kept(given.text)
    };
    let style = Style::of(&buffer.text);
    // A handler of ours under any event refuses: one left by an earlier version is removed first.
    for (_, elements) in events(&buffer.text) {
        if let Some(found) = elements
            .iter()
            .find(|one| signature::group(&value_of(&buffer.text[one.value.clone()]), ours))
        {
            let line = line_of(&buffer.text, found.start);
            return Err(Refusal::new(line, Reason::AlreadyPresent));
        }
    }
    let mut written = Written {
        created: Vec::new(),
        interiors: Vec::new(),
        elements: Vec::new(),
    };
    for hook in hooks {
        if check(&hook.value).is_err() || !value_of(&hook.value).is_object() {
            return Err(Refusal::new(1, Reason::BadEntry));
        }
        let path = [HOOKS, hook.event.as_str()];
        for depth in 0..path.len() {
            if locate(&buffer.text, &path[..=depth]).is_none() {
                let empty = if depth == 0 { "{}" } else { "[]" };
                append(
                    &mut buffer,
                    &style,
                    &mut written,
                    &path[..depth],
                    Some(path[depth]),
                    empty,
                );
                written.created.push(owned(&path[..=depth]));
            }
        }
        let array =
            locate(&buffer.text, &path).filter(|at| buffer.text.as_bytes()[at.start] == b'[');
        let Some(array) = array else {
            let at = locate(&buffer.text, &path).map_or(0, |at| at.start);
            return Err(Refusal::new(line_of(&buffer.text, at), Reason::HooksShape));
        };
        append(&mut buffer, &style, &mut written, &path, None, &hook.value);
        let element = children(&buffer.text, &locate(&buffer.text, &path).unwrap_or(array))
            .pop()
            .map_or_else(String::new, |one| buffer.text[one.value].to_owned());
        written.elements.push((hook.event.clone(), element));
    }
    Ok(Insertion {
        bytes: given.bytes(&buffer.text),
        added: buffer.added_ranges(),
        record: Record {
            prior,
            ours: ours.to_vec(),
            written: AnyWritten::Json(written),
        },
    })
}

fn owned(path: &[&str]) -> Vec<String> {
    path.iter().map(|key| (*key).to_owned()).collect()
}

/// Appends to the container at `path`, which is there.
fn append(
    buffer: &mut Buffer,
    style: &Style,
    written: &mut Written,
    path: &[&str],
    key: Option<&str>,
    value: &str,
) {
    let Some(node) = locate(&buffer.text, path) else {
        return;
    };
    let new_here = written
        .created
        .iter()
        .any(|one| one.iter().map(String::as_str).eq(path.iter().copied()));
    if !new_here && children(&buffer.text, &node).is_empty() {
        let interior = buffer.text[node.start + 1..node.end - 1].to_owned();
        written.interiors.push((owned(path), interior));
    }
    let (range, new) = style.append(&buffer.text, &node, key, value);
    buffer.replace(range, &new);
}

/// Takes child `index` out of the container at `node` with the comma that joins it. A container
/// left empty gets `interior` back.
fn cut(text: &mut String, node: &Range<usize>, index: usize, interior: &str) {
    let all = children(text, node);
    let range = match (index, all.len()) {
        (_, 1) => node.start + 1..node.end - 1,
        (0, _) => all[0].start..all[1].start,
        _ => all[index - 1].value.end..all[index].value.end,
    };
    let new = if all.len() == 1 { interior } else { "" };
    text.replace_range(range, new);
}

/// Removes the member at `path` when its value is an empty container.
fn prune(text: &mut String, path: &[&str], interior: &str) {
    let Some((key, parents)) = path.split_last() else {
        return;
    };
    let Some(parent) = locate(text, parents) else {
        return;
    };
    let members = children(text, &parent);
    if let Some(index) = members
        .iter()
        .position(|one| one.key.as_deref() == Some(*key))
        && matches!(text.as_bytes()[members[index].value.start], b'{' | b'[')
        && children(text, &members[index].value).is_empty()
    {
        cut(text, &parent, index, interior);
    }
}

/// Where a recorded element is now.
enum Found {
    Same(Range<usize>, usize),
    Edited(usize),
    Gone,
}

fn find(text: &str, event: &str, element: &str, ours: &[Signature]) -> Found {
    let array = locate(text, &[HOOKS, event]).filter(|at| text.as_bytes()[at.start] == b'[');
    let Some(array) = array else {
        return Found::Gone;
    };
    let wanted = value_of(element);
    let elements: Vec<(usize, Value)> = children(text, &array)
        .iter()
        .map(|one| (one.start, value_of(&text[one.value.clone()])))
        .collect();
    if let Some(index) = elements.iter().rposition(|(_, value)| *value == wanted) {
        Found::Same(array, index)
    } else if let Some((start, _)) = elements
        .iter()
        .find(|(_, value)| signature::group(value, ours))
    {
        Found::Edited(*start)
    } else {
        Found::Gone
    }
}

pub(crate) fn remove(file: &[u8], record: &Record, written: &Written) -> Result<Removal, Refusal> {
    let source = open(file)?;
    let mut text = source.text.to_owned();
    let mut kept = Vec::new();
    for (event, element) in written.elements.iter().rev() {
        match find(&text, event, element, &record.ours) {
            Found::Same(array, index) => {
                let interior = written.interior(&[HOOKS, event]);
                cut(&mut text, &array, index, interior);
            }
            Found::Edited(_) => {
                // The line is that of the file as given, not as it is with others already cut.
                let line = match find(source.text, event, element, &record.ours) {
                    Found::Edited(start) => line_of(source.text, start),
                    _ => 1,
                };
                kept.push(Kept {
                    at: format!("{HOOKS}.{event}"),
                    line,
                });
            }
            Found::Gone => {}
        }
    }
    for path in written.created.iter().rev() {
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        let parent = &path[..path.len().saturating_sub(1)];
        prune(&mut text, &path, written.interior(parent));
    }
    let empty = children(&text, &root(&text)).is_empty();
    Ok(source.removal(&record.prior, &text, empty, kept))
}

/// Cuts the first handler of `ours` under `hooks`, and the containers that this empties.
fn cut_one(text: &mut String, ours: &[Signature]) -> bool {
    for (event, elements) in events(text) {
        for (index, element) in elements.iter().enumerate() {
            let value = value_of(&text[element.value.clone()]);
            if !signature::group(&value, ours) {
                continue;
            }
            let inner = member(text, &element.value, HOOKS);
            let handlers = value.get(HOOKS).and_then(Value::as_array);
            let shared = !signature::handler(&value, ours)
                && handlers.is_some_and(|all| !all.iter().all(|one| signature::handler(one, ours)));
            if let (true, Some(inner), Some(handlers)) = (shared, inner, handlers) {
                // The person's handlers share this element: take only ours.
                if let Some(at) = handlers
                    .iter()
                    .position(|one| signature::handler(one, ours))
                {
                    cut(text, &inner, at, "");
                    return true;
                }
            }
            if let Some(array) = locate(text, &[HOOKS, &event]) {
                cut(text, &array, index, "");
                prune(text, &[HOOKS, &event], "");
                prune(text, &[HOOKS], "");
                return true;
            }
        }
    }
    false
}

pub(crate) fn remove_matching(file: &[u8], ours: &[Signature]) -> Result<Removal, Refusal> {
    let source = open(file)?;
    let mut text = source.text.to_owned();
    while cut_one(&mut text, ours) {}
    Ok(source.removal(&Prior::Content, &text, false, Vec::new()))
}

pub(crate) fn state(file: &[u8], record: &Record, written: &Written) -> Result<State, Refusal> {
    let source = open(file)?;
    let mut state = State::Intact;
    for (event, element) in &written.elements {
        match find(source.text, event, element, &record.ours) {
            Found::Same(..) => {}
            Found::Edited(_) => return Ok(State::Changed),
            Found::Gone => state = State::Missing,
        }
    }
    Ok(state)
}
