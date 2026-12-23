//! How much of a long conversation a replica holds (ADR 0167). The engine keeps the whole
//! transcript and pages it, so a client that lets go of the oldest messages can fetch them again
//! with "Load earlier"; what a pane costs follows what is on screen, not how long it has run.
//!
//! The rule is `window` and `cursor` of `contracts/vectors/agent-transcript.json`, which the Mac
//! client passes as well.

use super::AgentView;
use crate::Result;
use soyeht_protocol::{
    TranscriptKind, TranscriptMessage, TranscriptRole,
    client_policy::{
        CAPS_FOLLOWED_READ_TRIES, CAPS_HELD_MESSAGES, CAPS_OFFSCREEN_MESSAGES, PAGE_SIZE_TRANSCRIPT,
    },
};

/// The sizes of the window: a pane that is shown and one that is not. A merge trims only past
/// `slack` more, back down to the size, so a streaming pane does not rebuild its transcript for
/// each message; leaving the screen trims at once.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub held: usize,
    pub offscreen: usize,
    pub slack: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            held: CAPS_HELD_MESSAGES,
            offscreen: CAPS_OFFSCREEN_MESSAGES,
            slack: PAGE_SIZE_TRANSCRIPT as usize,
        }
    }
}

/// What the client keeps of a message: a tool call's content and raw input and output are trees
/// no view reads, and they are the largest part of a long run's tool calls. Of the content only
/// the lines its diffs added and removed are kept, for the transcript's row (`action::line`).
pub(super) fn light(mut message: TranscriptMessage) -> TranscriptMessage {
    if let Some(tool) = &mut message.tool {
        tool.content = super::action::kept_counts(tool);
        tool.raw_input = None;
        tool.raw_output = None;
    }
    message
}

/// The index before which a message is let go of, unless it is still needed: the newest `limit`
/// messages are kept, and a person who scrolled back also keeps the half of a window before the
/// message where they were, in view or left behind. A message that is not held counts as the
/// newest, and so does one further than `forget_beyond` messages from it: a pane that is not shown
/// forgets such a place, so an agent working in a hidden tab does not grow it.
fn start(
    messages: &[TranscriptMessage],
    limit: usize,
    viewing: Option<&str>,
    forget_beyond: Option<usize>,
) -> usize {
    let newest = messages.len().saturating_sub(limit);
    let at = viewing
        .and_then(|id| messages.iter().position(|held| held.local_id == id))
        .filter(|index| forget_beyond.is_none_or(|far| messages.len() - index <= far));
    at.map_or(newest, |index| newest.min(index.saturating_sub(limit / 2)))
}

/// Whether the pane still needs a message that is old enough to go: in the latest turn (after the
/// person's last message), a reply or subagent that has not finished and a tool call that has not,
/// and anywhere the newest usage report (the context ring reads it). What an earlier turn left
/// unfinished is stale, and a command's output is never final in a live update.
fn is_needed(message: &TranscriptMessage, newest_usage: bool, in_latest_turn: bool) -> bool {
    if message.kind == TranscriptKind::Usage {
        return newest_usage;
    }
    if !in_latest_turn {
        return false;
    }
    if let Some(tool) = &message.tool {
        return !super::finished(&tool.status);
    }
    !message.complete && message.kind != TranscriptKind::Terminal
}

/// The cursor of "Load earlier" after a page: the older of the one held and the page's when the
/// page reaches the newest message held, so a reload of the newest page does not move it past
/// messages the replica does not hold. A page that does not reach it (a long disconnect missed more
/// than a page) takes the page's cursor: the messages between are fetched as earlier ones.
fn older(held: Option<&str>, page: Option<String>, newest_held: Option<u64>) -> Option<String> {
    let page = page?;
    let seqs = (
        held.and_then(|held| held.parse::<u64>().ok()),
        page.parse::<u64>(),
    );
    match (seqs, newest_held) {
        ((Some(held_seq), Ok(page_seq)), Some(newest)) if page_seq <= newest + 1 => {
            if held_seq <= page_seq {
                held.map(str::to_owned)
            } else {
                Some(page)
            }
        }
        _ => Some(page),
    }
}

/// Whether a pane reads the newest page: one that is shown and missed a turn while it was not (the
/// person's prompts and the messages of other agents reach a client with that reload), or holds
/// less than a page with more at the engine.
pub(super) fn wants_newest_page(
    shown: bool,
    stale: bool,
    held: usize,
    has_older: bool,
    page: usize,
) -> bool {
    shown && (stale || (has_older && held < page))
}

impl AgentView {
    /// Whether the conversation is on screen. A pane that is not shown keeps the small window,
    /// and what it holds beyond it goes at once.
    pub fn set_shown(&mut self, shown: bool) {
        if self.shown != shown {
            self.shown = shown;
            if shown {
                self.unseen = None;
            }
            self.refilled = false;
            self.trim(Limits::default(), true);
        }
    }

    /// Something besides a screen follows the conversation, or stops. It does not change what is
    /// shown: the workspace being selected does that (`State::settle_agent_windows`).
    /// True when it began to be followed: what the view holds may miss turns that went by while
    /// nothing followed it, so it is not current until the newest page lands.
    pub(crate) fn set_followed(&mut self, followed: bool) -> bool {
        let began = followed && !self.followed;
        self.followed = followed;
        if began {
            self.expect_read();
        }
        began
    }

    /// A new connection reads the newest page of every agent: a view something follows is not
    /// current until it lands, whatever it held before.
    pub(crate) fn expect_read(&mut self) {
        if self.followed {
            self.stale = true;
            self.reading = true;
            self.read_tries = 1;
            self.read_epoch += 1;
        }
    }

    /// The session was opened again (loaded from a replay, or started over): the engine's
    /// transcript is the conversation now, and the newest page read from here on replaces what the
    /// view holds. It is read again whether or not anything follows the pane.
    pub(crate) fn expect_replacement(&mut self) {
        let before = self.read_epoch;
        self.expect_read();
        if self.read_epoch == before {
            self.read_epoch += 1;
        }
        self.replacing = true;
        self.replaced_epoch = self.read_epoch;
        // What is held was replaced at the engine, so it stays stale until a page lands. A pane on
        // screen now is read by the request this comes with, and is not asked for twice. If that
        // read fails, a followed pane asks again at once (`retry_read`), and any pane is read
        // again once it is hidden and shown, a turn ends or the window reconnects.
        self.stale = true;
        self.refilled = self.shown;
    }

    /// The person started the conversation over: nothing held belongs to it any more.
    pub(crate) fn clear_conversation(&mut self) {
        self.expect_replacement();
        self.drop_held();
    }

    fn drop_held(&mut self) {
        self.messages.clear();
        self.revisions.clear();
        self.edits += 1;
        self.viewing = None;
        self.cards.older = None;
    }

    /// See `read_epoch`.
    pub fn read_epoch(&self) -> u64 {
        self.read_epoch
    }

    /// Whether a read that something followed asked for, and that has not landed, is asked for
    /// again now: a read can be lost (a request that failed, a connection that went), and the
    /// avatar stays silent until one lands. Called only from `State::transcript_failed`, when the
    /// read failed; at most `CAPS_FOLLOWED_READ_TRIES` asks in all, the first included.
    pub(crate) fn retry_read(&mut self) -> bool {
        let again = self.followed && self.reading && self.read_tries < CAPS_FOLLOWED_READ_TRIES;
        if again {
            self.read_tries += 1;
        }
        again
    }

    /// The command that reads the newest page was asked for by something other than the refill of
    /// a shown pane: the refill does not ask a second time.
    pub(crate) fn read_asked(&mut self) {
        self.refilled = true;
    }

    pub(crate) fn is_followed(&self) -> bool {
        self.followed
    }

    /// The newest page was read since the pane was last stale: what the view holds is current.
    pub fn is_current(&self) -> bool {
        !self.stale
    }

    pub(crate) fn is_shown(&self) -> bool {
        self.shown
    }

    /// The message the person is looking at, none at the newest. It stays when the pane leaves
    /// the screen: it is where the person comes back to.
    pub fn set_viewing(&mut self, viewing: Option<&str>) {
        if self.viewing.as_deref() != viewing {
            self.viewing = viewing.map(str::to_owned);
        }
    }

    /// What the person has not seen of the last turn that ended in this pane.
    pub fn unseen(&self) -> Option<crate::needs_you::Unseen> {
        self.unseen
    }

    /// A turn ended: the person has not seen it unless the pane is shown (contract 24, section 2).
    pub(crate) fn note_turn_ended(&mut self, reason: &soyeht_protocol::TurnStopReason) {
        self.unseen = if self.shown {
            None
        } else {
            crate::needs_you::unseen_after(reason)
        };
    }

    /// The pane's state says a turn runs: what an earlier one left unseen no longer matters.
    pub(crate) fn note_turn_running(&mut self) {
        self.unseen = None;
    }

    /// A turn ended while the pane was not shown: it reads the newest page when it is shown.
    pub(crate) fn mark_stale(&mut self) {
        self.stale = true;
        self.reading = false;
    }

    /// Whether the pane reads the newest page, once each time it is shown.
    pub(crate) fn take_refill(&mut self) -> bool {
        let page = PAGE_SIZE_TRANSCRIPT as usize;
        let wanted = !self.refilled
            && wants_newest_page(
                self.shown,
                self.stale,
                self.messages.len(),
                self.cards.older.is_some(),
                page,
            );
        self.refilled |= wanted;
        // The mark stays until the page arrives, so a reload that fails is made again. A read that
        // something else began (`set_followed`) is not this refill's to clear.
        self.reading |= wanted && self.stale;
        wanted
    }

    /// Folds in a page of the transcript that `next` is the cursor before, asked for at the read
    /// epoch `epoch`. A page asked for before the conversation was last replaced holds what that
    /// replaced, and is dropped. Only the newest page covers what made the pane stale: a page of
    /// earlier messages does not hold it.
    pub(crate) fn merge_transcript(
        &mut self,
        page: Vec<TranscriptMessage>,
        next: Option<String>,
        newest: bool,
        epoch: u64,
    ) -> Result<()> {
        if epoch < self.replaced_epoch {
            return Ok(());
        }
        let current = newest && epoch == self.read_epoch;
        if current && std::mem::take(&mut self.replacing) {
            self.drop_held();
        }
        let newest_held = self.messages.last().and_then(|last| last.seq.parse().ok());
        self.cards.older = older(self.cards.older.as_deref(), next, newest_held);
        self.merge_page(page)?;
        // Only a page asked for at the epoch the pane has now covers it: one asked for before the
        // pane was read again (a session replayed) holds what that read replaced.
        if current && std::mem::take(&mut self.reading) {
            self.stale = false;
            self.read_tries = 0;
        }
        Ok(())
    }

    /// Lets go of the oldest messages beyond the window, and points "Load earlier" at the oldest
    /// message kept after the last one let go of, so everything dropped can be fetched again.
    /// Unless `force`, only a pane that grew past its window and a page more is trimmed.
    pub(super) fn trim(&mut self, limits: Limits, force: bool) {
        let limit = if self.shown {
            limits.held
        } else {
            limits.offscreen
        };
        if self.messages.len() <= limit + if force { 0 } else { limits.slack } {
            return;
        }
        let forget_beyond = (!self.shown).then_some(limits.held);
        let start = start(
            &self.messages,
            limit,
            self.viewing.as_deref(),
            forget_beyond,
        );
        if start == 0 {
            return;
        }
        let newest_usage = self
            .messages
            .iter()
            .rposition(|message| message.kind == TranscriptKind::Usage);
        let turn_start = self
            .messages
            .iter()
            .rposition(|message| {
                message.role == TranscriptRole::User && message.kind == TranscriptKind::Message
            })
            .unwrap_or(0);
        let needed = |index: usize, message: &TranscriptMessage| {
            is_needed(message, newest_usage == Some(index), index >= turn_start)
        };
        // Nothing to rebuild when everything before the start is still needed.
        if self.messages[..start]
            .iter()
            .enumerate()
            .all(|(index, message)| needed(index, message))
        {
            return;
        }
        let mut after_let_go = false;
        let mut cursor = None;
        for (index, message) in std::mem::take(&mut self.messages).into_iter().enumerate() {
            if index < start && !needed(index, &message) {
                self.revisions.remove(&message.local_id);
                after_let_go = true;
                continue;
            }
            if std::mem::take(&mut after_let_go) {
                cursor = Some(message.seq.clone());
            }
            self.messages.push(message);
        }
        if cursor.is_some() {
            self.cards.older = cursor;
        }
    }
}
