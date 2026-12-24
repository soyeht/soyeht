//! The writes to a server that wait for the supervisor. With no link they cannot go out, so a
//! new change of a document takes the place of the ones still waiting: a change carries the whole
//! text, and no query is taken meanwhile that would need an earlier one. It gets a new operation
//! key, because the supervisor may hold a receipt for the old one with other bytes, and so it
//! goes out after the `didOpen` of its document; the writes of other documents keep their order
//! among themselves, and no document's text depends on another's. A server that is not ready is
//! written nothing: it only keeps which files are open.

use super::state::{OpenDocument, Server};
use serde_json::Value;
use soyeht_store::editor::EditorFile;
use uuid::Uuid;

impl Server {
    /// The operation key of the next write to the server. Keys sort in the order they were made,
    /// so the writes that are pending (`initialized`, `didOpen`, `didChange`) go out again in
    /// that order after a new link; the identifier after the count keeps the key unique.
    pub fn next_write_key(&mut self) -> String {
        self.writes_made = self.writes_made.saturating_add(1);
        format!("{:020}-{}", self.writes_made, Uuid::new_v4())
    }

    /// Adds `encoded`, the frame of `value`, to the pending writes and returns its operation key.
    /// When it changes a document and there is no `linked` supervisor, the pending changes of
    /// that document are dropped for it.
    pub(super) fn add_pending_write(
        &mut self,
        encoded: String,
        value: &Value,
        linked: bool,
    ) -> String {
        let operation_key = self.next_write_key();
        if let Some(uri) = soyeht_lsp::changed_document(value) {
            let writes = &mut self.pending_writes;
            self.pending_changes.retain(|key, changed| {
                let replaced = !linked && changed == uri;
                if replaced {
                    writes.remove(key);
                }
                // A change that was confirmed since is forgotten here.
                !replaced && writes.contains_key(key)
            });
            self.pending_changes
                .insert(operation_key.clone(), uri.to_owned());
        }
        self.pending_writes.insert(operation_key.clone(), encoded);
        operation_key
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

    /// The bytes of the pending writes, as they are held and stored.
    pub(super) fn pending_write_bytes(&self) -> usize {
        self.pending_writes.values().map(String::len).sum()
    }
}
