use crate::{Error, Result};
use serde::Serialize;
use soyeht_protocol::limits;
use std::{fmt::Write, ops::Range};

pub const MAX_BYTES: usize = limits::HARNESS_CONTINUATION_BYTES;
pub const MESSAGE_COUNT: usize = limits::HARNESS_CONTINUATION_MESSAGES;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Delivered,
    Pending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Message<'a> {
    pub role: Role,
    pub state: State,
    pub text: &'a str,
}

#[derive(Debug, Clone, Copy)]
pub struct Fields<'a> {
    pub previous_harness: &'a str,
    pub new_harness: &'a str,
    pub task_title: Option<&'a str>,
    pub worktree_path: Option<&'a str>,
    pub branch: Option<&'a str>,
    pub transcript_path: Option<&'a str>,
    /// Normalized, complete user and assistant messages in chronological order.
    pub messages: &'a [Message<'a>],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    pub text: String,
    /// The indices into `Fields::messages` of the messages in the package: one range that ends
    /// before the first pending prompt left out of it, wherever it fell (outside the last
    /// messages, too long to be carried whole, or dropped for room). That prompt and every one
    /// after it stay queued. Empty when nothing comes before it.
    pub included: Range<usize>,
    /// How many of the included messages are cut: a message too long for the package keeps its
    /// start and its end around an elision marker. At most one is: the newest, or the delivered
    /// message just before the whole ones when the oldest were dropped.
    pub cut_messages: usize,
}

pub fn build(template: &str, fields: Fields<'_>) -> Result<String> {
    build_with_receipt(template, fields).map(|built| built.text)
}

pub fn build_with_receipt(template: &str, fields: Fields<'_>) -> Result<Built> {
    if fields.previous_harness.is_empty() || fields.new_harness.is_empty() {
        return Err(Error::ContinuationMetadata);
    }
    let body = template_body(template)?;
    validate_template(body)?;
    if fields.messages.is_empty() {
        return Err(Error::ContinuationMessages);
    }
    let empty = render(body, &fields, "[]")?;
    if empty.len() >= MAX_BYTES {
        return Err(Error::ContinuationMetadata);
    }
    // A pending prompt is a message the person still means to send: it is never cut, and the
    // queue keeps its order. When one is left out of the package (outside the last messages, too
    // long to fit whole, or dropped for room) the package ends before it, and it and every pending
    // prompt after it stay queued: the last messages are then taken again from what comes before.
    let mut end = fields.messages.len();
    loop {
        let window = end.saturating_sub(MESSAGE_COUNT);
        let candidates = &fields.messages[window..end];
        if candidates.is_empty() {
            return Ok(Built {
                text: empty,
                included: 0..0,
                cut_messages: 0,
            });
        }
        if let Some(pending) = first_pending(&fields.messages[..window]) {
            end = pending;
            continue;
        }
        let carried = first_pending_too_long(body, &fields, candidates)?;
        if carried < candidates.len() {
            end = window + carried;
            continue;
        }
        let mut built = fit_candidates(body, &fields, candidates)?;
        if let Some(pending) = first_pending(&candidates[..built.included.start]) {
            // The newest pending prompt goes first, so the package keeps the ones before it.
            let newest_pending = candidates.last().is_some_and(is_pending);
            end = if newest_pending {
                end - 1
            } else {
                window + pending
            };
            continue;
        }
        built.included = built.included.start + window..built.included.end + window;
        return Ok(built);
    }
}

fn is_pending(message: &Message<'_>) -> bool {
    message.state == State::Pending
}

/// The index of the first pending prompt of `messages`.
fn first_pending(messages: &[Message<'_>]) -> Option<usize> {
    messages.iter().position(is_pending)
}

/// How many of the leading `candidates` come before the first pending one that cannot be
/// carried whole even when it is alone in the package.
fn first_pending_too_long(
    body: &str,
    fields: &Fields<'_>,
    candidates: &[Message<'_>],
) -> Result<usize> {
    for (index, message) in candidates.iter().enumerate() {
        if message.state == State::Pending
            && render(body, fields, &serde_json::to_string(&[*message])?)?.len() > MAX_BYTES
        {
            return Ok(index);
        }
    }
    Ok(candidates.len())
}

/// The newest of `candidates` that fit, whole, except one cut message: the newest, when even it
/// alone does not fit whole, or else the delivered message just before the whole ones, which
/// keeps what room they leave. `included` counts from the first of `candidates`.
fn fit_candidates(body: &str, fields: &Fields<'_>, candidates: &[Message<'_>]) -> Result<Built> {
    if let Some(built) = fit_whole(body, fields, candidates)? {
        return cut_the_one_dropped(body, fields, candidates, built);
    }
    // The older messages stay while the newest keeps at least half of what it could keep alone,
    // so the question that came before a long reply is not lost for a few more bytes of it.
    let last = candidates.len() - 1;
    let (older, newest) = (&candidates[..last], candidates[last]);
    let alone = Cut::alone(newest).largest(body, fields)?;
    for start in 0..=older.len() {
        let cut = Cut {
            before: &older[start..],
            target: newest,
            after: &[],
        };
        let keep = cut.room(body, fields)?;
        if keep > 0 && keep >= alone / 2 {
            return cut.built(body, fields, keep, start);
        }
    }
    Cut::alone(newest).built(body, fields, alone, last)
}

/// `whole` with the delivered message that was dropped just before it brought back, cut to the
/// room `whole` leaves, so a long reply is not lost for a short prompt queued after it. It
/// comes back only when it keeps at least half of what it could keep alone (the rule of
/// `fit_candidates`); a pending prompt is never cut.
fn cut_the_one_dropped(
    body: &str,
    fields: &Fields<'_>,
    candidates: &[Message<'_>],
    whole: Built,
) -> Result<Built> {
    let Some(first) = whole.included.start.checked_sub(1) else {
        return Ok(whole);
    };
    let dropped = candidates[first];
    if dropped.state != State::Delivered {
        return Ok(whole);
    }
    let cut = Cut {
        before: &[],
        target: dropped,
        after: &candidates[whole.included.clone()],
    };
    let keep = cut.room(body, fields)?;
    if keep == 0 || keep < Cut::alone(dropped).largest(body, fields)? / 2 {
        return Ok(whole);
    }
    cut.built(body, fields, keep, first)
}

/// A package with one message, `target`, cut: the messages before it and after it stay whole.
#[derive(Clone, Copy)]
struct Cut<'a> {
    before: &'a [Message<'a>],
    target: Message<'a>,
    after: &'a [Message<'a>],
}

impl<'a> Cut<'a> {
    fn alone(target: Message<'a>) -> Self {
        Self {
            before: &[],
            target,
            after: &[],
        }
    }

    /// The package with `target` cut to `keep` bytes; `first` is the index of the first message
    /// of `before` (or of `target`) in the candidates.
    fn built(self, body: &str, fields: &Fields<'_>, keep: usize, first: usize) -> Result<Built> {
        Ok(Built {
            text: self.render(body, fields, keep)?,
            included: first..first + self.before.len() + 1 + self.after.len(),
            cut_messages: 1,
        })
    }

    fn render(self, body: &str, fields: &Fields<'_>, keep: usize) -> Result<String> {
        let cut = cut_message(self.target.text, keep);
        let mut messages = self.before.to_vec();
        messages.push(Message {
            text: &cut,
            ..self.target
        });
        messages.extend_from_slice(self.after);
        render(body, fields, &serde_json::to_string(&messages)?)
    }

    /// `largest`, with 0 where the neighbours leave no room for the marker: not an error when
    /// the caller can keep fewer of them.
    fn room(self, body: &str, fields: &Fields<'_>) -> Result<usize> {
        match self.largest(body, fields) {
            Err(Error::ContinuationMessages) => Ok(0),
            other => other,
        }
    }

    /// The most bytes of `target` that the package can keep: it holds the metadata, the marker
    /// and the escapes of whatever it keeps, so the answer is found by trying cuts. An error
    /// when not even the marker fits.
    fn largest(self, body: &str, fields: &Fields<'_>) -> Result<usize> {
        let fits = |keep: usize| -> Result<bool> {
            Ok(self.render(body, fields, keep)?.len() <= MAX_BYTES)
        };
        if !fits(0)? {
            return Err(Error::ContinuationMessages);
        }
        let (mut fitting, mut over) = (0, self.target.text.len().min(MAX_BYTES) + 1);
        while over - fitting > 1 {
            let middle = fitting + (over - fitting) / 2;
            if fits(middle)? {
                fitting = middle;
            } else {
                over = middle;
            }
        }
        Ok(fitting)
    }
}

/// The most recent messages that fit as they are, dropping the oldest until they do.
fn fit_whole(body: &str, fields: &Fields<'_>, candidates: &[Message<'_>]) -> Result<Option<Built>> {
    for drop in 0..candidates.len() {
        let messages = &candidates[drop..];
        let rendered = render(body, fields, &serde_json::to_string(messages)?)?;
        if rendered.len() <= MAX_BYTES {
            return Ok(Some(Built {
                text: rendered,
                included: drop..candidates.len(),
                cut_messages: 0,
            }));
        }
    }
    Ok(None)
}

/// `text` with its middle replaced by a marker that says how much is gone, keeping at most
/// `keep` bytes of it: the last three quarters (a reply ends with its conclusion) and the first
/// quarter (what it was about). Both cuts land on a character boundary.
fn cut_message(text: &str, keep: usize) -> String {
    if text.len() <= keep {
        return text.to_owned();
    }
    let head = text.floor_char_boundary(keep / 4);
    let tail = text.ceil_char_boundary(text.len() - (keep - keep / 4).min(text.len()));
    let tail = tail.max(head);
    format!(
        "{}\n[... {} bytes of this message are omitted ...]\n{}",
        &text[..head],
        tail - head,
        &text[tail..]
    )
}

fn template_body(template: &str) -> Result<&str> {
    template
        .split_once("\n---\n")
        .map(|(_, body)| body.trim_start_matches('\n'))
        .filter(|body| !body.is_empty())
        .ok_or(Error::ContinuationTemplate)
}

fn validate_template(mut body: &str) -> Result<()> {
    while let Some(start) = body.find("{{") {
        if body[..start].contains("}}") {
            return Err(Error::ContinuationTemplate);
        }
        let remainder = &body[start + 2..];
        let end = remainder.find("}}").ok_or(Error::ContinuationTemplate)?;
        if !is_field(&remainder[..end]) {
            return Err(Error::ContinuationTemplate);
        }
        body = &remainder[end + 2..];
    }
    if body.contains("}}") {
        return Err(Error::ContinuationTemplate);
    }
    Ok(())
}

fn is_field(name: &str) -> bool {
    matches!(
        name,
        "previous_harness"
            | "new_harness"
            | "task_title"
            | "worktree_path"
            | "branch"
            | "last_messages"
            | "transcript_path"
    )
}

fn render(body: &str, fields: &Fields<'_>, messages: &str) -> Result<String> {
    let mut output = String::with_capacity(body.len().saturating_add(messages.len()));
    for line in body.split_inclusive('\n') {
        if line_has_empty_field(line, fields) {
            continue;
        }
        render_line(&mut output, line, fields, messages)?;
    }
    if !body.ends_with('\n') && output.ends_with('\n') {
        output.pop();
    }
    Ok(output)
}

fn line_has_empty_field(line: &str, fields: &Fields<'_>) -> bool {
    [
        ("{{task_title}}", fields.task_title),
        ("{{worktree_path}}", fields.worktree_path),
        ("{{branch}}", fields.branch),
        ("{{transcript_path}}", fields.transcript_path),
    ]
    .into_iter()
    .any(|(placeholder, value)| line.contains(placeholder) && value.is_none_or(str::is_empty))
}

fn render_line(
    output: &mut String,
    mut line: &str,
    fields: &Fields<'_>,
    messages: &str,
) -> Result<()> {
    while let Some(start) = line.find("{{") {
        output.push_str(&line[..start]);
        let remainder = &line[start + 2..];
        let end = remainder.find("}}").ok_or(Error::ContinuationTemplate)?;
        let name = &remainder[..end];
        output.push_str(field(name, fields, messages)?);
        line = &remainder[end + 2..];
    }
    if line.contains("}}") {
        return Err(Error::ContinuationTemplate);
    }
    output
        .write_str(line)
        .map_err(|_| Error::ContinuationTemplate)
}

fn field<'a>(name: &str, fields: &'a Fields<'a>, messages: &'a str) -> Result<&'a str> {
    match name {
        "previous_harness" => Ok(fields.previous_harness),
        "new_harness" => Ok(fields.new_harness),
        "task_title" => fields.task_title.ok_or(Error::ContinuationTemplate),
        "worktree_path" => fields.worktree_path.ok_or(Error::ContinuationTemplate),
        "branch" => fields.branch.ok_or(Error::ContinuationTemplate),
        "last_messages" => Ok(messages),
        "transcript_path" => fields.transcript_path.ok_or(Error::ContinuationTemplate),
        _ => Err(Error::ContinuationTemplate),
    }
}

#[cfg(test)]
mod tests;
