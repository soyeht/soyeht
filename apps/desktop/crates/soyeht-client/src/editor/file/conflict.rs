//! The person's choice between the two texts of a file in conflict: the draft on screen and the
//! text found on the disk (`file.save` with `keep`, ADR 0047). Until the person chooses nothing
//! is written, and nothing here ends a conflict but the choice and what the engine says.
//!
//! The editor pane and the writing pane choose through [`EditorFile::choose`] and draw what
//! [`EditorFile::conflict`] says.

use super::{Deferred, EditorFile, send};
use crate::{Effect, editor::at_least, editor::commands::EditorCommand};
use soyeht_protocol::{FileConflictChoice, FileDocument, client_policy::EDITOR_CONFLICT_NOT_TAKEN};

/// What the pane says when what the person chose on is not what the engine has any more: the
/// draft or the file on disk changed before the choice arrived.
pub const CHOICE_STALE: &str = "The draft or the file on disk changed. Choose again.";

/// Where the person is in the choice, beside the file's `conflicted`.
#[derive(Debug, Clone, Default)]
pub(super) struct Choice {
    /// The version of the disk that was on screen when the disk version was asked for, while the
    /// question whether to use it is open.
    asked: Option<String>,
    /// A choice is on its way: to the engine, or to the end of the edits before it.
    pub(super) sending: bool,
    /// The disk text became the file's and the page that shows it has not arrived: the page on
    /// screen still holds the draft.
    pub(super) replacing: bool,
    trouble: Option<&'static str>,
}

/// The two texts the person is looking at, which a choice names: the engine refuses a choice
/// made on either of them when it has another by then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// The version of the file found on the disk.
    pub disk_revision: String,
    /// The revision of the draft on screen.
    pub revision: String,
}

/// What a pane in conflict shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictView {
    pub shown: Shown,
    /// The engine takes a choice. An older one ignores it, so none is offered or sent.
    pub offered: bool,
    /// The version the question whether to use the disk was asked about, while it is open. A
    /// disk that changed since closes the question.
    pub asked: Option<String>,
    /// A choice is on its way, so none can be made.
    pub sending: bool,
    /// Why the last choice was not made.
    pub trouble: Option<&'static str>,
}

impl EditorFile {
    /// The conflict of the file, when it is in one.
    pub fn conflict(&self) -> Option<ConflictView> {
        self.doc.conflicted.then(|| ConflictView {
            shown: Shown {
                disk_revision: self.doc.disk_revision.clone(),
                revision: self
                    .page
                    .as_ref()
                    .map_or(&self.doc.revision, |page| &page.revision)
                    .clone(),
            },
            offered: self.choice_offered,
            asked: self
                .choice
                .asked
                .clone()
                .filter(|asked| *asked == self.doc.disk_revision),
            sending: self.choice.sending,
            trouble: self.choice.trouble,
        })
    }

    /// Whether this file's engine takes a choice (the `conflict-choice` capability).
    pub(crate) fn offer_choice(&mut self, offered: bool) {
        self.choice_offered = offered;
    }

    /// Takes the engine's word on the file. A file that is no longer in conflict has no question
    /// left to ask and nothing to say about an earlier choice.
    pub(crate) fn adopt_doc(&mut self, doc: FileDocument) {
        self.doc = doc;
        if !self.doc.conflicted {
            self.choice.asked = None;
            self.choice.trouble = None;
        }
    }

    /// The engine says the disk text is the file's now (`file.changed_on_disk`): a choice made in
    /// another window, or a change with no draft. A choice of this window that is on its way
    /// still waits for its answer.
    pub(crate) fn conflict_ended(&mut self) {
        self.doc.conflicted = false;
        self.choice.asked = None;
        self.choice.trouble = None;
    }

    fn can_choose(&self) -> bool {
        self.choice_offered && self.doc.conflicted && !self.choice.sending
    }

    /// "Use the disk version" asks once more before it is made, about the version `shown`.
    pub fn ask_for_disk(&mut self, shown: &str) {
        if self.can_choose() {
            self.choice.asked = Some(shown.to_owned());
            self.choice.trouble = None;
        }
    }

    /// The question was answered no: the draft stays, and so does the conflict.
    pub fn drop_question(&mut self) {
        self.choice.asked = None;
    }

    /// The person's choice, made on the texts `shown`: the one way this client ends a
    /// conflict. The edits that are still on their way go first, since the draft is theirs too.
    pub fn choose(&mut self, keep: FileConflictChoice, shown: Shown) -> Vec<Effect> {
        if !self.can_choose() {
            return Vec::new();
        }
        self.choice = Choice {
            sending: true,
            ..Choice::default()
        };
        if self.has_unsent() {
            let disk_revision = shown.disk_revision;
            self.defer(Deferred::Keep {
                keep,
                disk_revision,
            });
            return Vec::new();
        }
        self.send_choice(keep, shown)
    }

    pub(super) fn send_choice(&self, keep: FileConflictChoice, shown: Shown) -> Vec<Effect> {
        vec![send(EditorCommand::Keep {
            file_id: self.doc.file_id.clone(),
            keep,
            disk_revision: shown.disk_revision,
            base_revision: shown.revision,
        })]
    }

    /// The engine answered the choice with the file. What is drawn is what the answer says, not
    /// what was chosen.
    pub(crate) fn kept(&mut self, keep: &FileConflictChoice, doc: FileDocument) -> Vec<Effect> {
        self.choice = Choice::default();
        // A notification of the engine can overtake this answer with a newer word on the file,
        // which stands.
        let overtaken = !at_least(&doc.revision, &self.doc.revision)
            || !at_least(&doc.disk_revision, &self.doc.disk_revision);
        let (taken, revision) = (!doc.conflicted, doc.revision.clone());
        if !overtaken {
            self.lines = doc.line_count;
            self.adopt_doc(doc);
        }
        if !taken {
            self.choice.trouble = self.doc.conflicted.then_some(EDITOR_CONFLICT_NOT_TAKEN);
            return self.release();
        }
        match keep {
            FileConflictChoice::Draft => {
                // The text on screen is the file's, at the revision the answer names.
                if let Some(page) = self.page.as_mut() {
                    page.revision = revision;
                }
                let mut effects = if overtaken { self.reload() } else { Vec::new() };
                effects.extend(self.release());
                effects
            }
            // What was done meanwhile waits for the text that is now the file's.
            FileConflictChoice::Disk => {
                self.choice.replacing = true;
                self.reread()
            }
        }
    }

    /// Whether the text on screen is, or may be about to be, replaced by a choice: an edit made
    /// against it now would land in the other text.
    pub(in crate::editor) fn text_may_be_replaced(&self) -> bool {
        self.choice.sending || self.choice.replacing
    }

    /// The choice got no yes. When what it was made on is not what the engine has (`stale`), the
    /// pane says so and the file is read again: what it says is drawn, a newer conflict or none.
    /// Any other failure is told on the window's failure line, as every request's is, and the
    /// conflict stays as it was.
    pub(crate) fn choice_failed(&mut self, stale: bool) -> Vec<Effect> {
        self.choice = Choice {
            // A conflict that ended meanwhile has nothing left to say.
            trouble: (stale && self.doc.conflicted).then_some(CHOICE_STALE),
            ..Choice::default()
        };
        let mut effects = if stale { self.reload() } else { Vec::new() };
        effects.extend(self.release());
        effects
    }

    /// The choice that waited for edits which are lost is not made: the draft lacks them.
    pub(super) fn abandon_choice(&mut self) {
        if self.choice.sending {
            self.choice = Choice::default();
        }
    }
}
