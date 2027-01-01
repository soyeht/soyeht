//! How what was typed reaches the engine (contract 09, item 14a): one write at a time from the
//! queue, which keeps a batch until the engine takes it. A connection that ends or an answer that
//! does not come refuses nothing: the batch is sent again, on the revision it was typed on and
//! with its key. Only an answer of the engine that refuses it drops it.

use super::{Deferred, EditorFile, refusal, send};
use crate::{
    Effect,
    editor::{
        at_least, close_rule::Ended, commands::Because, commands::EditorCommand, commands::Unsent,
    },
};
use soyeht_protocol::{
    FileDocument, FileWriteResult,
    client_policy::{
        EDITOR_EDITS_FULL, EDITOR_EDITS_FULL_CONFLICT, EDITOR_EDITS_FULL_SENDING,
        EDITOR_EDITS_HELD, EDITOR_NOT_CONNECTED, EDITOR_SAVE_RETRY_MS,
    },
};
use std::time::Duration;

/// The wait before a write that got no answer is sent again.
const RETRY: Duration = Duration::from_millis(EDITOR_SAVE_RETRY_MS as u64);

impl EditorFile {
    /// The key and the number of the write on its way, for a test to answer it.
    #[cfg(test)]
    pub(crate) fn on_its_way(&self) -> Option<(&str, u64)> {
        self.queue.on_its_way()
    }

    /// Sends the next write, unless one is on its way or something holds the queue.
    pub(super) fn flush(&mut self) -> Vec<Effect> {
        self.send_after(Duration::ZERO)
    }

    fn send_after(&mut self, after: Duration) -> Vec<Effect> {
        if self.offline || self.refusal.is_some() || self.holds_for_choice() {
            return Vec::new();
        }
        let Some(out) = self.queue.send() else {
            return Vec::new();
        };
        vec![send(EditorCommand::Write {
            file_id: self.doc.file_id.clone(),
            base: out.base,
            edits: out.edits,
            key: out.key,
            send: out.send,
            writing: self.writing,
            told: self.backoff.is_waiting(),
            after,
        })]
    }

    /// The disk changed under the draft after the last keystroke: a write would choose the draft
    /// for a person who has not seen the other version. A text field shows no conflict, and its
    /// draft goes on over one.
    pub(in crate::editor) fn waits_for_choice(&self) -> bool {
        !self.writing && self.doc.conflicted && !self.queue.has_seen(&self.doc.disk_revision)
    }

    /// Whether the engine is not taking the queue: there is no connection, edits wait with no
    /// write on its way, or the write on its way is one that already failed.
    pub(super) fn is_stalled(&self) -> bool {
        self.offline || self.is_held_up()
    }

    pub(in crate::editor) fn is_held_up(&self) -> bool {
        self.has_unsent() && (!self.queue.is_sending() || self.queue.is_unanswered())
    }

    /// Whether edits wait for more than the answer to a first try: a write that did not come
    /// through, or the person's choice in a conflict.
    pub(super) fn holds_edits(&self) -> bool {
        self.is_held_up() || (self.has_unsent() && self.waits_for_choice())
    }

    /// Whether as much waits for the engine as the client keeps: no more is typed until it is
    /// sent.
    pub(super) fn is_full(&self) -> bool {
        self.queue.is_full()
    }

    /// Why typing is paused while the queue is full, and what ends it.
    pub(super) fn full_words(&self) -> &'static str {
        if self.waits_for_choice() {
            EDITOR_EDITS_FULL_CONFLICT
        } else if self.offline {
            EDITOR_EDITS_FULL
        } else {
            EDITOR_EDITS_FULL_SENDING
        }
    }

    /// A command that is not done while the engine does not take what waits: it is said, and
    /// the edits are sent again.
    pub(super) fn not_done(&mut self) -> Vec<Effect> {
        let mut effects = vec![self.not_done_line()];
        effects.extend(self.send_now());
        effects
    }

    pub(in crate::editor) fn not_done_line(&self) -> Effect {
        self.say(if self.has_unsent() {
            EDITOR_EDITS_HELD
        } else {
            EDITOR_NOT_CONNECTED
        })
    }

    /// What the pane says of edits the engine does not have, while there is something to say.
    pub fn notice(&self) -> Option<&'static str> {
        if self.refusal.is_some() {
            // The pane's line says what was refused.
            self.offline.then_some(EDITOR_NOT_CONNECTED)
        } else if self.is_full() {
            Some(self.full_words())
        } else if self.offline {
            Some(EDITOR_NOT_CONNECTED)
        } else {
            self.holds_edits().then_some(EDITOR_EDITS_HELD)
        }
    }

    /// The engine took the write of `key`.
    pub fn written(&mut self, key: &str, result: FileWriteResult) -> Vec<Effect> {
        if !self.queue.acknowledge(key, &result.file.revision) {
            return Vec::new();
        }
        self.backoff.reset();
        self.closes.answered();
        if let Some(page) = self.page.as_mut() {
            page.revision.clone_from(&result.file.revision);
        }
        // An answer the engine kept for a write sent twice can be older than what is known.
        if at_least(&result.file.revision, &self.doc.revision) {
            self.adopt_doc(result.file);
        }
        self.changed_lines = result.changed_lines;
        // The engine took after all what it had refused, and nothing is left to decide.
        if !self.has_unsent() {
            self.refusal = None;
            self.kept = None;
        }
        let mut effects = self.flush();
        effects.extend(self.send_held_choice());
        if !self.has_unsent() {
            self.lines = self.doc.line_count;
            effects.extend(self.settled());
            // The matches of a search moved with the edits.
            effects.extend(self.search_again());
        }
        effects
    }

    /// The write numbered `send` did not come through, for `why`; `reason` is the engine's words
    /// when it refused it. Also says why a close that waits for the edits stops, when it does.
    pub fn write_failed(
        &mut self,
        send: u64,
        why: &Unsent,
        reason: &str,
    ) -> (Option<Ended>, Vec<Effect>) {
        if !self.queue.stopped(send) {
            return (None, Vec::new());
        }
        if let Unsent::Refused(because) = why {
            // A writing pane has the line of an editor pane only for a file that changed under
            // it, which it cannot put right by itself.
            let drops = self.writing && *because != Because::FileChanged;
            if drops && self.quitting {
                self.kept = Some(reason.to_owned());
                self.give_up_commands();
                return (Some(Ended::Refused), Vec::new());
            }
            if drops {
                return (None, self.drop_refused());
            }
            self.pause(*because, reason);
            // A search that waits for these edits gets no count while they are not taken.
            self.search_held();
            return (Some(Ended::Refused), Vec::new());
        }
        let mut effects = Vec::new();
        effects.extend(self.give_up_commands().then(|| self.not_done_line()));
        if *why == Unsent::Disconnected {
            self.abandoned = false;
        }
        self.search_held();
        effects.extend(match why {
            Unsent::Late => self.send_after(RETRY),
            // It would come again at once, with everything sent each time, so the tries come
            // further apart until one is taken, as the Mac's do.
            Unsent::Recurring => {
                let wait = self.backoff.next();
                self.send_after(wait)
            }
            Unsent::Disconnected | Unsent::Refused(_) => Vec::new(),
        });
        effects.extend(self.send_held_choice());
        let ended = if *why == Unsent::Disconnected {
            Ended::Lost
        } else {
            Ended::Failed
        };
        (Some(ended), effects)
    }

    /// A writing pane is told of what was refused and gives it up: the page is read again, and no
    /// key is taken until it shows. A close that waited for those edits is not made.
    fn drop_refused(&mut self) -> Vec<Effect> {
        self.awaited = Some(refusal::Awaited::Asked);
        self.closes.typed();
        self.queue.discard();
        self.kept = None;
        self.pending = None;
        self.replaying = false;
        self.abandon();
        // A choice that waited for the discarded edits is not made. A format carries the range of
        // text they had changed: it is not made either.
        self.abandon_choice();
        self.deferred.retain(|step| {
            !matches!(
                step,
                Deferred::Reload
                    | Deferred::Replay { .. }
                    | Deferred::Keep { .. }
                    | Deferred::Format { .. }
            )
        });
        let mut effects = self.settled();
        effects.extend(self.reload());
        effects
    }

    /// An undo or redo did not come through. The engine may have made it, so the page is read
    /// again.
    pub fn replay_failed(&mut self) -> Vec<Effect> {
        self.pending = None;
        self.replaying = false;
        self.abandon();
        if self.has_unsent() {
            return self.reload();
        }
        let mut effects = self.settled();
        effects.extend(self.reread());
        effects
    }

    /// The connection ended: what was typed waits for the next one. Whether something that was
    /// asked for after the edits is not done.
    pub fn disconnected(&mut self) -> bool {
        self.offline = true;
        // A search the person waits for cannot be answered on this connection.
        if self.search.is_going() {
            self.search_held();
        }
        self.queue.stop();
        self.reading = None;
        self.pending = None;
        self.replaying = false;
        self.abandon();
        self.abandon_choice();
        self.drop_left_over_page();
        let gave_up = self.give_up_commands();
        self.abandoned = false;
        self.discard_not_loaded();
        gave_up
    }

    /// What was asked to be done after the edits, and would be done later than the person thinks,
    /// is not done: a save, an undo, a redo, a format. The keys that waited for the undo go with
    /// it. Whether there was any.
    pub(in crate::editor) fn give_up_commands(&mut self) -> bool {
        let asked = self.deferred.len();
        let undoing = self
            .deferred
            .iter()
            .any(|step| matches!(step, Deferred::Replay { .. }));
        self.deferred.retain(|step| {
            !matches!(
                step,
                Deferred::Save | Deferred::Replay { .. } | Deferred::Format { .. }
            )
        });
        if undoing {
            self.replaying = false;
            self.abandon();
        }
        self.deferred.len() < asked
    }

    /// A new connection: what the engine does not have is sent to it, and the engine's file is
    /// read again once it has.
    pub fn reconnect(&mut self, doc: FileDocument) -> Vec<Effect> {
        self.offline = false;
        self.kept = None;
        // A page that could not be read is asked for on this connection, and says why anew.
        self.awaited = self.awaited.take().map(|_| refusal::Awaited::Asked);
        // Why there was no count was about the connection that ended.
        self.search.problem = None;
        self.queue.stop();
        self.reading = None;
        self.pending = None;
        self.replaying = false;
        self.abandon();
        // What waited for the edits is not done: closing the pane the person is editing, by a
        // write that comes later, least of all.
        self.deferred.clear();
        self.closes = Default::default();
        self.pin_asked = false;
        self.abandon_choice();
        self.drop_left_over_page();
        self.restart_compare();
        if !self.has_unsent() {
            self.lines = doc.line_count;
        }
        // A new connection takes the engine's word outright: it may count from lower than
        // before, as after its database was restored.
        let was_conflicted = self.doc.conflicted;
        self.doc = doc;
        if !self.doc.conflicted {
            self.say_nothing();
        }
        // What waits to be sent was typed on that page, and goes on being typed there.
        let behind = !self.has_unsent()
            && self
                .page
                .as_ref()
                .is_some_and(|page| page.revision != self.doc.revision);
        let mut effects = if behind {
            self.page_fell_behind(was_conflicted);
            self.reread()
        } else {
            self.reload()
        };
        effects.extend(self.flush());
        effects
    }
}
