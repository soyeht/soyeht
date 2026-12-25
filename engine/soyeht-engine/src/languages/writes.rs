//! The writes to a server that wait for the supervisor.
//!
//! They go out one at a time, in the order they were made and in parts the supervisor takes: a
//! change carries the whole text of its document, and a process that is busy takes less than it is
//! given. A part has the key of its write, where it starts and how many times the process took
//! nothing there. It is confirmed only once the write is over, so an engine that starts again sends
//! the same parts and gets the receipts of the ones that arrived. A key is never used again after it
//! was confirmed: the supervisor would take the same part twice.
//!
//! A new change of a document takes the place of a pending one when only changes of documents
//! follow that one, so a request is answered about the text it was made for. With no link none can
//! go out and no query is taken, so it takes the place of all of them.
//! The oldest pending write always stays: a part of it may have gone out, from this engine or from
//! the one before, and the process waits for the rest. The new change gets a new operation key,
//! because the supervisor may hold a receipt for the old one with other bytes, and so it goes out
//! after the `didOpen` of its document; the writes of other documents keep their order among
//! themselves, and no document's text depends on another's.
//! A server that is not ready is written nothing: it only keeps which files are open.

use super::state::{OpenDocument, PENDING_WRITE_BYTES, Server};
use crate::errors::{self, Result};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Serialize, Serializer};
use serde_json::Value;
use soyeht_platform::log::streak::Streak;
use soyeht_protocol::limits;
use soyeht_store::editor::EditorFile;
use std::collections::BTreeMap;
use uuid::Uuid;

/// The wait after a process took nothing: 20 ms, twice as long each time up to this long.
const PACE_BASE_MS: i64 = 10;
const PACE_CAP_MS: i64 = 500;
/// How many times in a row a process may take nothing before it counts as failed: the waits between
/// them are together about 30 s. Tries are counted and not time, because no time passes for the
/// process while the link is gone, and an engine that starts again gets the same answers again first.
const STALLED_TRIES: u32 = 64;

/// How far the oldest pending write has gone.
#[derive(Clone, Debug)]
pub(super) struct Sending {
    /// The key of the write, empty when none has begun.
    write: String,
    bytes: Vec<u8>,
    sent: usize,
    /// The keys of the parts sent, to be confirmed when the write is over.
    taken: Vec<String>,
    /// The times in a row the process took nothing, and when it is tried again.
    nothing: Streak,
    next_try_ms: Option<i64>,
}

impl Default for Sending {
    fn default() -> Self {
        Self {
            write: String::new(),
            bytes: Vec::new(),
            sent: 0,
            taken: Vec::new(),
            nothing: Streak::retrying(PACE_BASE_MS, PACE_CAP_MS),
            next_try_ms: None,
        }
    }
}

/// Stores the pending writes, or, when they are together more than a checkpoint takes, only their
/// keys: see [`Server::lost_writes`].
pub(super) fn store<S: Serializer>(
    writes: &BTreeMap<String, String>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    if bytes_of(writes) <= PENDING_WRITE_BYTES {
        return writes.serialize(serializer);
    }
    serializer.collect_map(writes.keys().map(|key| (key, "")))
}

fn bytes_of(writes: &BTreeMap<String, String>) -> usize {
    writes.values().map(String::len).sum()
}

/// The key of the part of `write` that starts at `start`, of which the process took nothing `nothing`
/// times.
fn part_key(write: &str, start: usize, nothing: u32) -> String {
    match (start, nothing) {
        (0, 0) => write.to_owned(),
        (_, 0) => format!("{write}:{start}"),
        _ => format!("{write}:{start}:{nothing}"),
    }
}

impl Server {
    /// The operation key of the next write to the server. Keys sort in the order they were made,
    /// so the writes that are pending (`initialized`, `didOpen`, `didChange`) go out in that
    /// order; the identifier after the count keeps the key unique.
    pub fn next_write_key(&mut self) -> String {
        self.writes_made = self.writes_made.saturating_add(1);
        format!("{:020}-{}", self.writes_made, Uuid::new_v4())
    }

    /// Adds `encoded`, the frame of `value`, to the pending writes. When it changes a document,
    /// it takes the place of the pending changes of that document that are of no use any more.
    pub(super) fn add_pending_write(&mut self, encoded: String, value: &Value, linked: bool) {
        let operation_key = self.next_write_key();
        if let Some(uri) = soyeht_lsp::changed_document(value) {
            let oldest = self.pending_writes.keys().next().cloned();
            let changes = &self.pending_changes;
            let mut writes = self.pending_writes.keys().rev();
            let last_other = writes.find(|key| !changes.contains_key(*key)).cloned();
            let writes = &mut self.pending_writes;
            self.pending_changes.retain(|key, changed| {
                let useless = !linked || last_other.as_ref().is_none_or(|other| key > other);
                let replaced = useless && changed == uri && oldest.as_ref() != Some(key);
                if replaced {
                    writes.remove(key);
                }
                // A change that was confirmed since is forgotten here.
                !replaced && writes.contains_key(key)
            });
            self.pending_changes
                .insert(operation_key.clone(), uri.to_owned());
        }
        self.pending_writes.insert(operation_key, encoded);
    }

    /// Notes that `file` is open, for a server that is not ready, and says whether that is new and so
    /// to be stored. The server is told the text the file has when it becomes ready: the revisions
    /// until then, one for each key, are nothing to note.
    pub(super) fn keep_for_ready(&mut self, uri: String, file: &EditorFile) -> bool {
        let known = self.documents.get(&uri);
        if known.is_some_and(|document| document.file_id == file.file_id) {
            return false;
        }
        let document = OpenDocument {
            file_id: file.file_id.clone(),
            revision: file.revision,
            generation: known.map_or(0, |document| document.generation),
        };
        self.documents.insert(uri, document);
        true
    }

    /// Whether something waits on the process: a write the supervisor has not confirmed, or a
    /// request not answered yet. An answered request stays in `requests` as a cache.
    pub fn has_pending_work(&self) -> bool {
        !self.pending_writes.is_empty()
            || self
                .requests
                .keys()
                .any(|context| !self.completed.contains_key(context))
    }

    /// The bytes of the pending writes, as they are held and stored.
    pub(super) fn pending_write_bytes(&self) -> usize {
        bytes_of(&self.pending_writes)
    }

    /// Whether the store kept that writes were pending but not what they were. The process may
    /// hold a part of one, so it cannot be written to again.
    pub(super) fn lost_writes(&self) -> bool {
        self.pending_writes.values().any(String::is_empty)
    }

    /// Notes the receipt `operation_key`, which the supervisor holds, when it is of a part of a
    /// write that is to be sent again under the same keys, and says whether it is.
    pub(super) fn keeps_receipt(&mut self, operation_key: &str) -> bool {
        let write = operation_key.split(':').next().unwrap_or(operation_key);
        let pending = self.pending_writes.get(write);
        let kept = pending.is_some_and(|bytes| !bytes.is_empty());
        if kept {
            self.held_receipts.insert(operation_key.to_owned());
        }
        kept
    }

    /// The receipts the supervisor may hold for the pending writes, for when they are dropped: of
    /// this engine, and of the one before, which sent parts this one has not come to.
    pub(super) fn receipts(&self) -> Vec<String> {
        let mut receipts = self.held_receipts.clone();
        receipts.extend(self.sending.taken.iter().cloned());
        receipts.extend(self.next_part());
        receipts.into_iter().collect()
    }

    pub(super) fn forget_writes(&mut self) {
        self.held_receipts.clear();
        self.pending_writes.clear();
        self.pending_changes.clear();
        self.sending = Sending::default();
    }

    /// The key of the part that goes out next, or is on its way.
    pub(super) fn next_part(&self) -> Option<String> {
        let write = self.pending_writes.keys().next()?;
        if self.sending.write != *write {
            return Some(part_key(write, 0, 0));
        }
        let nothing = self.sending.nothing.attempts();
        Some(part_key(write, self.sending.sent, nothing))
    }

    /// When a process that took nothing is tried again; `None` when nothing has to be waited for.
    pub(super) fn write_due_ms(&self, now: i64) -> Option<i64> {
        let due = self.sending.next_try_ms?;
        // A wait longer than the longest is of a clock that went back.
        (now < due && due - now <= PACE_CAP_MS).then_some(due)
    }

    /// The bytes of the part that goes out next.
    pub(super) fn part_bytes(&mut self) -> Result<&[u8]> {
        if let Some((write, encoded)) = self.pending_writes.first_key_value()
            && self.sending.write != *write
        {
            let bytes = STANDARD
                .decode(encoded)
                .map_err(|_| errors::internal("Stored language server write is invalid"))?;
            self.sending = Sending {
                write: write.clone(),
                bytes,
                ..Sending::default()
            };
        }
        let rest = &self.sending.bytes[self.sending.sent..];
        Ok(&rest[..rest.len().min(limits::TERMINAL_PAYLOAD_BYTES)])
    }

    /// Takes the receipt of the part `part` and says which receipts can be confirmed. The ones of
    /// a write that is over come with `true`.
    pub(super) fn part_taken(
        &mut self,
        part: &str,
        accepted: usize,
        now: i64,
    ) -> Result<(bool, Vec<String>)> {
        let attempted = self.part_bytes()?.len();
        if accepted > attempted {
            return Err(errors::ptyd_unavailable(
                "Language server input receipt exceeds the attempted bytes",
            ));
        }
        let sending = &mut self.sending;
        sending.taken.push(part.to_owned());
        if accepted == 0 && attempted > 0 {
            // The process reads nothing now. What it did not take goes again, under another key.
            sending.nothing.fail("nothing");
            if sending.nothing.attempts() >= STALLED_TRIES {
                return Err(errors::lsp(soyeht_lsp::Error::Stalled));
            }
            sending.next_try_ms = Some(now.saturating_add(sending.nothing.next_delay_ms()));
            return Ok((false, Vec::new()));
        }
        sending.nothing.succeed();
        sending.next_try_ms = None;
        sending.sent += accepted;
        if sending.sent < sending.bytes.len() {
            return Ok((false, Vec::new()));
        }
        let over = std::mem::take(sending);
        self.pending_writes.remove(&over.write);
        self.held_receipts.retain(|held| !over.taken.contains(held));
        Ok((true, over.taken))
    }
}
