use crate::{Error, Result};
use soyeht_protocol::{TextEdit, TextPosition, TextRange, shared_text::SharedText};
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Original,
    Added,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Piece {
    source: Source,
    start: usize,
    len: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedEdit {
    pub start_byte: usize,
    pub start_column_bytes: usize,
    pub old_end_byte: usize,
    pub new_end_byte: usize,
    pub start_line: usize,
    pub old_end_line: usize,
    pub old_end_column_bytes: usize,
    pub new_end_line: usize,
    pub new_end_column_bytes: usize,
}

#[derive(Debug, Clone)]
pub struct TextBuffer {
    original: SharedText,
    added: String,
    pieces: Vec<Piece>,
    line_starts: Vec<usize>,
}

impl TextBuffer {
    pub fn new(text: impl Into<SharedText>) -> Self {
        let original = text.into();
        let pieces = whole(&original);
        let line_starts = line_starts(&original);
        Self {
            original,
            added: String::new(),
            pieces,
            line_starts,
        }
    }

    pub fn byte_len(&self) -> usize {
        self.pieces.iter().map(|piece| piece.len).sum()
    }
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// Whether the buffer is of this very text, with no edit since: the text it was made of, or
    /// the one [`Self::settle`] gave. No byte is compared, so the size of the text costs nothing.
    pub fn is_of(&self, text: &SharedText) -> bool {
        self.is_whole() && self.original.is_same(text)
    }

    /// The text with every edit in it. The buffer is of that text from here on: the next edit
    /// finds one piece, and the lines are where they were.
    pub fn settle(&mut self) -> SharedText {
        if !self.is_whole() {
            self.original = self.text().into();
            self.added = String::new();
            self.pieces = whole(&self.original);
        }
        self.original.clone()
    }

    /// Whether the pieces are the whole original and nothing else.
    fn is_whole(&self) -> bool {
        self.pieces == whole(&self.original)
    }

    pub fn text(&self) -> String {
        let mut text = String::with_capacity(self.byte_len());
        for piece in &self.pieces {
            text.push_str(self.piece_text(*piece));
        }
        text
    }

    pub fn line(&self, line: usize) -> Result<String> {
        let start = *self.line_starts.get(line).ok_or(Error::InvalidPosition)?;
        let end = self.line_content_end(line);
        Ok(self.bytes(start, end))
    }

    pub fn byte_at(&self, position: &TextPosition) -> Result<usize> {
        let line = usize::try_from(position.line).map_err(|_| Error::InvalidPosition)?;
        let utf16 = usize::try_from(position.column).map_err(|_| Error::InvalidPosition)?;
        let start = *self.line_starts.get(line).ok_or(Error::InvalidPosition)?;
        let text = self.bytes(start, self.line_content_end(line));
        let mut units = 0;
        for (offset, character) in text.char_indices() {
            if units == utf16 {
                return Ok(start + offset);
            }
            units += character.len_utf16();
            if units > utf16 {
                return Err(Error::InvalidPosition);
            }
        }
        (units == utf16)
            .then_some(start + text.len())
            .ok_or(Error::InvalidPosition)
    }

    pub fn point_at_byte(&self, byte: usize) -> Result<(usize, usize)> {
        if byte > self.byte_len() {
            return Err(Error::InvalidPosition);
        }
        let line = self
            .line_starts
            .partition_point(|start| *start <= byte)
            .saturating_sub(1);
        Ok((line, byte - self.line_starts[line]))
    }

    pub fn apply(&mut self, edit: &TextEdit) -> Result<AppliedEdit> {
        let mut applied = self.apply_all(std::slice::from_ref(edit))?;
        applied.pop().ok_or(Error::InvalidRange)
    }

    pub fn apply_all(&mut self, edits: &[TextEdit]) -> Result<Vec<AppliedEdit>> {
        let ranges = self.order_edits(edits, soyeht_protocol::limits::EDITOR_EDIT_BYTES)?;
        self.apply_ordered(&ranges)
    }

    /// The UTF-16 position of a byte offset that lies on a scalar boundary.
    pub fn position_at_byte(&self, byte: usize) -> Result<TextPosition> {
        let (line, column) = self.point_at_byte(byte)?;
        let text = self.line(line)?;
        let prefix = text.get(..column).ok_or(Error::InvalidPosition)?;
        Ok(TextPosition {
            line: u32::try_from(line).map_err(|_| Error::InvalidPosition)?,
            column: u32::try_from(prefix.encode_utf16().count())
                .map_err(|_| Error::InvalidPosition)?,
        })
    }

    pub(crate) fn slice(&self, start: usize, end: usize) -> String {
        self.bytes(start, end)
    }

    /// Validates and orders edits by `(start, end)`, preserving caller order
    /// for zero-width edits at the same byte offset.
    pub(crate) fn order_edits<'a>(
        &self,
        edits: &'a [TextEdit],
        limit: usize,
    ) -> Result<Vec<(usize, usize, &'a TextEdit)>> {
        let mut ranges = edits
            .iter()
            .map(|edit| {
                if edit.text.len() > limit {
                    return Err(Error::EditTooLarge);
                }
                let (start, end) = self.byte_range(&edit.range)?;
                Ok((start, end, edit))
            })
            .collect::<Result<Vec<_>>>()?;
        ranges.sort_by_key(|&(start, end, _)| (start, end));
        if ranges.windows(2).any(|pair| pair[0].1 > pair[1].0) {
            return Err(Error::OverlappingEdits);
        }
        Ok(ranges)
    }

    pub(crate) fn apply_ordered(
        &mut self,
        ranges: &[(usize, usize, &TextEdit)],
    ) -> Result<Vec<AppliedEdit>> {
        if ranges.is_empty() {
            return Ok(Vec::new());
        }
        let applied = ranges
            .iter()
            .map(|&(start, end, edit)| {
                let (start_line, start_column) = self.point_at_byte(start)?;
                let (old_end_line, old_end_column_bytes) = self.point_at_byte(end)?;
                let (new_end_line, new_end_column_bytes) =
                    replacement_end(start_line, start_column, &edit.text);
                Ok(AppliedEdit {
                    start_byte: start,
                    old_end_byte: end,
                    new_end_byte: start + edit.text.len(),
                    start_line,
                    start_column_bytes: start_column,
                    old_end_line,
                    old_end_column_bytes,
                    new_end_line,
                    new_end_column_bytes,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        self.replace_pieces(ranges);
        self.replace_lines(ranges);
        Ok(applied)
    }

    pub(crate) fn chunk_at(&self, byte: usize) -> &[u8] {
        let mut offset = 0;
        for piece in &self.pieces {
            let end = offset + piece.len;
            if byte < end {
                let relative = byte - offset;
                return &self.piece_text(*piece).as_bytes()[relative..];
            }
            offset = end;
        }
        &[]
    }

    /// Puts the text of each edit in place of its range. The ranges are in order.
    fn replace_pieces(&mut self, ranges: &[(usize, usize, &TextEdit)]) {
        let mut old = VecDeque::from(std::mem::take(&mut self.pieces));
        let mut next = Vec::with_capacity(old.len() + ranges.len() * 2);
        let mut at = 0;
        for &(start, end, edit) in ranges {
            next.extend(take_front(&mut old, start - at));
            take_front(&mut old, end - start);
            if !edit.text.is_empty() {
                next.push(Piece {
                    source: Source::Added,
                    start: self.added.len(),
                    len: edit.text.len(),
                });
                self.added.push_str(&edit.text);
            }
            at = end;
        }
        next.extend(old);
        self.pieces = merge_adjacent(next);
    }

    /// The line starts once each range, in order, holds the text of its edit. Those before the
    /// first range stay where they are.
    fn replace_lines(&mut self, ranges: &[(usize, usize, &TextEdit)]) {
        let first = ranges.first().map_or(0, |range| range.0);
        let kept = self.line_starts.partition_point(|line| *line <= first);
        let mut old = self.line_starts.split_off(kept).into_iter().peekable();
        let (mut added, mut removed) = (0, 0);
        for &(start, end, edit) in ranges {
            while let Some(line) = old.next_if(|line| *line <= start) {
                self.line_starts.push(line - removed + added);
            }
            while old.next_if(|line| *line <= end).is_some() {}
            let new_start = start - removed + added;
            let inserted = edit.text.match_indices('\n');
            self.line_starts
                .extend(inserted.map(|(offset, _)| new_start + offset + 1));
            added += edit.text.len();
            removed += end - start;
        }
        self.line_starts
            .extend(old.map(|line| line - removed + added));
    }

    fn byte_range(&self, range: &TextRange) -> Result<(usize, usize)> {
        let start = self.byte_at(&range.start)?;
        let end = self.byte_at(&range.end)?;
        (start <= end)
            .then_some((start, end))
            .ok_or(Error::InvalidRange)
    }

    fn line_content_end(&self, line: usize) -> usize {
        let raw = self
            .line_starts
            .get(line + 1)
            .copied()
            .unwrap_or_else(|| self.byte_len());
        if raw > 0 && self.byte(raw - 1) == Some(b'\n') {
            raw - 1
        } else {
            raw
        }
    }

    fn byte(&self, index: usize) -> Option<u8> {
        self.chunk_at(index).first().copied()
    }

    fn bytes(&self, start: usize, end: usize) -> String {
        let mut output = String::with_capacity(end.saturating_sub(start));
        let mut offset = 0;
        for piece in &self.pieces {
            let piece_end = offset + piece.len;
            let from = start.saturating_sub(offset).min(piece.len);
            let to = end.saturating_sub(offset).min(piece.len);
            if from < to {
                output.push_str(&self.piece_text(*piece)[from..to]);
            }
            if piece_end >= end {
                break;
            }
            offset = piece_end;
        }
        output
    }

    fn piece_text(&self, piece: Piece) -> &str {
        let source = match piece.source {
            Source::Original => self.original.as_str(),
            Source::Added => &self.added,
        };
        &source[piece.start..piece.start + piece.len]
    }
}

/// Takes the first `len` bytes off `pieces`.
fn take_front(pieces: &mut VecDeque<Piece>, mut len: usize) -> Vec<Piece> {
    let mut front = Vec::new();
    while len > 0
        && let Some(piece) = pieces.pop_front()
    {
        let taken = piece.len.min(len);
        if taken < piece.len {
            pieces.push_front(Piece {
                start: piece.start + taken,
                len: piece.len - taken,
                ..piece
            });
        }
        front.push(Piece {
            len: taken,
            ..piece
        });
        len -= taken;
    }
    front
}

/// The pieces of a buffer whose text is `original` as it is.
fn whole(original: &str) -> Vec<Piece> {
    (!original.is_empty())
        .then_some(Piece {
            source: Source::Original,
            start: 0,
            len: original.len(),
        })
        .into_iter()
        .collect()
}

fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(index, _)| index + 1))
        .collect()
}

fn replacement_end(line: usize, column: usize, text: &str) -> (usize, usize) {
    match text.rsplit_once('\n') {
        Some((before, after)) => (
            line + before.bytes().filter(|byte| *byte == b'\n').count() + 1,
            after.len(),
        ),
        None => (line, column + text.len()),
    }
}

fn merge_adjacent(pieces: Vec<Piece>) -> Vec<Piece> {
    let mut merged: Vec<Piece> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        if let Some(last) = merged.last_mut()
            && last.source == piece.source
            && last.start + last.len == piece.start
        {
            last.len += piece.len;
        } else {
            merged.push(piece);
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_buffer_made_from_a_shared_text_reads_the_text_it_was_given() {
        let shared = SharedText::from("one\ntwo\n".to_owned());
        let buffer = TextBuffer::new(shared.clone());
        assert_eq!(buffer.chunk_at(0).as_ptr(), shared.as_ptr());
        assert_eq!(buffer.line(1).unwrap(), "two");
    }

    #[test]
    fn a_settled_buffer_is_of_its_new_text_and_finds_its_lines_where_the_edits_left_them() {
        let shared = SharedText::from("one\ntwo\nthree\nfour");
        let mut buffer = TextBuffer::new(shared.clone());
        assert!(buffer.is_of(&shared));
        let edit = |line, from, to_line, to, text: &str| TextEdit {
            range: TextRange {
                start: TextPosition { line, column: from },
                end: TextPosition {
                    line: to_line,
                    column: to,
                },
            },
            text: text.into(),
        };
        for edits in [
            vec![edit(1, 1, 2, 2, "W\n\nO"), edit(0, 0, 0, 0, "zero\n")],
            vec![edit(0, 4, 1, 0, "")],
            vec![edit(0, 0, 4, 4, "")],
            vec![edit(0, 0, 0, 0, "\nlast\n")],
        ] {
            buffer.apply_all(&edits).unwrap();
            assert!(!buffer.is_of(&shared), "an edited buffer is of no text");
            let text = buffer.settle();
            assert!(buffer.is_of(&text));
            assert_eq!(buffer.settle().as_ptr(), text.as_ptr(), "settled already");
            assert_eq!(buffer.text(), *text);
            assert_eq!(buffer.line_starts, line_starts(&text), "{text:?}");
        }
    }
}
