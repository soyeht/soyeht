//! The person's choice between the two texts of a file in conflict: the draft on screen and the
//! text found on the disk (`file.save` with `keep`, ADR 0047). Until the person chooses nothing
//! is written, and nothing here ends a conflict but the choice and what the engine says.
//!
//! The editor pane and the writing pane choose through [`EditorFile::choose`] and draw what
//! [`EditorFile::conflict`] says.

use super::{Deferred, EditorFile, send};
use crate::{Effect, editor::at_least, editor::commands::EditorCommand};
use soyeht_protocol::{FileConflictChoice, FileDocument};

/// What the pane says when the engine did not confirm a choice: it may be away.
pub const CHOICE_UNCONFIRMED: &str = "The engine did not confirm your choice. Try again.";
/// What the pane says when the file on disk changed again before the choice arrived.
pub const CHOICE_STALE: &str = "The file changed on disk again. Choose again.";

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

/// What a pane in conflict shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictView {
    /// The version of the disk the person is looking at, which a choice names.
    pub disk_revision: String,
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
            disk_revision: self.doc.disk_revision.clone(),
            asked: self
                .choice
                .asked
                .clone()
                .filter(|asked| *asked == self.doc.disk_revision),
            sending: self.choice.sending,
            trouble: self.choice.trouble,
        })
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

    /// "Use the disk version" asks once more before it is made, about the version `shown`.
    pub fn ask_for_disk(&mut self, shown: &str) {
        if self.doc.conflicted && !self.choice.sending {
            self.choice.asked = Some(shown.to_owned());
            self.choice.trouble = None;
        }
    }

    /// The question was answered no: the draft stays, and so does the conflict.
    pub fn drop_question(&mut self) {
        self.choice.asked = None;
    }

    /// The person's choice, made on the version `shown` of the disk: the one way this client
    /// ends a conflict. The edits that are still on their way go first, since the draft is
    /// theirs too.
    pub fn choose(&mut self, keep: FileConflictChoice, shown: String) -> Vec<Effect> {
        if !self.doc.conflicted || self.choice.sending {
            return Vec::new();
        }
        self.choice = Choice {
            sending: true,
            ..Choice::default()
        };
        if self.has_unsent() {
            self.defer(Deferred::Keep { keep, shown });
            return Vec::new();
        }
        self.send_choice(keep, shown)
    }

    pub(super) fn send_choice(&self, keep: FileConflictChoice, shown: String) -> Vec<Effect> {
        vec![send(EditorCommand::Keep {
            file_id: self.doc.file_id.clone(),
            keep,
            disk_revision: shown,
        })]
    }

    /// The engine took the choice and answered with the file.
    pub(crate) fn kept(&mut self, keep: &FileConflictChoice, doc: FileDocument) -> Vec<Effect> {
        self.choice = Choice::default();
        // A notification of the engine can overtake this answer with a newer word on the file.
        if at_least(&self.doc.revision, &doc.revision) {
            self.doc.conflicted = false;
        } else {
            self.lines = doc.line_count;
            self.adopt_doc(doc);
        }
        match keep {
            FileConflictChoice::Draft => {
                // The text on screen is the file's, at the revision the choice made.
                if let Some(page) = self.page.as_mut() {
                    page.revision.clone_from(&self.doc.revision);
                }
                self.release()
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
    pub(super) fn text_may_be_replaced(&self) -> bool {
        self.choice.sending || self.choice.replacing
    }

    /// The choice was not made: the conflict stays and the pane says why. When the disk changed
    /// again (`stale`), the file is read again so that the person sees what there is now.
    pub(crate) fn choice_failed(&mut self, stale: bool) -> Vec<Effect> {
        let why = if stale {
            CHOICE_STALE
        } else {
            CHOICE_UNCONFIRMED
        };
        self.choice = Choice {
            // A conflict that ended meanwhile has nothing left to say.
            trouble: self.doc.conflicted.then_some(why),
            ..Choice::default()
        };
        let mut effects = if stale { self.reload() } else { Vec::new() };
        effects.extend(self.release());
        effects
    }

    /// The choice that waited for edits which are lost is not made: the draft lacks them.
    pub(super) fn abandon_choice(&mut self) {
        if self.choice.sending {
            self.choice = Choice {
                trouble: Some(CHOICE_UNCONFIRMED),
                ..Choice::default()
            };
        }
    }
}
