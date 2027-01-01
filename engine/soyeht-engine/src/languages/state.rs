use crate::{errors, errors::Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use soyeht_lsp::{Client, Decoder, PositionValue, RequestKind};
use soyeht_platform::log::streak::Streak;
use soyeht_protocol::{EditorLanguage, FileAuthor, FileDiagnostic, LspServerStatus, LspState};
use soyeht_ptyd::wire::{Instance, Spawn};
use soyeht_store::languages::LanguageServerCheckpoint;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use uuid::Uuid;

const COMPLETED_LIMIT: usize = 128;
const REQUEST_LIMIT: usize = 128;
/// The pending writes of one server that are stored, and that wait with no supervisor: half of
/// what the store takes for its checkpoint.
pub(super) const PENDING_WRITE_BYTES: usize = soyeht_protocol::limits::JSON_BYTES / 2;
/// How long an unanswered LSP request may wait before the engine gives up on it: longer than a
/// server takes to read a large project, during which some answer nothing.
pub(super) const REQUEST_TIMEOUT_MS: i64 = 120_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenDocument {
    pub file_id: String,
    /// What the server was told; for one that is not ready, the revision the file was noted at.
    pub revision: u64,
    pub generation: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Server {
    pub workspace_id: String,
    pub root: String,
    pub language: EditorLanguage,
    /// Whether the person trusts the folder: a server of a trusted folder starts with every
    /// feature, and one of any other folder starts in its safe mode or does not start (ADR 0150).
    /// A checkpoint that does not say it is restricted.
    #[serde(default)]
    pub trusted: bool,
    /// Whether `trusted` was recorded by an engine that knows project trust. A checkpoint of an
    /// earlier engine has no answer: its process may have been started with the folder's own
    /// tsserver and plugins, so it is closed and started again once.
    #[serde(default)]
    pub trust_recorded: bool,
    pub generation: u32,
    pub instance_key: String,
    pub instance_id: Option<String>,
    pub supervisor_id: Option<String>,
    pub next_seq: u64,
    pub state: LspState,
    pub detail: Option<String>,
    pub client: Client,
    pub decoder: Decoder,
    pub documents: BTreeMap<String, OpenDocument>,
    pub diagnostics: BTreeMap<String, Vec<FileDiagnostic>>,
    #[serde(serialize_with = "super::writes::store")]
    pub pending_writes: BTreeMap<String, String>,
    #[serde(skip)]
    pub(super) sending: super::writes::Sending,
    /// The pending writes that change a document, by operation key, with the document's URI.
    #[serde(default)]
    pub pending_changes: BTreeMap<String, String>,
    #[serde(default)]
    pub requests: BTreeMap<String, Query>,
    pub completed: BTreeMap<String, Completed>,
    #[serde(default)]
    pub completed_order: VecDeque<String>,
    /// The writes made so far, which orders `pending_writes` by creation (see `next_write_key`).
    #[serde(default)]
    pub writes_made: u64,
    /// When the running server was first found with nothing that needs it, by the engine's
    /// clock. Not stored: after a restart of the engine nothing is warm.
    #[serde(skip)]
    pub idle_since_ms: Option<i64>,
    /// The receipts the supervisor of this link held for the pending writes when it was made.
    #[serde(skip)]
    pub(super) held_receipts: BTreeSet<String>,
    /// The messages of this process that were passed over, for the log: once for each run of the
    /// same kind, and not again when a good message came in between, which would be a line for each.
    #[serde(skip, default = "Streak::once")]
    pub(super) skipped: Streak,
    /// For each file, how many of its diagnostics were too many and how many could not be read, as
    /// the log has it. At most one entry for each file of `diagnostics`: they go together.
    #[serde(skip)]
    pub(super) lost_diagnostics: BTreeMap<String, (usize, usize)>,
    /// When each in-flight LSP request (by context, or `"initialize"`) was sent, by the engine's
    /// clock. Not stored: an adopted process seeds deadlines on reconciliation.
    #[serde(skip)]
    pub(super) request_sent_ms: BTreeMap<String, i64>,
    /// Set only in the store: the checkpoint was too large, and is without what the server said.
    #[serde(default)]
    pub(super) cut: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Query {
    pub kind: RequestKind,
    pub file_id: String,
    pub revision: u64,
    pub uri: String,
    pub position: Option<PositionValue>,
    #[serde(default)]
    pub mutation: Option<MutationIntent>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MutationIntent {
    pub scope: String,
    pub key: String,
    pub fingerprint: String,
    pub author: FileAuthor,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Completed {
    pub kind: RequestKind,
    pub result: Value,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub transient: bool,
    #[serde(default)]
    pub public_result: Option<Value>,
}

#[derive(Default)]
pub struct Service {
    servers: BTreeMap<String, Server>,
    pub(super) retries: super::retry::Retries,
}

impl Server {
    pub fn new(workspace_id: &str, root: &str, language: EditorLanguage) -> Result<Self> {
        if soyeht_lsp::config(&language).is_none() {
            return Err(errors::invalid("File language has no language server"));
        }
        Ok(Self {
            workspace_id: workspace_id.into(),
            root: root.into(),
            language,
            trusted: false,
            trust_recorded: false,
            generation: 1,
            instance_key: Uuid::new_v4().to_string(),
            instance_id: None,
            supervisor_id: None,
            next_seq: 0,
            state: LspState::Starting,
            detail: None,
            client: Client::default(),
            decoder: Decoder::default(),
            documents: BTreeMap::new(),
            diagnostics: BTreeMap::new(),
            pending_writes: BTreeMap::new(),
            sending: super::writes::Sending::default(),
            pending_changes: BTreeMap::new(),
            requests: BTreeMap::new(),
            completed: BTreeMap::new(),
            completed_order: VecDeque::new(),
            writes_made: 0,
            idle_since_ms: None,
            held_receipts: BTreeSet::new(),
            skipped: Streak::once(),
            lost_diagnostics: BTreeMap::new(),
            request_sent_ms: BTreeMap::new(),
            cut: false,
        })
    }

    /// Takes the process `instance` as the server's, if it was started as `expected`.
    pub fn adopt(&mut self, instance: &Instance, expected: &Spawn) -> Result<()> {
        if instance.spawn != *expected {
            return Err(errors::ptyd_unavailable(
                "Language server identity does not match its checkpoint",
            ));
        }
        self.instance_id = Some(instance.instance_id.clone());
        self.supervisor_id = Some(instance.supervisor_id.clone());
        Ok(())
    }

    pub fn restart(&mut self, detail: &str) -> Result<()> {
        self.generation = self
            .generation
            .checked_add(1)
            .ok_or_else(|| errors::internal("Language server generation exhausted"))?;
        self.instance_key = Uuid::new_v4().to_string();
        self.instance_id = None;
        self.supervisor_id = None;
        self.idle_since_ms = None;
        self.next_seq = 0;
        self.state = LspState::Restarting;
        self.detail = Some(detail.into());
        self.client = Client::default();
        self.decoder = Decoder::default();
        self.request_sent_ms.clear();
        self.cut = false;
        self.skipped.succeed();
        self.drop_completed(|_| true);
        self.forget_writes();
        if let Some(reason) = self.refusal() {
            self.state = LspState::Restricted;
            self.detail = Some(reason.into());
        }
        Ok(())
    }

    /// Drops the requests with no answer yet that `unwanted` picks, and returns their contexts,
    /// for their waiters to be told.
    pub fn drop_unanswered(&mut self, unwanted: impl Fn(&Query) -> bool) -> Vec<String> {
        let dropped: Vec<_> = self
            .requests
            .iter()
            .filter(|(context, query)| !self.completed.contains_key(*context) && unwanted(query))
            .map(|(context, _)| context.clone())
            .collect();
        self.requests
            .retain(|context, _| !dropped.contains(context));
        for context in &dropped {
            self.client.forget_context(context);
            self.request_sent_ms.remove(context);
        }
        dropped
    }

    /// Forgets the kept answers whose query `stale` picks, and says whether there were any.
    pub(super) fn drop_completed(&mut self, stale: impl Fn(&Query) -> bool) -> bool {
        let before = self.completed.len();
        let requests = &mut self.requests;
        self.completed.retain(|context, _| {
            let keep = requests.get(context).is_some_and(|query| !stale(query));
            if !keep {
                requests.remove(context);
            }
            keep
        });
        if self.completed.len() == before {
            return false;
        }
        self.completed_order
            .retain(|context| self.completed.contains_key(context));
        true
    }

    pub(super) fn note_request_sent(&mut self, context: &str, now_ms: i64) {
        self.request_sent_ms.insert(context.to_owned(), now_ms);
    }

    pub(super) fn next_request_timeout_ms(&self) -> Option<i64> {
        self.request_sent_ms
            .values()
            .min()
            .map(|sent| sent.saturating_add(REQUEST_TIMEOUT_MS))
    }

    /// Seeds deadlines for in-flight requests of an adopted process after an engine restart.
    pub(super) fn seed_request_timeouts(&mut self, now_ms: i64) {
        if self.state != LspState::Ready && self.client.has_context("initialize") {
            self.request_sent_ms
                .entry("initialize".into())
                .or_insert(now_ms);
        }
        for context in self.requests.keys() {
            if !self.completed.contains_key(context) && self.client.has_context(context) {
                self.request_sent_ms
                    .entry(context.clone())
                    .or_insert(now_ms);
            }
        }
    }

    /// Gives up on requests that have waited past `REQUEST_TIMEOUT_MS`, freeing their client
    /// slots. Returns whether `initialize` timed out and the expired request contexts.
    pub(super) fn expire_requests(&mut self, now_ms: i64) -> (bool, Vec<String>) {
        let init_expired = self.state != LspState::Ready
            && self
                .request_sent_ms
                .get("initialize")
                .is_some_and(|sent| now_ms.saturating_sub(*sent) >= REQUEST_TIMEOUT_MS);
        if init_expired {
            self.request_sent_ms.remove("initialize");
            self.client.forget_context("initialize");
            return (true, Vec::new());
        }
        let expired: Vec<_> = self
            .request_sent_ms
            .iter()
            .filter(|(context, sent)| {
                context.as_str() != "initialize"
                    && now_ms.saturating_sub(**sent) >= REQUEST_TIMEOUT_MS
            })
            .map(|(context, _)| context.clone())
            .collect();
        for context in &expired {
            self.request_sent_ms.remove(context);
            self.requests.remove(context);
            self.client.forget_context(context);
        }
        (false, expired)
    }

    pub fn status(&self) -> LspServerStatus {
        LspServerStatus {
            language: self.language.clone(),
            state: self.state.clone(),
            generation: self.generation,
            detail: self.detail.clone(),
            safe_mode: (!self.trusted && self.refusal().is_none()).then_some(true),
        }
    }

    pub fn queue(&mut self, context: &str, query: Query) -> Result<Option<Value>> {
        if let Some(existing) = self.requests.get(context) {
            if existing != &query {
                return Err(errors::internal("Language request context collided"));
            }
        } else {
            self.make_request_room()?;
            self.requests.insert(context.into(), query);
        }
        if self.completed.contains_key(context)
            || self.state != LspState::Ready
            || self.client.has_context(context)
        {
            return Ok(None);
        }
        let query = self
            .requests
            .get(context)
            .cloned()
            .ok_or_else(|| errors::internal("Language request disappeared"))?;
        let value = match query.kind {
            RequestKind::Symbols => self.client.symbols(&query.uri, context),
            RequestKind::Definition => {
                self.client
                    .definition(&query.uri, required_position(&query)?, context)
            }
            RequestKind::References => {
                self.client
                    .references(&query.uri, required_position(&query)?, context)
            }
            RequestKind::Formatting => self.client.formatting(&query.uri, context),
            RequestKind::Initialize | RequestKind::Shutdown => {
                return Err(errors::internal("Invalid queued language request"));
            }
        }
        .map_err(errors::lsp)?;
        Ok(Some(value))
    }

    pub fn waiting_contexts(&self) -> Vec<String> {
        self.requests
            .keys()
            .filter(|context| {
                !self.completed.contains_key(*context) && !self.client.has_context(context)
            })
            .cloned()
            .collect()
    }

    pub fn retain_current_revision(&mut self, file_id: &str, revision: u64) -> Vec<String> {
        let changed = self
            .documents
            .values()
            .any(|document| document.file_id == file_id && document.revision != revision);
        let stale: Vec<_> = self
            .requests
            .iter()
            .filter(|(_, query)| query.file_id == file_id && query.revision != revision)
            .map(|(context, _)| context.clone())
            .collect();
        self.requests.retain(|context, _| !stale.contains(context));
        for context in &stale {
            self.client.forget_context(context);
            self.request_sent_ms.remove(context);
        }
        self.completed
            .retain(|context, _| self.requests.contains_key(context));
        self.completed_order
            .retain(|context| self.completed.contains_key(context));
        if changed {
            self.forget_diagnostics(file_id);
            self.drop_completed(|query| is_cross_file(query.kind));
        }
        stale
    }

    pub(super) fn needs_initialize(&self) -> bool {
        self.state != LspState::Ready && !self.client.has_context("initialize")
    }

    pub(super) fn retain_open(&mut self, open: &BTreeSet<String>) {
        self.documents
            .retain(|_, document| open.contains(&document.file_id));
        self.diagnostics.retain(|file_id, _| open.contains(file_id));
        self.lost_diagnostics
            .retain(|file_id, _| open.contains(file_id));
    }

    pub(super) fn forget_diagnostics(&mut self, file_id: &str) -> bool {
        let removed = self.diagnostics.remove(file_id).is_some();
        self.lost_diagnostics.remove(file_id);
        removed
    }

    pub fn query(&self, context: &str) -> Option<&Query> {
        self.requests.get(context)
    }

    pub fn completed(&self, context: &str) -> Option<&Completed> {
        self.completed.get(context)
    }

    pub fn set_public_result(&mut self, context: &str, result: Option<Value>) -> Result<()> {
        let completed = self
            .completed
            .get_mut(context)
            .ok_or_else(|| errors::internal("Language response disappeared"))?;
        completed.public_result = result;
        Ok(())
    }

    pub fn completed_contexts(&self) -> Vec<String> {
        self.completed.keys().cloned().collect()
    }

    pub fn remove_request(&mut self, context: &str) {
        self.requests.remove(context);
        self.completed.remove(context);
        self.completed_order.retain(|item| item != context);
        self.client.forget_context(context);
        self.request_sent_ms.remove(context);
    }

    pub(super) fn save_completed(
        &mut self,
        context: String,
        kind: RequestKind,
        result: Value,
        error: Option<String>,
        transient: bool,
    ) {
        self.request_sent_ms.remove(&context);
        if self
            .completed
            .insert(
                context.clone(),
                Completed {
                    kind,
                    result,
                    error,
                    transient,
                    public_result: None,
                },
            )
            .is_none()
        {
            self.completed_order.push_back(context);
        }
        while self.completed_order.len() > COMPLETED_LIMIT {
            if let Some(oldest) = self.completed_order.pop_front() {
                self.completed.remove(&oldest);
                self.requests.remove(&oldest);
            }
        }
    }

    fn make_request_room(&mut self) -> Result<()> {
        while self.requests.len() >= REQUEST_LIMIT {
            let oldest = self
                .completed_order
                .pop_front()
                .ok_or_else(|| errors::pane_busy("Language request limit reached"))?;
            self.completed.remove(&oldest);
            self.requests.remove(&oldest);
        }
        Ok(())
    }

    fn normalize_cache(&mut self) {
        self.completed
            .retain(|context, _| self.requests.contains_key(context));
        self.completed_order
            .retain(|context| self.completed.contains_key(context));
        for context in self.completed.keys() {
            if !self.completed_order.contains(context) {
                self.completed_order.push_back(context.clone());
            }
        }
        while self.completed_order.len() > COMPLETED_LIMIT {
            if let Some(oldest) = self.completed_order.pop_front() {
                self.completed.remove(&oldest);
                self.requests.remove(&oldest);
            }
        }
    }
}

/// Whether the answer tells places in other files, which a change there makes wrong.
pub(super) fn is_cross_file(kind: RequestKind) -> bool {
    matches!(kind, RequestKind::Definition | RequestKind::References)
}

fn required_position(query: &Query) -> Result<PositionValue> {
    query
        .position
        .ok_or_else(|| errors::internal("Language request has no position"))
}

impl Service {
    pub fn restore(checkpoints: Vec<LanguageServerCheckpoint>) -> Result<Self> {
        let mut service = Self::default();
        for checkpoint in checkpoints {
            let mut server: Server = serde_json::from_value(checkpoint.payload)
                .map_err(|_| errors::internal("Stored language server checkpoint is invalid"))?;
            if server.workspace_id != checkpoint.workspace_id
                || server.language != checkpoint.language
                || soyeht_lsp::config(&server.language).is_none()
            {
                return Err(errors::internal(
                    "Stored language server identity is invalid",
                ));
            }
            server.normalize_cache();
            let key = key(&server.workspace_id, &server.language)?;
            if service.servers.insert(key, server).is_some() {
                return Err(errors::internal(
                    "Stored language server identity is duplicated",
                ));
            }
        }
        Ok(service)
    }

    pub fn insert(&mut self, server: Server) -> Result<String> {
        let key = key(&server.workspace_id, &server.language)?;
        if self.servers.insert(key.clone(), server).is_some() {
            return Err(errors::internal("Language server already exists"));
        }
        Ok(key)
    }

    pub fn key(workspace_id: &str, language: &EditorLanguage) -> Result<String> {
        key(workspace_id, language)
    }

    pub fn get(&self, key: &str) -> Option<&Server> {
        self.servers.get(key)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Server> {
        self.servers.get_mut(key)
    }

    pub fn values(&self) -> impl Iterator<Item = &Server> {
        self.servers.values()
    }

    pub fn keys(&self) -> Vec<String> {
        self.servers.keys().cloned().collect()
    }

    /// Whether the supervisor of a new link must keep the receipt `operation_key` it holds. A server
    /// that has it for a pending write notes it, to confirm it if the write is dropped.
    pub fn keeps_receipt(&mut self, operation_key: &str) -> bool {
        self.servers
            .values_mut()
            .any(|server| server.keeps_receipt(operation_key))
    }

    pub fn checkpoint(&self, key: &str) -> Result<LanguageServerCheckpoint> {
        let server = self
            .get(key)
            .ok_or_else(|| errors::internal("Language server disappeared"))?;
        Ok(LanguageServerCheckpoint {
            workspace_id: server.workspace_id.clone(),
            language: server.language.clone(),
            payload: super::checkpoint::payload(server)?,
        })
    }
}

fn key(workspace_id: &str, language: &EditorLanguage) -> Result<String> {
    let language = serde_json::to_value(language)
        .map_err(|_| errors::internal("Language server identity serialization failed"))?;
    let language = language
        .as_str()
        .ok_or_else(|| errors::internal("Language server identity is invalid"))?;
    Ok(format!("{workspace_id}:{language}"))
}

#[cfg(test)]
mod tests;
