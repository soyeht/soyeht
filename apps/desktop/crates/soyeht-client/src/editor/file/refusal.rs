//! What the engine refused (contract 09, item 14a): the text stays in the pane, to be selected and
//! copied, and typing is paused until the person sends it again or gives it up, as on the Mac.
//! The pane of a writing document has that line only for a file that changed under it: any other
//! refused edit is told and dropped there.

use super::{Deferred, EditorFile, send};
use crate::{
    Effect,
    editor::{Because, PAGE_LINES, at_least, commands::EditorCommand},
};
use soyeht_protocol::{
    FileReadResult,
    client_policy::{EDITOR_EDITS_PAUSED, EDITOR_EDITS_PAUSED_RETRY, EDITOR_EDITS_STALE},
};

#[derive(Debug, Clone)]
pub(super) struct Refusal {
    text: String,
    /// Why the engine refused, in its words.
    reason: String,
    /// False when the text the edits were typed on is gone: sent again, they are refused again.
    retry: bool,
    asked: bool,
    /// The current text is being read, for the discard the person answered for: the number of
    /// that read.
    loading: Option<u64>,
    load_failed: bool,
}

/// What a pane with refused edits says and offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paused {
    /// Why, and what to do about it.
    pub text: String,
    pub retry: bool,
    /// The question before a discard is open.
    pub asks: bool,
    /// The last discard could not load the current text, so nothing was discarded.
    pub load_failed: bool,
}

/// The read a writing pane waits for before it takes a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::editor) enum Awaited {
    Asked,
    /// It failed: what is said, then and at each key.
    Failed(String),
}

/// Why typing is paused, then what the person can do. `reason` can be the engine's words, which
/// need not end as a sentence.
fn paused_words(reason: &str, advice: &str) -> String {
    let stop = if reason.ends_with(['.', '!', '?', '\u{2026}']) {
        ""
    } else {
        "."
    };
    format!("{reason}{stop} {advice}")
}

/// Why edits the engine refused are not in the file: its words, apart from a file that changed
/// under them, which has words of its own.
fn reason_of(because: Because, reason: &str) -> &str {
    if because == Because::FileChanged {
        EDITOR_EDITS_STALE
    } else {
        reason
    }
}

impl EditorFile {
    /// Whether what the pane shows may differ from the engine's text: it has edits the engine
    /// does not, or still shows one that was dropped.
    pub(crate) fn differs_from_engine(&self) -> bool {
        self.has_unsent() || !self.takes_keys()
    }

    /// Whether an edit of the person's is taken: not while typing is paused, nor while a writing
    /// pane still shows an edit the engine would not have.
    pub fn takes_keys(&self) -> bool {
        self.refusal.is_none() && self.awaited.is_none()
    }

    /// The read of the page failed. A writing pane that waits for it says so the first time, and
    /// keeps what it shows, to be copied.
    pub(in crate::editor) fn page_not_read(&mut self, reason: &str) -> Option<Effect> {
        let awaited = self.awaited.as_mut()?;
        let first = *awaited == Awaited::Asked;
        let words = paused_words(reason, EDITOR_EDITS_PAUSED);
        let said = first.then(|| self.say(&words));
        self.awaited = Some(Awaited::Failed(words));
        said
    }

    /// A key was pressed in a writing pane that waits for its page: nothing is said while the
    /// read is on its way; after it failed every key is answered, and the page asked for again.
    pub(crate) fn key_refused(&mut self) -> Vec<Effect> {
        let Some(Awaited::Failed(words)) = &self.awaited else {
            return Vec::new();
        };
        let mut effects = vec![self.say(words)];
        effects.extend(self.reload());
        effects
    }

    pub fn paused(&self) -> Option<Paused> {
        self.refusal.as_ref().map(|refusal| Paused {
            text: refusal.text.clone(),
            retry: refusal.retry,
            asks: refusal.asked,
            load_failed: refusal.load_failed,
        })
    }

    pub(super) fn refusal_reason(&self) -> Option<&str> {
        self.refusal.as_ref().map(|refusal| refusal.reason.as_str())
    }

    /// The engine will not take the edits, for `reason`: they stay, and so does the text.
    pub(super) fn pause(&mut self, because: Because, reason: &str) {
        let retry = because == Because::Other;
        let reason = reason_of(because, reason);
        let advice = if retry {
            EDITOR_EDITS_PAUSED_RETRY
        } else {
            EDITOR_EDITS_PAUSED
        };
        self.refusal = Some(Refusal {
            text: paused_words(reason, advice),
            reason: reason.to_owned(),
            retry,
            asked: false,
            loading: None,
            load_failed: false,
        });
        self.pending = None;
        self.replaying = false;
        self.abandon();
        self.abandon_choice();
        // Nothing asked before is done later either; the page is still read once the engine has
        // the edits.
        self.deferred.retain(|step| *step == Deferred::Reload);
    }

    /// Sends what the engine refused once more.
    pub fn try_again(&mut self) -> Vec<Effect> {
        if !self.refusal.as_ref().is_some_and(|refusal| refusal.retry) {
            return Vec::new();
        }
        self.refusal = None;
        self.flush()
    }

    /// The button and the key ask to give up what was refused: the pane asks once first.
    pub fn ask_discard(&mut self) {
        if let Some(refusal) = self.refusal.as_mut() {
            refusal.asked = true;
        }
    }

    /// The answer to that question, the only way to a discard. The current text is read first,
    /// so a read that fails discards nothing.
    pub fn answer_discard(&mut self, discard: bool) -> Vec<Effect> {
        let offline = self.offline;
        let Some(refusal) = self.refusal.as_mut().filter(|refusal| refusal.asked) else {
            return Vec::new();
        };
        refusal.asked = false;
        if !discard {
            return Vec::new();
        }
        refusal.load_failed = offline;
        refusal.loading = None;
        if offline {
            return Vec::new();
        }
        let start = self.start();
        self.read_current(start)
    }

    fn read_current(&mut self, from_line: u32) -> Vec<Effect> {
        self.discard_asks += 1;
        let ask = self.discard_asks;
        if let Some(refusal) = self.refusal.as_mut() {
            refusal.loading = Some(ask);
        }
        vec![send(EditorCommand::Current {
            page: self.request(from_line),
            ask,
        })]
    }

    fn waits_for(&self, ask: u64) -> bool {
        self.refusal
            .as_ref()
            .is_some_and(|refusal| refusal.loading == Some(ask))
    }

    /// The engine's text, read for the discard numbered `ask`: what was refused is given up, and
    /// the page takes its place. A page of an older text than the file is known to be at gives
    /// nothing up.
    pub(in crate::editor) fn current(&mut self, ask: u64, read: &FileReadResult) -> Vec<Effect> {
        if !self.waits_for(ask) {
            return Vec::new();
        }
        if !at_least(&read.file.revision, &self.doc.revision)
            || !at_least(&read.file.disk_revision, &self.doc.disk_revision)
        {
            self.discard_not_loaded();
            return Vec::new();
        }
        self.refusal = None;
        self.deferred.clear();
        self.queue.discard();
        self.backoff.reset();
        self.reading = Some(read.from_line);
        self.install(read, PAGE_LINES)
    }

    /// The read numbered `ask`, of the page at `from_line`, did not come. A file that got shorter
    /// than that line refuses it: its start is read.
    pub(in crate::editor) fn current_failed(&mut self, ask: u64, from_line: u32) -> Vec<Effect> {
        if !self.waits_for(ask) {
            return Vec::new();
        }
        if from_line > 0 {
            return self.read_current(0);
        }
        self.discard_not_loaded();
        Vec::new()
    }

    /// The read a discard waited for did not come.
    pub(super) fn discard_not_loaded(&mut self) {
        if let Some(refusal) = self
            .refusal
            .as_mut()
            .filter(|refusal| refusal.loading.is_some())
        {
            refusal.loading = None;
            refusal.load_failed = true;
        }
    }
}
