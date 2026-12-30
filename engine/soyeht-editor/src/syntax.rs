//! The colors of a document's text, from the syntax tree of a parser.
//!
//! To parse takes as long as the text is large, and far longer when it is not what its language
//! says, so a document never parses by itself. [`SyntaxDocument::parse`] copies what a parse needs,
//! [`SyntaxParse::parse_while`] does the work wherever its caller wants, for as long as it allows, and
//! [`SyntaxDocument::adopt`] takes the tree. Until then the edits move the last tree with the text,
//! and its colors are cut to the lines as they are now.

use crate::{AppliedEdit, Error, Result, TextBuffer};
use soyeht_protocol::{EditorLanguage, HighlightKind, HighlightSpan, shared_text::SharedText};
use std::ops::ControlFlow;
use tree_sitter::{InputEdit, ParseOptions, ParseState, Parser, Point, Tree};

/// The longest text that is parsed; a longer one is shown without colors. A tree of dense code takes
/// some 60 times the memory of its text, so this is about 120 MB for one tree. For a moment the
/// engine holds more than the trees it keeps: up to four parses run at once, each of at most this
/// much text, and the trees it let go of wait for the job that frees them.
pub const PARSED_TEXT_BYTES: usize = 2_000_000;

pub struct SyntaxDocument {
    buffer: TextBuffer,
    language: EditorLanguage,
    tree: Option<Tree>,
    /// Whether the tree was made of the text as it is, and not of an older one and moved.
    current: bool,
}

/// What a parse needs, apart from the document.
pub struct SyntaxParse {
    text: SharedText,
    language: EditorLanguage,
    /// The last tree, moved by the edits since: the parts it shares with the new one are not
    /// parsed again.
    old: Option<Tree>,
}

/// The tree a parse made, with the text it is of.
#[derive(Debug)]
pub struct SyntaxTree {
    text: SharedText,
    language: EditorLanguage,
    tree: Tree,
}

impl SyntaxParse {
    /// Parses the text for as long as `go_on` says so: after that the work is given up
    /// ([`Error::ParserStopped`]).
    pub fn parse_while(self, mut go_on: impl FnMut() -> bool) -> Result<SyntaxTree> {
        let grammar = grammar(&self.language).ok_or(Error::ParserLanguage)?;
        let mut parser = Parser::new();
        parser
            .set_language(&grammar)
            .map_err(|_| Error::ParserLanguage)?;
        let mut progress = |_: &ParseState| {
            if go_on() {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        };
        let text = self.text.as_bytes();
        let tree = parser
            .parse_with_options(
                &mut |byte, _| text.get(byte..).unwrap_or_default(),
                self.old.as_ref(),
                Some(ParseOptions::new().progress_callback(&mut progress)),
            )
            .ok_or(Error::ParserStopped)?;
        Ok(SyntaxTree {
            text: self.text,
            language: self.language,
            tree,
        })
    }
}

impl SyntaxParse {
    pub fn text(&self) -> &SharedText {
        &self.text
    }
}

impl SyntaxTree {
    /// The tree alone, for a caller that only lets go of it.
    pub fn into_tree(self) -> Tree {
        self.tree
    }
}

impl SyntaxDocument {
    /// The document of `text`, with no colors yet.
    pub fn new(text: impl Into<SharedText>, language: EditorLanguage) -> Self {
        Self {
            buffer: TextBuffer::new(text),
            language,
            tree: None,
            current: false,
        }
    }

    pub fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }

    /// Whether this is the document of this very text in `language`. It costs nothing, however
    /// large the text ([`TextBuffer::is_of`]).
    pub fn is_of(&self, text: &SharedText, language: &EditorLanguage) -> bool {
        self.language == *language && self.buffer.is_of(text)
    }

    /// Takes `buffer`, which is this document's with `steps` made in it, one set of edits after the
    /// other. The tree moves with them; it is given back when the text is now too long for one.
    pub fn edited(&mut self, buffer: TextBuffer, steps: &[Vec<AppliedEdit>]) -> Option<Tree> {
        self.buffer = buffer;
        self.current = false;
        if !self.can_have_tree() {
            return self.tree.take();
        }
        if let Some(tree) = &mut self.tree {
            // The edits of one set are in the order of the text and were made from the last one.
            for edit in steps.iter().flat_map(|edits| edits.iter().rev()) {
                tree.edit(&input_edit(edit));
            }
        }
        None
    }

    /// Whether the text has no tree of its own yet and can have one: its language has a parser and it
    /// is not longer than [`PARSED_TEXT_BYTES`].
    pub fn wants_tree(&self) -> bool {
        !self.current && self.can_have_tree()
    }

    fn can_have_tree(&self) -> bool {
        self.buffer.byte_len() <= PARSED_TEXT_BYTES && grammar(&self.language).is_some()
    }

    /// Whether there are colors, of this text or of an older one.
    pub fn has_tree(&self) -> bool {
        self.tree.is_some()
    }

    /// The parse that makes the tree of the text as it is. `None` when nothing is to be parsed.
    pub fn parse(&mut self) -> Option<SyntaxParse> {
        self.wants_tree().then(|| SyntaxParse {
            text: self.buffer.settle(),
            language: self.language.clone(),
            old: self.tree.clone(),
        })
    }

    /// Takes the tree, unless the text is no longer the one it was made of. Gives back the tree
    /// that is not needed, the older one or this one: to let go of a large tree takes time too.
    pub fn adopt(&mut self, made: SyntaxTree) -> Option<Tree> {
        if !self.is_of(&made.text, &made.language) {
            return Some(made.tree);
        }
        self.current = true;
        self.tree.replace(made.tree)
    }

    /// Takes the colors away until the next [`Self::adopt`].
    pub fn forget_tree(&mut self) -> Option<Tree> {
        self.current = false;
        self.tree.take()
    }

    /// The colors of `line_count` lines from `from_line`. Those of a tree that was moved by edits
    /// are cut to the lines of the text, so none is outside it.
    pub fn highlights(
        &self,
        from_line: usize,
        line_count: usize,
    ) -> Result<Vec<(usize, HighlightSpan)>> {
        let Some(tree) = &self.tree else {
            return Ok(Vec::new());
        };
        if from_line >= self.buffer.line_count() {
            return Err(Error::InvalidPosition);
        }
        let to_line = from_line
            .saturating_add(line_count)
            .min(self.buffer.line_count());
        let lines = (from_line..to_line)
            .map(|line| self.buffer.line(line))
            .collect::<Result<Vec<_>>>()?;
        let mut spans = Vec::new();
        let mut cursor = LineCursor::default();
        for_each_leaf(tree, from_line, to_line, |(start, end), kind, parent| {
            if let Some(kind) = highlight_kind(kind, parent) {
                push_spans(
                    &mut spans,
                    &lines,
                    from_line,
                    (start, end),
                    &kind,
                    &mut cursor,
                );
            }
        });
        spans.sort_by_key(|(line, span)| (*line, span.start_column));
        Ok(spans)
    }
}

/// Calls `found` with the place, the kind and the parent's kind of each leaf of `tree` on the lines
/// from `from` to before `to`. It goes straight to the first one, so the work follows the lines
/// asked for and not the size of the tree.
fn for_each_leaf(
    tree: &Tree,
    from: usize,
    to: usize,
    mut found: impl FnMut((Point, Point), &str, Option<&str>),
) {
    let mut cursor = tree.walk();
    let mut parents: Vec<&str> = Vec::new();
    loop {
        let node = cursor.node();
        if node.start_position().row >= to {
            return;
        }
        if node.end_position().row >= from {
            if node.child_count() == 0 {
                let place = (node.start_position(), node.end_position());
                found(place, node.kind(), parents.last().copied());
            } else if cursor
                .goto_first_child_for_point(Point::new(from, 0))
                .is_some()
            {
                parents.push(node.kind());
                continue;
            }
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
            parents.pop();
        }
    }
}

/// The grammar of `language`; `None` for a language that is shown without colors.
fn grammar(language: &EditorLanguage) -> Option<tree_sitter::Language> {
    Some(match language {
        // Markdown is prose, often a whole book in one file: to parse 924 KB of it again took 360 ms
        // for each key, and all it colored was stray punctuation.
        EditorLanguage::PlainText | EditorLanguage::Markdown => return None,
        EditorLanguage::Rust => tree_sitter_rust::LANGUAGE.into(),
        EditorLanguage::Swift => tree_sitter_swift::LANGUAGE.into(),
        EditorLanguage::Typescript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        EditorLanguage::Python => tree_sitter_python::LANGUAGE.into(),
        EditorLanguage::Json => tree_sitter_json::LANGUAGE.into(),
        EditorLanguage::Shell => tree_sitter_bash::LANGUAGE.into(),
    })
}

fn input_edit(edit: &AppliedEdit) -> InputEdit {
    InputEdit {
        start_byte: edit.start_byte,
        old_end_byte: edit.old_end_byte,
        new_end_byte: edit.new_end_byte,
        start_position: Point::new(edit.start_line, edit.start_column_bytes),
        old_end_position: Point::new(edit.old_end_line, edit.old_end_column_bytes),
        new_end_position: Point::new(edit.new_end_line, edit.new_end_column_bytes),
    }
}

fn highlight_kind(kind: &str, parent: Option<&str>) -> Option<HighlightKind> {
    if kind.contains("comment") {
        return Some(HighlightKind::Comment);
    }
    if kind.contains("string") || kind.contains("character") {
        return Some(HighlightKind::String);
    }
    if kind.contains("number") || kind.contains("integer") || kind.contains("float") {
        return Some(HighlightKind::Number);
    }
    if kind.contains("type_identifier") || kind == "primitive_type" {
        return Some(HighlightKind::Type);
    }
    if kind.contains("property_identifier") || kind.contains("field_identifier") {
        return Some(HighlightKind::Property);
    }
    if kind == "identifier" && parent.is_some_and(|value| value.contains("function")) {
        return Some(HighlightKind::Function);
    }
    if KEYWORDS.contains(&kind) {
        return Some(HighlightKind::Keyword);
    }
    if OPERATORS.contains(&kind) {
        return Some(HighlightKind::Operator);
    }
    None
}

#[derive(Default)]
struct LineCursor {
    line: usize,
    byte: usize,
    column: u32,
}

impl LineCursor {
    fn column(&mut self, line: usize, text: &str, byte: usize) -> u32 {
        let target = text.floor_char_boundary(byte);
        if self.line != line || target < self.byte {
            self.line = line;
            self.byte = 0;
            self.column = 0;
        }
        self.column += text[self.byte..target].encode_utf16().count() as u32;
        self.byte = target;
        self.column
    }
}

/// The part of a leaf on each of `lines`, which begin at line `first`. A place past the end of a
/// line, or inside a character, is brought back to where the line has one.
fn push_spans(
    output: &mut Vec<(usize, HighlightSpan)>,
    lines: &[String],
    first: usize,
    (start, end): (Point, Point),
    kind: &HighlightKind,
    cursor: &mut LineCursor,
) {
    for (line, text) in lines
        .iter()
        .enumerate()
        .skip(start.row.saturating_sub(first))
    {
        let line = first + line;
        if line > end.row {
            return;
        }
        let from = if line == start.row { start.column } else { 0 };
        let to = if line == end.row {
            end.column
        } else {
            text.len()
        };
        let start_column = cursor.column(line, text, from);
        let end_column = cursor.column(line, text, to);
        if start_column < end_column {
            output.push((
                line,
                HighlightSpan {
                    start_column,
                    end_column,
                    kind: kind.clone(),
                },
            ));
        }
    }
}

const KEYWORDS: &[&str] = &[
    "fn",
    "let",
    "mut",
    "pub",
    "struct",
    "enum",
    "impl",
    "trait",
    "use",
    "mod",
    "return",
    "if",
    "else",
    "for",
    "while",
    "match",
    "async",
    "await",
    "func",
    "var",
    "class",
    "import",
    "def",
    "from",
    "const",
    "function",
    "interface",
    "type",
    "true",
    "false",
    "null",
];
const OPERATORS: &[&str] = &[
    "+", "-", "*", "/", "=", "==", "!=", "=>", "->", "<", ">", "<=", ">=",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_the_line_does_not_have_is_brought_back() {
        let mut spans = Vec::new();
        // Inside the character on the first line, and past the end of the last one.
        let place = (Point::new(4, 1), Point::new(5, 99));
        let lines = ["😀 a".to_owned(), "b".to_owned()];
        push_spans(
            &mut spans,
            &lines,
            4,
            place,
            &HighlightKind::String,
            &mut LineCursor::default(),
        );
        let found = spans
            .iter()
            .map(|(line, span)| (*line, span.start_column, span.end_column));
        assert_eq!(found.collect::<Vec<_>>(), [(4, 0, 4), (5, 0, 1)]);
    }
}
