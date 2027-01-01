//! The person's choice between the two texts of a file in conflict: the draft on screen and the
//! text found on the disk (`file.save` with `keep`, ADR 0047). Until the person chooses nothing
//! is written, and nothing here ends a conflict but the choice and what the engine says.
//!
//! The editor pane and the writing pane choose through [`EditorFile::choose`] and draw what
//! [`EditorFile::conflict`] says.

use super::{Deferred, EditorFile, send};
use crate::{Effect, editor::at_least, editor::commands::EditorCommand};
use soyeht_protocol::{
    FileConflictChoice, FileDocument,
    client_policy::{EDITOR_CONFLICT_CHANGED, EDITOR_CONFLICT_NOT_TAKEN},
};

/// Where the person is in the choice, beside the file's `conflicted`.
#[derive(Debug, Clone, Default)]
pub(super) struct Choice {
    /// The version of the disk that was on screen when the disk version was asked for, while the
    /// question whether to use it is open.
    asked: Option<String>,
    /// A choice is on its way: to the engine, or to the end of the edits before it.
    pub(super) sending: bool,
    /// The disk text became the file's and no page that shows it has arrived. What is typed
    /// meanwhile is refused: it was typed looking at another text.
    pub(super) replacing: bool,
    trouble: Option<&'static str>,
    /// The last choice was refused as stale and the file is being read again: whether there is
    /// something to say of it depends on what that read finds.
    refused: bool,
    /// The revision the choice was sent on: the text that what waits for it was typed into.
    sent_on: Option<String>,
    /// The disk version was chosen: what is still only here is not sent while the choice is on
    /// its way, and is dropped once the engine took it.
    holds: bool,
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
    /// A choice is on its way, or the person has yet to say what becomes of edits the engine
    /// refused, so none can be made.
    pub sending: bool,
    /// The disk text is shown in place of the draft (`EditorFile::disk_view`).
    pub comparing: bool,
    /// The disk text is shown and has not been read, so none can be made: there is no text of
    /// the disk on screen for a choice to name.
    pub unread: bool,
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
            sending: self.choice.sending || self.refusal.is_some(),
            comparing: self.compare.is_some(),
            unread: self.disk_unread(),
            trouble: self.choice.trouble,
        })
    }

    /// Whether this file's engine takes a choice (the `conflict-choice` capability).
    pub(crate) fn offer_choice(&mut self, offered: bool) {
        self.choice_offered = offered;
    }

    /// Takes the engine's word on the file. A file that is no longer in conflict has no question
    /// left to ask and nothing to say about an earlier choice.
    ///
    /// Answers and notifications arrive on different threads, so a document from before the last
    /// conflict told of can be applied after it. Its version of the disk is the older one, and
    /// what it says of the conflict is not taken back.
    pub(crate) fn adopt_doc(&mut self, mut doc: FileDocument) {
        if !at_least(&doc.disk_revision, &self.doc.disk_revision) {
            doc.disk_revision.clone_from(&self.doc.disk_revision);
            doc.conflicted = self.doc.conflicted;
        }
        self.doc = doc;
        if !self.doc.conflicted {
            self.say_nothing();
        }
    }

    /// The engine says the disk text is the file's now (`file.changed_on_disk`): a choice made in
    /// another window, or a change with no draft. A choice of this window that is on its way
    /// still waits for its answer.
    pub(crate) fn conflict_ended(&mut self, disk_revision: String) -> Vec<Effect> {
        let held = self.waits_for_choice();
        self.doc.disk_revision = disk_revision;
        self.doc.conflicted = false;
        self.say_nothing();
        self.reload_after_change(held)
    }

    /// A conflict that is over has no question left to ask and nothing to say of a choice.
    pub(super) fn say_nothing(&mut self) {
        self.choice.asked = None;
        self.choice.trouble = None;
        self.choice.refused = false;
        self.compare = None;
    }

    /// The file was read: a choice refused before is spoken of only while the conflict is still
    /// open.
    pub(super) fn tell_refusal(&mut self) {
        if std::mem::take(&mut self.choice.refused) {
            let open = self.doc.conflicted;
            self.choice.trouble = open.then_some(EDITOR_CONFLICT_CHANGED);
        }
    }

    /// The disk changed again before the edits of the chosen draft had gone: the choice was made
    /// on another text and is made again, and what was typed meanwhile joins the draft.
    pub(in crate::editor) fn choice_overtaken(&mut self) -> Vec<Effect> {
        let waiting = self.deferred.iter().position(|step| {
            matches!(
                step,
                Deferred::Keep {
                    keep: FileConflictChoice::Draft,
                    ..
                }
            )
        });
        let Some(Deferred::Keep { disk_revision, .. }) = waiting.map(|at| self.deferred.remove(at))
        else {
            return Vec::new();
        };
        // Nothing is sent, and the keys count as typed over the version they were typed over.
        self.choice = Choice {
            holds: true,
            trouble: Some(EDITOR_CONFLICT_CHANGED),
            ..Choice::default()
        };
        let effects = self.release();
        self.choice.holds = false;
        self.queue.saw(&disk_revision);
        effects
    }

    fn can_choose(&self) -> bool {
        self.choice_offered
            && self.doc.conflicted
            && !self.choice.sending
            && !self.offline
            && self.refusal.is_none()
            && !self.disk_unread()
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
    /// conflict. The draft is also what the engine does not have yet: that goes first when the
    /// draft is kept, and is not sent when the disk version is.
    pub fn choose(&mut self, keep: FileConflictChoice, shown: Shown) -> Vec<Effect> {
        if !self.can_choose() {
            return Vec::new();
        }
        // The person is done reading: the view goes back to the text.
        self.compare = None;
        self.choice = Choice {
            sending: true,
            holds: keep == FileConflictChoice::Disk,
            ..Choice::default()
        };
        if self.choice.holds {
            // They were asked of the draft that is given up.
            self.give_up_commands();
        }
        if !self.has_unsent() {
            return self.send_choice(keep, shown);
        }
        if keep == FileConflictChoice::Draft {
            // The person saw this disk version, so nothing is held for it any more.
            self.queue.saw(&shown.disk_revision);
        }
        let disk_revision = shown.disk_revision;
        self.defer(Deferred::Keep {
            keep,
            disk_revision,
        });
        if self.choice.holds {
            self.send_held_choice()
        } else if self.waits_for_choice() && self.is_held_up() {
            // The version the person saw is not the last one, and no answer is to come.
            self.choice_overtaken()
        } else {
            self.send_now()
        }
    }

    /// Whether edits are not sent because of a conflict: one the person has not seen, or one
    /// whose disk version was chosen.
    pub(super) fn holds_for_choice(&self) -> bool {
        self.choice.holds || self.waits_for_choice()
    }

    /// Sends the choice of the disk version once no write is on its way: one cannot be called
    /// back, and moves the revision the choice names.
    pub(super) fn send_held_choice(&mut self) -> Vec<Effect> {
        if !self.choice.holds || self.queue.is_sending() || !self.has_unsent() {
            return Vec::new();
        }
        let waiting = self
            .deferred
            .iter()
            .position(|step| matches!(step, Deferred::Keep { .. }));
        let Some(Deferred::Keep {
            keep,
            disk_revision,
        }) = waiting.map(|at| self.deferred.remove(at))
        else {
            return Vec::new();
        };
        let revision = self.doc.revision.clone();
        self.send_choice(
            keep,
            Shown {
                disk_revision,
                revision,
            },
        )
    }

    pub(super) fn send_choice(&mut self, keep: FileConflictChoice, shown: Shown) -> Vec<Effect> {
        self.choice.sent_on = Some(shown.revision.clone());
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
            return self.release_held();
        }
        match keep {
            FileConflictChoice::Draft => {
                // The text on screen is the file's, at the revision the answer names.
                if !overtaken && let Some(page) = self.page.as_mut() {
                    page.revision = revision;
                }
                let mut effects = if overtaken { self.reload() } else { Vec::new() };
                effects.extend(self.release());
                effects
            }
            // What was done meanwhile waits for the text that is now the file's.
            FileConflictChoice::Disk => {
                self.choice.replacing = true;
                self.queue.discard();
                self.replaying = false;
                self.deferred.clear();
                // What waited was typed into the draft, at a caret that means something else
                // in the disk text.
                self.abandon();
                let mut effects = self.reread();
                effects.extend(self.settled());
                effects
            }
        }
    }

    /// Whether the text on screen is, or may be about to be, replaced by a choice: an edit made
    /// against it now would land in the other text.
    pub(in crate::editor) fn text_may_be_replaced(&self) -> bool {
        self.choice.sending || (self.page_is_left_over() && self.page.is_some())
    }

    /// Whether the text on screen is not the file's: the disk version was taken, or the file
    /// moved on while this client was not connected.
    fn page_is_left_over(&self) -> bool {
        self.choice.replacing || self.page_behind
    }

    /// Whether what is typed now is refused: the disk text was taken and is not on screen.
    pub(super) fn awaits_disk_text(&self) -> bool {
        self.choice.replacing
    }

    /// The file moved on while this client was not connected: the page on screen is not its
    /// text. What is typed waits for the page read again. When the conflict ended meanwhile
    /// (`was_conflicted`), the disk version may have taken the draft's place, so it is refused.
    pub(super) fn page_fell_behind(&mut self, was_conflicted: bool) {
        self.page_behind = true;
        self.choice.replacing |= was_conflicted && !self.doc.conflicted;
    }

    /// The choice got no yes. When what it was made on is not what the engine has (`stale`), the
    /// file is read again: what it says is drawn, and a conflict that is still open says the
    /// texts changed. Any other failure is told on the window's failure line, as every request's
    /// is, and the conflict stays as it was, unless the engine has told of its end meanwhile:
    /// the file is read then too, for the disk version may have been taken.
    pub(crate) fn choice_failed(&mut self, stale: bool) -> Vec<Effect> {
        let reads = stale || !self.doc.conflicted;
        let given_up = self.choice.holds && reads && self.has_unsent();
        if given_up {
            // The person gave these edits up, and the text they were typed into may be gone: kept,
            // they would hide the text there is now, or be written into it.
            self.queue.discard();
            self.deferred.retain(|step| *step != Deferred::Reload);
            self.page_behind = true;
        }
        self.choice = Choice {
            refused: stale,
            sent_on: self.choice.sent_on.take().filter(|_| reads),
            ..Choice::default()
        };
        if self.has_unsent() {
            // No page is taken while edits wait, so what there is to say is said now.
            self.tell_refusal();
            return self.release_held();
        }
        // What was typed meanwhile waits for the text the engine has now: typed into the old
        // one, it would be refused.
        if reads {
            let mut effects = self.reread();
            // What waited for the dropped edits goes on, unless keys still wait.
            if given_up && self.held.is_empty() {
                effects.extend(self.settled());
            }
            effects
        } else {
            self.release()
        }
    }

    /// The choice is over and the draft stands: what waited for it goes on.
    fn release_held(&mut self) -> Vec<Effect> {
        let mut effects = self.flush();
        effects.extend(self.release());
        effects
    }

    /// Drops what waited for a choice that got no yes when `read` finds the conflict over with
    /// another text in the draft's place: it was typed into the draft, at a caret that means
    /// something else there. While the choice is on its way there is nothing to judge yet.
    pub(super) fn drop_if_taken(&mut self, read: &FileDocument) -> Vec<Effect> {
        if self.choice.sending {
            return Vec::new();
        }
        let sent_on = self.choice.sent_on.take();
        let taken = !read.conflicted && sent_on.is_some_and(|sent| sent != read.revision);
        if !taken || self.held.is_empty() {
            return Vec::new();
        }
        self.abandon();
        // A close that waited for these keys goes on.
        self.settled()
    }

    /// Takes down a page whose text is no longer the file's, when the page that was to replace
    /// it cannot come: a read that failed, or a connection that was lost. Nothing is typed into
    /// it. Returns whether there was one.
    pub(super) fn drop_left_over_page(&mut self) -> bool {
        let left_over = self.page_is_left_over() && self.page.is_some();
        if left_over {
            self.page = None;
            self.page_behind = false;
        }
        left_over
    }

    /// The choice that waited behind edits, or was on its way, is not waited for: the draft
    /// lacks the edits, the conflict ended before they arrived, or the connection was lost.
    pub(super) fn abandon_choice(&mut self) {
        if self.choice.sending {
            self.choice = Choice::default();
        }
    }
}
