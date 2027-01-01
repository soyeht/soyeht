//! A file shown in a text field (a writing pane): the field holds the whole document as one
//! string, and what the person typed reaches the page, and the engine, as the one edit that turns
//! the page's text into the field's (`writing::document`). The edits go the way every edit does:
//! into the page at once, and to the engine in order, each to the revision the one before made.

use super::{Deferred, EditorFile};
use crate::{
    Command, Effect,
    editor::{
        editing::{Plan, Replacement},
        page::{CRLF, LF},
        selection::Selection,
    },
    writing::{Command as WritingCommand, document},
};
use soyeht_protocol::{FileDocument, TextEdit, TextRange, WritingFormatKind};

impl EditorFile {
    /// Why a text that is not the whole document cannot be edited as a string.
    pub const PARTIAL: &'static str = "This text is longer than the desktop client can edit yet.";
    /// Why a text with a lone `\r` in a line cannot be edited as a string.
    pub const LONE_CR: &'static str =
        "This text has line breaks the desktop client cannot edit yet.";
    /// Why an edit the engine would refuse for its size is refused here.
    pub const TOO_LARGE: &'static str = "That change is too large to make at once.";
    /// Why an edit made while a choice between two texts is on its way is refused.
    pub const CHOOSING: &'static str = "Your choice is on its way. Type again when it has arrived.";
    /// Why an edit made on a page from before a lost connection is refused.
    pub const REREADING: &'static str =
        "This text is being read again. Type again when it has arrived.";

    /// Why this file's text cannot be edited as a string, when it cannot: the page is not the
    /// whole document, or a line holds a lone `\r`, which the field would read as a line break
    /// and the page as a character.
    pub fn why_not_editable(&self) -> Option<&'static str> {
        let page = self.page.as_ref()?;
        if page.from_line != 0 || page.to_line() < self.lines {
            return Some(Self::PARTIAL);
        }
        page.lines
            .iter()
            .any(|line| line.text.contains('\r'))
            .then_some(Self::LONE_CR)
    }

    /// The document as a string, when it can be edited as one.
    pub fn whole_text(&self) -> Option<String> {
        let page = self
            .page
            .as_ref()
            .filter(|_| self.why_not_editable().is_none())?;
        Some(document::text_of(page))
    }

    /// The person typed in a field that showed this file's text: `after` is the text now, and
    /// `selection` the bytes it has selected (anchor and head). A text that is the page's already
    /// asks nothing of the engine and changes nothing.
    pub fn retype(
        &mut self,
        after: &str,
        selection: (usize, usize),
    ) -> Result<Vec<Effect>, &'static str> {
        // The disk text stands in place of the field: nothing reaches the draft behind it.
        if self.compare.is_some() {
            return Ok(Vec::new());
        }
        if let Some(reason) = self.why_not_editable() {
            return Err(reason);
        }
        let Some(page) = self.page.as_ref() else {
            return Err(Self::PARTIAL);
        };
        let before = document::text_of(page);
        let Some(change) = document::change_between(&before, after, 0) else {
            self.selection = Selection::selecting(
                document::position_of(after, 0, selection.0),
                document::position_of(after, 0, selection.1),
            );
            return Ok(Vec::new());
        };
        if !self.takes_keys() {
            return Ok(Vec::new());
        }
        // The text the field holds may be about to be replaced, or is not the file's.
        if self.text_may_be_replaced() {
            return Err(if self.page_behind {
                Self::REREADING
            } else {
                Self::CHOOSING
            });
        }
        if self.is_landing() {
            return Err(Self::REREADING);
        }
        self.writing = true;
        self.closes.typed();
        if self.is_full() {
            return Err(self.full_words());
        }
        // A document that breaks its lines with `\r\n` takes the new lines the same way.
        let ending = page.ending(change.range.start.line);
        let text = if ending == CRLF {
            change.text.replace(LF, CRLF)
        } else {
            change.text
        };
        if !crate::editor::edit_fits(&text) {
            return Err(Self::TOO_LARGE);
        }
        let caret = document::position_of(after, 0, selection.1);
        let plan = Plan {
            replacements: vec![Replacement {
                range: change.range.clone(),
                text: text.clone(),
            }],
            carets: vec![caret],
            edits: vec![TextEdit {
                range: change.range,
                text,
            }],
        };
        let effects = self.edit(&plan);
        self.reveal = false;
        self.selection = Selection::selecting(
            document::position_of(after, 0, selection.0),
            document::position_of(after, 0, selection.1),
        );
        Ok(effects)
    }

    /// Undoes or redoes a writing document's edit through the engine, waiting for any edits still
    /// on their way.
    pub fn replay_writing(&mut self, redo: bool) -> Vec<Effect> {
        if self.compare.is_some()
            || self.text_may_be_replaced()
            || self.page.is_none()
            || self.why_not_editable().is_some()
        {
            return Vec::new();
        }
        if self.awaited.is_some() {
            return self.key_refused();
        }
        if !self.takes_keys() {
            return Vec::new();
        }
        self.writing = true;
        self.act(super::Action::Replay { redo })
    }

    /// Formats the part of the text the engine is told of, once the edits before it have arrived.
    pub fn format(&mut self, range: TextRange, kind: WritingFormatKind) -> Vec<Effect> {
        // Nothing is formatted while the choice may replace the text the range is of, or while
        // the disk text is shown in its place.
        if self.compare.is_some() || self.text_may_be_replaced() || self.is_landing() {
            return Vec::new();
        }
        // A writing pane that waits for its page says why, if it has a reason to; a paused one
        // has its line on screen.
        if self.awaited.is_some() {
            return self.key_refused();
        }
        if !self.takes_keys() {
            return Vec::new();
        }
        // Formatting text the engine does not have would be done on another text.
        if self.is_stalled() {
            return self.not_done();
        }
        self.send_format(range, kind)
    }

    pub(super) fn send_format(&mut self, range: TextRange, kind: WritingFormatKind) -> Vec<Effect> {
        let Some(base) = self.page.as_ref().map(|page| page.revision.clone()) else {
            self.replaying = false;
            return Vec::new();
        };
        self.replaying = true;
        self.abandoned = false;
        if self.has_unsent() {
            self.defer(Deferred::Format { range, kind });
            return Vec::new();
        }
        vec![Effect::Send(Command::Writing(WritingCommand::Format {
            file_id: self.doc.file_id.clone(),
            base,
            range,
            kind,
        }))]
    }

    /// The engine formatted the document: read its page again, holding input until it lands.
    pub fn formatted(&mut self, doc: FileDocument) -> Vec<Effect> {
        self.replaying = false;
        let held = self.waits_for_choice();
        self.take_newer(doc);
        if self.has_unsent() {
            return self.reload_after_change(held);
        }
        let mut effects = self.reread();
        self.carried = true;
        if held {
            effects.extend(self.flush());
        }
        effects
    }

    /// A format did not come through: stop waiting for its page so held input can go on.
    pub fn format_failed(&mut self) -> Vec<Effect> {
        self.replaying = false;
        self.release()
    }
}
