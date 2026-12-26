//! What was typed in one file that the engine has not acknowledged (contract 09, item 14a), as
//! the Mac's `EditorWriteQueue`. A batch leaves only when the engine takes it: a connection that
//! ends or an answer that does not come keeps it, and it is sent again as it was, on the revision
//! it was typed on and with the same key, so that the engine makes it once.

use crate::commands::key;
use soyeht_protocol::{TextEdit, client_policy::CAPS_EDITOR_UNSENT_BYTES, limits};
use std::{collections::VecDeque, mem::size_of};

/// The longest text two keystrokes are joined into: the engine bounds the encoded edits of a
/// write, and a character can take several bytes there.
const JOINED_BYTES: usize = limits::EDITOR_EDIT_BYTES / 8;

/// The edits of one keystroke (or of a run of them typed while nothing could be sent), which the
/// engine takes whole.
#[derive(Debug, Clone)]
struct Batch {
    key: String,
    edits: Vec<TextEdit>,
    /// Sent at least once: what was sent is repeated as it was, or the engine refuses the key.
    attempted: bool,
}

/// One write to send.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Outgoing {
    pub base: String,
    pub edits: Vec<TextEdit>,
    pub key: String,
    /// Numbers the send, so that the failure of an earlier one is not taken for this one's.
    pub send: u64,
}

#[derive(Debug, Clone, Default)]
pub(super) struct WriteQueue {
    batches: VecDeque<Batch>,
    /// The revision the first batch was typed on. Only the acknowledgement of a batch of this
    /// queue moves it: what another writer makes meanwhile is not what was typed on.
    base: String,
    /// The disk revision the person had on screen at the last keystroke.
    seen_disk: String,
    sending: Option<u64>,
    /// A send got no answer it could use, and no batch has been taken since.
    unanswered: bool,
    sends: u64,
    bytes: usize,
}

fn weight(edits: &[TextEdit]) -> usize {
    edits
        .iter()
        .map(|edit| edit.text.len() + size_of::<TextEdit>())
        .sum()
}

/// `more` typed right after `last` as one edit of the text before both; `None` when they are not
/// plain characters one after the other. The cases are `contracts/vectors/editor.json`
/// (`unsentJoining`), which both clients pass.
fn joined(last: &[TextEdit], more: &[TextEdit]) -> Option<TextEdit> {
    let ([last], [more]) = (last, more) else {
        return None;
    };
    let caret = |edit: &TextEdit| edit.range.start == edit.range.end;
    let units = u32::try_from(last.text.encode_utf16().count()).unwrap_or(u32::MAX);
    let end = last.range.start.column.saturating_add(units);
    let follows = caret(last)
        && caret(more)
        && !last.text.contains(['\n', '\r'])
        && more.range.start.line == last.range.start.line
        && more.range.start.column == end
        && last.text.len() + more.text.len() <= JOINED_BYTES;
    follows.then(|| TextEdit {
        range: last.range.clone(),
        text: format!("{}{}", last.text, more.text),
    })
}

impl WriteQueue {
    pub fn is_empty(&self) -> bool {
        self.batches.is_empty()
    }

    pub fn is_sending(&self) -> bool {
        self.sending.is_some()
    }

    pub fn is_unanswered(&self) -> bool {
        self.unanswered
    }

    #[cfg(test)]
    pub fn on_its_way(&self) -> Option<(&str, u64)> {
        let send = self.sending?;
        self.batches.front().map(|batch| (batch.key.as_str(), send))
    }

    /// Whether as much waits as the client keeps: no more keystrokes are taken.
    pub fn is_full(&self) -> bool {
        self.bytes >= CAPS_EDITOR_UNSENT_BYTES
    }

    /// Takes a keystroke typed on the text of revision `base`, the disk being at `disk`. While
    /// nothing is being sent, characters typed one after the other are one batch, so an hour
    /// without the engine is not an hour of requests afterwards.
    pub fn push(&mut self, edits: &[TextEdit], base: &str, disk: &str) {
        if self.batches.is_empty() {
            base.clone_into(&mut self.base);
        }
        disk.clone_into(&mut self.seen_disk);
        if self.sending.is_none()
            && let Some(last) = self.batches.back_mut().filter(|last| !last.attempted)
            && let Some(edit) = joined(&last.edits, edits)
        {
            self.bytes -= weight(&last.edits);
            last.edits = vec![edit];
            self.bytes += weight(&last.edits);
            return;
        }
        self.bytes += weight(edits);
        self.batches.push_back(Batch {
            key: key(),
            edits: edits.to_vec(),
            attempted: false,
        });
    }

    /// The first batch to send, unless one is on its way already.
    pub fn send(&mut self) -> Option<Outgoing> {
        if self.sending.is_some() {
            return None;
        }
        let batch = self.batches.front_mut()?;
        batch.attempted = true;
        self.sends += 1;
        self.sending = Some(self.sends);
        Some(Outgoing {
            base: self.base.clone(),
            edits: batch.edits.clone(),
            key: batch.key.clone(),
            send: self.sends,
        })
    }

    /// The engine took the batch of `key`, which made `revision`. False when it is not the first
    /// one: an answer to an earlier send of a batch already taken.
    pub fn acknowledge(&mut self, key: &str, revision: &str) -> bool {
        if self.batches.front().is_none_or(|batch| batch.key != key) {
            return false;
        }
        let Some(batch) = self.batches.pop_front() else {
            return false;
        };
        self.bytes -= weight(&batch.edits);
        self.sending = None;
        self.unanswered = false;
        revision.clone_into(&mut self.base);
        true
    }

    /// The send numbered `send` got no answer it could use: the batch stays. False when it is not
    /// the one on its way.
    pub fn stopped(&mut self, send: u64) -> bool {
        let ours = self.sending == Some(send);
        if ours {
            self.sending = None;
            self.unanswered = true;
        }
        ours
    }

    /// Nothing is on its way any more: the connection it went by is gone.
    pub fn stop(&mut self) {
        self.sending = None;
    }

    /// Whether the person has not seen the disk version of a conflict that came after the last
    /// keystroke: what was typed before it is no answer to it.
    pub fn has_seen(&self, disk: &str) -> bool {
        self.seen_disk == disk
    }

    /// The person chose the draft over the disk version `disk`.
    pub fn saw(&mut self, disk: &str) {
        disk.clone_into(&mut self.seen_disk);
    }

    /// The engine will not take what waits.
    pub fn discard(&mut self) {
        self.batches.clear();
        self.sending = None;
        self.unanswered = false;
        self.bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::vector;

    #[test]
    fn keystrokes_that_wait_are_joined_as_the_other_client_joins_them() {
        let vector = vector("editor");
        let cases = vector["unsentJoining"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let edit =
                |key: &str| -> TextEdit { serde_json::from_value(case[key].clone()).unwrap() };
            let (mut waiting, typed) = (edit("waiting"), edit("typed"));
            let times = case["waitingTimes"].as_u64();
            if let Some(times) = times {
                waiting.text = waiting.text.repeat(usize::try_from(times).unwrap());
            }
            let mut queue = WriteQueue::default();
            queue.push(std::slice::from_ref(&waiting), "1", "1");
            queue.push(std::slice::from_ref(&typed), "1", "1");
            let held: Vec<_> = queue
                .batches
                .iter()
                .map(|batch| batch.edits.clone())
                .collect();
            let wanted = match case["joined"].as_str() {
                // A case that repeats the waiting text writes only what follows it.
                Some(text) => vec![vec![TextEdit {
                    range: waiting.range.clone(),
                    text: match times {
                        Some(_) => format!("{}{text}", waiting.text),
                        None => text.into(),
                    },
                }]],
                None => vec![vec![waiting], vec![typed]],
            };
            assert_eq!(held, wanted, "{}", case["name"]);
        }
    }
}
