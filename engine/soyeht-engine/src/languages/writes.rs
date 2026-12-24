//! The writes to a server that wait for the supervisor.
//!
//! They go out one at a time, in the order they were made and in parts the supervisor takes: a
//! change carries the whole text of its document, and a process that is busy takes less than it is
//! given. A part has the key of its write and where it starts, and is confirmed only once the write is
//! over, so an engine that starts again sends the same parts and gets the receipts of the ones that
//! arrived.
//!
//! A new change of a document takes the place of one that has not begun to go out, when nothing was
//! asked after that one. With no link none can go out and no query is taken, so it takes the place
//! of all of them. It gets a new operation key, because the supervisor may hold a receipt for the old
//! one with other bytes, and so it goes out after the `didOpen` of its document; the writes of
//! other documents keep their order among themselves, and no document's text depends on another's.
//! A server that is not ready is written nothing: it only keeps which files are open.

use super::{
    parking, retry,
    runtime::{language, language_mut, required_instance},
    state::{OpenDocument, PENDING_WRITE_BYTES, Server},
};
use crate::{
    core::Core,
    errors::{self, Result},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Serialize, Serializer};
use serde_json::Value;
use sha2::{Digest, Sha256};
use soyeht_platform::log;
use soyeht_protocol::limits;
use soyeht_ptyd::wire::Request;
use soyeht_store::editor::EditorFile;
use std::collections::BTreeMap;
use uuid::Uuid;

/// How long a process may take nothing of what it is written before it counts as failed.
const STALLED_MS: i64 = 30_000;

/// How far the oldest pending write has gone.
#[derive(Clone, Debug, Default)]
pub(super) struct Sending {
    /// The key of the write, empty when none has begun.
    write: String,
    bytes: Vec<u8>,
    sent: usize,
    /// The keys of the parts the process took, to be confirmed when the write is over.
    taken: Vec<String>,
    stalled_since_ms: Option<i64>,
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

/// The key of the part of `write` that starts at `start`.
fn part_key(write: &str, start: usize) -> String {
    if start == 0 {
        write.to_owned()
    } else {
        format!("{write}:{start}")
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
            let last = self.pending_writes.keys().next_back().cloned();
            let begun = &self.sending.write;
            let writes = &mut self.pending_writes;
            self.pending_changes.retain(|key, changed| {
                let useless = !linked || last.as_ref() == Some(key);
                let replaced = useless && changed == uri && key != begun;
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

    /// Whether the supervisor must keep the receipt `operation_key`: a part of a write that is
    /// to be sent again under the same keys.
    pub(super) fn holds_receipt(&self, operation_key: &str) -> bool {
        let write = operation_key.split(':').next().unwrap_or(operation_key);
        self.pending_writes
            .get(write)
            .is_some_and(|bytes| !bytes.is_empty())
    }

    /// The receipts the supervisor may hold for the pending writes, for when they are dropped.
    pub(super) fn receipts(&self) -> Vec<String> {
        let mut receipts = self.sending.taken.clone();
        receipts.extend(self.next_part());
        receipts
    }

    pub(super) fn forget_writes(&mut self) {
        self.pending_writes.clear();
        self.pending_changes.clear();
        self.sending = Sending::default();
    }

    /// The key of the part that goes out next, or is on its way.
    fn next_part(&self) -> Option<String> {
        let write = self.pending_writes.keys().next()?;
        let begun = self.sending.write == *write;
        Some(part_key(write, if begun { self.sending.sent } else { 0 }))
    }

    /// The bytes of the part that goes out next.
    fn part_bytes(&mut self) -> Result<&[u8]> {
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
    fn part_taken(&mut self, part: &str, accepted: usize, now: i64) -> Result<(bool, Vec<String>)> {
        let attempted = self.part_bytes()?.len();
        if accepted > attempted {
            return Err(errors::ptyd_unavailable(
                "Language server input receipt exceeds the attempted bytes",
            ));
        }
        let sending = &mut self.sending;
        if accepted == 0 && attempted > 0 {
            // The process reads nothing now. The same part is sent again, so its receipt goes.
            let since = *sending.stalled_since_ms.get_or_insert(now);
            if now.saturating_sub(since) >= STALLED_MS {
                return Err(errors::ptyd_unavailable(
                    "Language server stopped reading its input",
                ));
            }
            return Ok((false, vec![part.to_owned()]));
        }
        sending.stalled_since_ms = None;
        sending.sent += accepted;
        sending.taken.push(part.to_owned());
        if sending.sent < sending.bytes.len() {
            return Ok((false, Vec::new()));
        }
        let over = std::mem::take(sending);
        self.pending_writes.remove(&over.write);
        Ok((true, over.taken))
    }
}

impl Core {
    /// Stores `value` as the server's next pending write (with the document it opens or changes,
    /// if it does) and sends it when the ones before it are over.
    pub(super) fn queue_language_write(
        &mut self,
        key: &str,
        value: &Value,
        document: Option<(&str, OpenDocument)>,
    ) -> Result<()> {
        let encoded = STANDARD.encode(soyeht_lsp::encode(value).map_err(errors::lsp)?);
        let linked = self.ptyd.is_some();
        let server = language_mut(&mut self.languages, key)?;
        server.add_pending_write(encoded, value, linked);
        if let Some((uri, document)) = document {
            server.documents.insert(uri.into(), document);
        }
        if !linked && server.pending_write_bytes() > PENDING_WRITE_BYTES {
            // The next link starts a server and tells it of the documents as they are then.
            log::event("engine.lsp_pending_writes_dropped", &[]);
            return self.restart_language_server(
                key,
                "Language server input outgrew its limit with no process supervisor",
            );
        }
        self.persist_language_server(key, Vec::new())?;
        self.resume_language_writes(key)
    }

    /// Sends the next part of the oldest pending write, unless it is on its way: the end of each
    /// part sends the one after it, and the tick asks again for one whose job ended without a
    /// receipt (its link was replaced meanwhile) or that the process did not take.
    pub(super) fn resume_language_writes(&mut self, key: &str) -> Result<()> {
        let Some(part) = language(&self.languages, key)?.next_part() else {
            return Ok(());
        };
        let job = format!("lsp-write:{key}:{part}");
        // With no link the write waits, pending: the tick sends it on the next one.
        if !self.background.accepts(&job) || self.ptyd.is_none() || self.hooks.hold_language_write()
        {
            return Ok(());
        }
        let instance_id = required_instance(language(&self.languages, key)?)?;
        let bytes = language_mut(&mut self.languages, key)?.part_bytes()?;
        let request = Request::Input {
            instance_id: instance_id.clone(),
            bytes: STANDARD.encode(bytes),
            operation_key: part.clone(),
            fingerprint: STANDARD.encode(Sha256::digest(bytes)),
        };
        let key = key.to_owned();
        self.start_input(job, &instance_id, request, move |core, accepted| {
            core.settle_language_write(&key, part, accepted);
            Ok(())
        })
    }

    /// Takes the receipt of a part under the lock. A server restarted meanwhile no longer holds
    /// the write, and its process is not the one the answer is about: the answer, a failure
    /// included, says nothing about the new one, and a receipt is only confirmed. A failure of a
    /// write the server still holds leaves it unavailable.
    pub(super) fn settle_language_write(
        &mut self,
        key: &str,
        part: String,
        accepted: Result<Option<usize>>,
    ) {
        let held = self
            .languages
            .get(key)
            .is_some_and(|server| server.next_part().as_ref() == Some(&part));
        if !held {
            if matches!(accepted, Ok(Some(_))) {
                self.confirm_language_writes(vec![part]);
            }
            return;
        }
        if let Err(error) = self.finish_language_write(key, &part, accepted) {
            return retry::failed(self, key, &error);
        }
        // It may have been the last write the server was kept for.
        parking::release_idle(self, key);
    }

    /// Goes on after the part `part` of a write the server holds, and makes the end of the
    /// write durable. The failure of a link that was replaced meanwhile changes nothing: the
    /// write stays pending.
    fn finish_language_write(
        &mut self,
        key: &str,
        part: &str,
        accepted: Result<Option<usize>>,
    ) -> Result<()> {
        let Some(accepted) = accepted? else {
            return Ok(());
        };
        let now = self.now_ms();
        let server = language_mut(&mut self.languages, key)?;
        let (over, receipts) = server.part_taken(part, accepted, now)?;
        if over {
            self.persist_language_server(key, Vec::new())?;
        }
        self.confirm_language_writes(receipts);
        if accepted == 0 && !over {
            // The tick asks again, so a process that reads nothing is not asked in a loop.
            return Ok(());
        }
        self.resume_language_writes(key)
    }

    /// Confirms the receipts of writes that will not be delivered. Nobody waits for it: an
    /// unconfirmed receipt is reconciled when the supervisor returns.
    pub(super) fn confirm_language_writes(&mut self, operation_keys: Vec<String>) {
        for operation_key in operation_keys {
            self.send_later(Request::ConfirmInput { operation_key });
        }
    }
}
