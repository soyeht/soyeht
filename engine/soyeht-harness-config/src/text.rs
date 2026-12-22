//! The bytes of a file: its mark, its line endings, the splices made in it and how they are shown.

use std::ops::Range;

use crate::{Kept, Outcome, Prior, Reason, Refusal, Removal};

/// The UTF-8 byte-order mark. It is kept, and no parser sees it.
const MARK: &[u8] = b"\xEF\xBB\xBF";
/// Unchanged lines shown before and after an added run.
const CONTEXT: usize = 3;

pub(crate) fn without_mark(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(MARK).unwrap_or(bytes)
}

/// A file's text with its mark set aside.
pub(crate) struct Source<'a> {
    marked: bool,
    pub text: &'a str,
}

impl<'a> Source<'a> {
    /// The file that entries are added to (`None` when there is none), and what it was.
    pub(crate) fn adding(file: Option<&'a [u8]>) -> Result<(Self, Prior), Refusal> {
        let source = Self::read(file.unwrap_or_default())?;
        let prior = if file.is_none() {
            Prior::Absent
        } else if source.text.trim().is_empty() {
            Prior::Blank(source.text.to_owned())
        } else {
            Prior::Content
        };
        Ok((source, prior))
    }

    pub(crate) fn read(bytes: &'a [u8]) -> Result<Self, Refusal> {
        let body = without_mark(bytes);
        let text = std::str::from_utf8(body).map_err(|error| {
            let valid = &body[..error.valid_up_to()];
            let line = 1 + valid.iter().filter(|byte| **byte == b'\n').count();
            Refusal::new(line, Reason::NotUtf8)
        })?;
        Ok(Self {
            marked: body.len() != bytes.len(),
            text,
        })
    }

    /// `text` as the file's bytes, with the mark it had.
    pub(crate) fn bytes(&self, text: &str) -> Vec<u8> {
        let mark: &[u8] = if self.marked { MARK } else { b"" };
        [mark, text.as_bytes()].concat()
    }

    /// The end of a removal: `text` is what is left of a file that was `prior`, and `empty` says
    /// that it holds nothing of the person's.
    pub(crate) fn removal(
        &self,
        prior: &Prior,
        text: &str,
        empty: bool,
        kept: Vec<Kept>,
    ) -> Removal {
        let outcome = match prior {
            Prior::Absent if empty => Outcome::Delete,
            Prior::Blank(before) if empty => Outcome::Write(self.bytes(before)),
            _ => Outcome::Write(self.bytes(text)),
        };
        Removal { outcome, kept }
    }
}

/// The line ending the file uses.
pub(crate) fn line_ending(text: &str) -> &'static str {
    match text.find('\n') {
        Some(at) if text[..at].ends_with('\r') => "\r\n",
        _ => "\n",
    }
}

/// The 1-based line of a byte offset.
pub(crate) fn line_of(text: &str, offset: usize) -> usize {
    let before = &text.as_bytes()[..offset.min(text.len())];
    1 + before.iter().filter(|byte| **byte == b'\n').count()
}

/// The offset where the line holding the byte at `offset` starts. `offset` may be inside a
/// character; the result never is.
pub(crate) fn line_start(text: &str, offset: usize) -> usize {
    let before = &text.as_bytes()[..offset];
    before
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |at| at + 1)
}

/// The white space at the start of the line holding `offset`.
pub(crate) fn indent_of(text: &str, offset: usize) -> &str {
    let line = &text[line_start(text, offset)..];
    let end = line
        .find(|c: char| c != ' ' && c != '\t')
        .unwrap_or(line.len());
    &line[..end]
}

/// A text under edit that remembers which of its bytes were added.
pub(crate) struct Buffer {
    pub text: String,
    added: Vec<bool>,
}

impl Buffer {
    pub(crate) fn kept(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            added: vec![false; text.len()],
        }
    }

    pub(crate) fn new_file(text: String) -> Self {
        let added = vec![true; text.len()];
        Self { text, added }
    }

    pub(crate) fn replace(&mut self, range: Range<usize>, new: &str) {
        self.added
            .splice(range.clone(), std::iter::repeat_n(true, new.len()));
        self.text.replace_range(range, new);
    }

    pub(crate) fn added_ranges(&self) -> Vec<Range<usize>> {
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for (at, _) in self.added.iter().enumerate().filter(|(_, added)| **added) {
            match ranges.last_mut() {
                Some(last) if last.end == at => last.end += 1,
                _ => ranges.push(at..at + 1),
            }
        }
        ranges
    }
}

/// The lines that hold added bytes, marked `+`, with their neighbours. A line that only gained
/// the comma before a new element is shown as it is now, unmarked.
pub(crate) fn show(text: &str, added: &[Range<usize>]) -> String {
    let mut lines = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let end = start + line.len();
        let new = added.iter().any(|range| {
            let (from, to) = (range.start.max(start), range.end.min(end));
            let whole = from == start && to == end;
            from < to && (whole || !matches!(text[from..to].trim(), "" | ","))
        });
        lines.push((new, line.trim_end_matches(['\n', '\r'])));
        start = end;
    }
    let mut out = String::new();
    let mut skipped = false;
    for (at, (new, line)) in lines.iter().enumerate() {
        let near = at.saturating_sub(CONTEXT)..(at + CONTEXT + 1).min(lines.len());
        if !lines[near].iter().any(|(new, _)| *new) {
            skipped = true;
            continue;
        }
        if skipped {
            out.push_str("...\n");
            skipped = false;
        }
        out.push_str(if *new { "+ " } else { "  " });
        out.push_str(line);
        out.push('\n');
    }
    if skipped && !out.is_empty() {
        out.push_str("...\n");
    }
    out
}
