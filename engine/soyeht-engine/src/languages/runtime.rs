use super::{
    Server, Service, incoming::diagnostic_events, parking, retry, state::PENDING_WRITE_BYTES,
};
use crate::{
    core::Core,
    errors::{self, Result},
    model,
    ports::StorePort,
    process_start::Started,
    project_trust::project_trusted,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use soyeht_platform::log;
use soyeht_protocol::{LspStatusParams, LspStatusResult};
use soyeht_ptyd::wire::{Instance, Request};
use soyeht_store::editor::EditorFile;
use std::{collections::BTreeSet, path::Path};
use uuid::Uuid;

impl Core {
    pub(crate) fn ensure_language_server(&mut self, file: &EditorFile) -> Result<String> {
        let workspace = model::workspace(&self.store, &file.workspace_id)?;
        let key = Service::key(&file.workspace_id, &file.language)?;
        let trusted = project_trusted(&self.store, &workspace.path)?;
        if self.languages.get(&key).is_none() {
            // The canonical folder is the working directory: a link that is swapped afterwards
            // does not move the server to another folder.
            let root = crate::project_trust::root_of(&workspace.path);
            let server =
                Server::new(&file.workspace_id, &root, file.language.clone())?.with_trust(trusted);
            self.languages.insert(server)?;
            self.persist_language_server(&key, Vec::new())?;
        } else {
            self.follow_language_trust(&key, None)?;
        }
        let server = language(&self.languages, &key)?;
        if server.instance_id.is_none() && server.refusal().is_none() {
            self.spawn_language_server(&key)?;
        }
        self.sync_language_document(&key, file)?;
        Ok(key)
    }

    pub(crate) fn track_language_file(&mut self, file: &EditorFile) {
        if soyeht_lsp::config(&file.language).is_none() {
            return;
        }
        // A file whose pane closed (its last save lands later) is still sent to a server that
        // runs, and never brings back one that does not.
        let running = Service::key(&file.workspace_id, &file.language).is_ok_and(|key| {
            self.languages
                .get(&key)
                .is_some_and(|server| server.instance_id.is_some())
        });
        if !running && !parking::is_open(self, &file.file_id) {
            return;
        }
        if let Err(error) = self.ensure_language_server(file) {
            if matches!(error, errors::Error::FileTooLarge(_)) {
                // Not a failure of the server: a request about the file says it.
                return;
            }
            match Service::key(&file.workspace_id, &file.language) {
                Ok(key) if self.languages.get(&key).is_some() => retry::failed(self, &key, &error),
                _ => log::failure("engine.lsp_failed", &error),
            }
        }
    }

    pub fn lsp_status(&mut self, params: &Value) -> Result<Value> {
        let request: LspStatusParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid language server status parameters"))?;
        let files: Vec<_> = self
            .store
            .editor_files()
            .map_err(errors::storage)?
            .into_iter()
            .filter(|file| status_file_matches(file, &request, &self.panes))
            .collect();
        for file in files {
            self.track_language_file(&file);
        }
        let servers = self
            .languages
            .values()
            .filter(|server| {
                request
                    .workspace_id
                    .as_ref()
                    .is_none_or(|value| *value == server.workspace_id)
                    && request
                        .language
                        .as_ref()
                        .is_none_or(|value| *value == server.language)
            })
            .map(Server::status)
            .collect();
        serde_json::to_value(LspStatusResult { servers })
            .map_err(|_| errors::internal("Language server status serialization failed"))
    }

    pub(crate) fn send_language_value(&mut self, key: &str, value: &Value) -> Result<()> {
        self.queue_language_write(key, value, None)
    }

    /// Stores `value` as the server's next pending write (with the document it opens or changes,
    /// if it does) and sends it when the ones before it are over.
    fn queue_language_write(
        &mut self,
        key: &str,
        value: &Value,
        document: Option<(&str, super::state::OpenDocument)>,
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

    pub(crate) fn poll_language_server(&mut self, key: &str) -> Result<()> {
        let (instance_id, from_seq) = {
            let server = language(&self.languages, key)?;
            (required_instance(server)?, server.next_seq)
        };
        // The read waits for the supervisor off the lock (ADR 0119): with none ready the server
        // waits for the next tick.
        let owner = crate::read_ahead::language(key);
        let Some(read) = self.take_read(&owner, &instance_id, from_seq, false)? else {
            return Ok(());
        };
        let output = read.output;
        if output.gap.is_some() {
            return retry::ended(self, key, "output_lost", "Language server output was lost");
        }
        let bytes = STANDARD
            .decode(&output.bytes)
            .map_err(|_| errors::ptyd_unavailable("Invalid language server output encoding"))?;
        // The next read starts while the rest of the poll runs, unless the supervisor says when
        // there is output: then the notice that marks the process starts it.
        if !self.watch.is_active() {
            self.start_read(&owner, &instance_id, output.next_seq, false)?;
        }
        if output.next_seq == from_seq && bytes.is_empty() && !output.exited {
            return Ok(());
        }
        let was_ready = language(&self.languages, key)?.state == soyeht_protocol::LspState::Ready;
        let updates = language_mut(&mut self.languages, key)?.accept(&bytes)?;
        language_mut(&mut self.languages, key)?.next_seq = output.next_seq;
        let events = diagnostic_events(updates);
        self.persist_language_server(key, events)?;
        // Nobody waits for it: the supervisor keeps the output a little longer if it fails.
        self.send_later(Request::Ack {
            instance_id,
            seq: output.next_seq,
        });
        self.publish_language_completions(key)?;
        if output.exited {
            return retry::ended(self, key, "exited", "Language server exited");
        }
        let became_ready =
            !was_ready && language(&self.languages, key)?.state == soyeht_protocol::LspState::Ready;
        if became_ready {
            let now = self.now_ms();
            self.languages.retries.ready(key, now);
            self.activate_language_server(key)?;
        }
        // The output may have answered the last request the server was kept for.
        parking::release_idle(self, key);
        Ok(())
    }

    pub(crate) fn reconcile_language_servers(&mut self, instances: &[Instance]) -> Result<()> {
        for key in self.languages.keys() {
            let instance_key = language(&self.languages, &key)?.instance_key.clone();
            let existing = instances.iter().find(|instance| {
                instance.spawn.instance_key == instance_key
                    && !instance.closed
                    && instance.exit_code.is_none()
            });
            if self.follow_language_trust(&key, existing)? {
                // A new trust: the old process is closed, and a server an editor needs starts again.
                if parking::requires_process(self, &key)?
                    && language(&self.languages, &key)?.refusal().is_none()
                    && let Err(error) = self.spawn_language_server(&key)
                {
                    retry::failed(self, &key, &error);
                }
                continue;
            }
            let held = existing.map(|instance| instance.instance_id.clone());
            // A server in its grace keeps its process over a new link; after a restart of the
            // engine nothing is warm, and an idle one is parked at once.
            let warm = held.is_some() && language(&self.languages, &key)?.idle_since_ms.is_some();
            if !warm && parking::park_if_idle(self, &key, held.clone())? {
                continue;
            }
            if language(&self.languages, &key)?.refusal().is_some() {
                parking::park(self, &key, held)?;
                continue;
            }
            // A server that cannot start the way its folder's trust asks (no installed
            // tsserver.js, no program outside the folder) is left unavailable, with its process
            // closed; it must not drop the link to the supervisor. What it starts as is worked
            // out once here and used for the adoption.
            let launch = match self.language_launch(&key) {
                Ok(launch) => launch,
                Err(error) => {
                    if let Some(instance) = existing {
                        self.close_process(&instance.instance_id);
                    }
                    retry::failed(self, &key, &error);
                    continue;
                }
            };
            let server = language(&self.languages, &key)?;
            if server.lost_writes() || server.cut {
                // Only a write the engine had not finished is lost, and the process may hold a part
                // of it, or a part of what the process said (`checkpoint.rs`): a new one is told the
                // text the files have now.
                if let Err(error) =
                    self.restart_language_server(&key, "Language server input was interrupted")
                {
                    self.leave_language_server_unavailable(&key, error)?;
                }
                continue;
            }
            if let Some(instance) = existing {
                if let Err(error) =
                    language_mut(&mut self.languages, &key)?.adopt(instance, &launch.spawn)
                {
                    // Started under another identity (another search path, say): it is not
                    // this engine's to keep, and the link to the supervisor stays.
                    log::failure("engine.lsp_not_adopted", &error);
                    self.close_process(&instance.instance_id);
                    if let Err(error) =
                        self.restart_language_server(&key, "Language server process was replaced")
                    {
                        self.leave_language_server_unavailable(&key, error)?;
                    }
                    continue;
                }
                if language(&self.languages, &key)?.needs_initialize() {
                    self.send_language_initialize(&key, launch.options.as_ref())?;
                } else {
                    let now = self.now_ms();
                    language_mut(&mut self.languages, &key)?.seed_request_timeouts(now);
                    self.persist_language_server(&key, Vec::new())?;
                    self.resume_language_writes(&key)?;
                }
                self.publish_language_completions(&key)?;
                parking::release_idle(self, &key);
            } else if language(&self.languages, &key)?.instance_id.is_none()
                && !instances
                    .iter()
                    .any(|instance| instance.spawn.instance_key == instance_key)
            {
                // Never started (there was no link), or waiting to be: nothing was lost.
                if let Err(error) = self.spawn_language_server(&key) {
                    retry::failed(self, &key, &error);
                }
            } else if let Err(error) =
                self.restart_language_server(&key, "Language server process was lost")
            {
                self.leave_language_server_unavailable(&key, error)?;
            }
        }
        Ok(())
    }

    /// A language server the supervisor refuses to start (its project folder is gone) is
    /// marked unavailable. It must not keep the engine from reaching the supervisor.
    fn leave_language_server_unavailable(&mut self, key: &str, error: errors::Error) -> Result<()> {
        if !self.refused_by_supervisor(&error) {
            return Err(error);
        }
        log::failure("engine.lsp_not_restarted", &error);
        self.mark_language_unavailable(key, "Language server could not be restarted")
    }

    pub(crate) fn advance_language_servers(&mut self) {
        for key in self.languages.keys() {
            self.expire_language_requests(&key);
            parking::park_when_due(self, &key);
            retry::start_when_due(self, &key);
            if !super::watching::has_work(self, &key) {
                continue;
            }
            // A write whose job ended without a receipt (its link was replaced meanwhile) is still
            // pending: it goes out again, under the same operation key, which the supervisor
            // answers once. A write whose job is on its way is left alone.
            let pending = self
                .languages
                .get(&key)
                .is_some_and(|server| !server.pending_writes.is_empty());
            let sent = if pending {
                self.resume_language_writes(&key)
            } else {
                Ok(())
            };
            if let Err(error) = sent.and_then(|()| self.poll_language_server(&key)) {
                retry::failed(self, &key, &error);
            }
        }
    }

    /// Asks the supervisor for the server's process, off the lock (ADR 0126). The server is
    /// adopted when it has made it; a server restarted meanwhile starts under its new identity.
    pub(super) fn spawn_language_server(&mut self, key: &str) -> Result<()> {
        // With no link there is nothing to ask: the reconciliation of the next one starts it.
        // A server that keeps failing is started by the tick when its wait ends.
        if self.ptyd.is_none() || self.languages.retries.waiting(key, self.now_ms()) {
            return Ok(());
        }
        // A server that cannot start safely fails before it starts, not after.
        let spawn = self.language_launch(key)?.spawn;
        let (owner, key, identity) = (
            format!("lsp:{key}:{}", spawn.instance_key),
            key.to_owned(),
            spawn.instance_key.clone(),
        );
        self.start_process(&owner, spawn, &[], move |core, started| {
            core.finish_language_start(&key, &identity, started);
            Ok(())
        })
    }

    /// Takes the answer of the start of a language server's process under the lock. The process
    /// of a server that was restarted or parked meanwhile is closed; a failure leaves the server
    /// unavailable, as a failed poll does.
    fn finish_language_start(&mut self, key: &str, identity: &str, started: Started) {
        let result = match started {
            Started::Process(instance) => {
                if !self.language_waits_for(key, identity) {
                    // Unless the reconciliation of a new link already adopted this very process.
                    let adopted = self.languages.get(key).is_some_and(|server| {
                        server.instance_id.as_deref() == Some(instance.instance_id.as_str())
                    });
                    if !adopted {
                        self.close_process(&instance.instance_id);
                    }
                    return;
                }
                self.adopt_language_process(key, &instance)
            }
            // A failure of a server restarted meanwhile is not the new server's.
            Started::Failed(error) if self.language_waits_for(key, identity) => Err(error),
            Started::Failed(_) => return,
            // The reconciliation of the link that replaced it adopts or restarts every server.
            Started::Stale => return,
        };
        if let Err(error) = result {
            retry::failed(self, key, &error);
        }
    }

    /// Whether the server `key` is still waiting for the process started under `identity`.
    fn language_waits_for(&self, key: &str, identity: &str) -> bool {
        self.languages
            .get(key)
            .is_some_and(|server| server.instance_key == identity && server.instance_id.is_none())
    }

    fn adopt_language_process(&mut self, key: &str, instance: &Instance) -> Result<()> {
        let launch = self.language_launch(key)?;
        language_mut(&mut self.languages, key)?.adopt(instance, &launch.spawn)?;
        self.send_language_initialize(key, launch.options.as_ref())
    }

    fn send_language_initialize(&mut self, key: &str, options: Option<&Value>) -> Result<()> {
        let root = root_uri(Path::new(&language(&self.languages, key)?.root))?;
        let now = self.now_ms();
        let server = language_mut(&mut self.languages, key)?;
        let initialize = server
            .client
            .initialize(&root, options)
            .map_err(errors::lsp)?;
        server.note_request_sent("initialize", now);
        self.send_language_value(key, &initialize)
    }

    fn expire_language_requests(&mut self, key: &str) {
        let now = self.now_ms();
        let Some((init_expired, expired)) = self
            .languages
            .get_mut(key)
            .map(|server| server.expire_requests(now))
        else {
            return;
        };
        if init_expired {
            let error = errors::harness_unavailable("The language server did not respond in time");
            retry::failed(self, key, &error);
            return;
        }
        if expired.is_empty() {
            return;
        }
        let stored = self.persist_language_server(key, Vec::new());
        errors::log_if_failed("engine.lsp_expire_requests_failed", stored);
        let failed = self.fail_language_contexts(
            &expired,
            errors::harness_unavailable("The language server did not respond in time"),
        );
        errors::log_if_failed("engine.lsp_fail_waiters_failed", failed);
        parking::release_idle(self, key);
    }

    fn activate_language_server(&mut self, key: &str) -> Result<()> {
        // A new process is told of the files that are open, not of the ones closed since.
        let open: BTreeSet<String> = parking::open_editor_files(self)
            .map(|file| file.file_id.clone())
            .collect();
        language_mut(&mut self.languages, key)?.retain_open(&open);
        self.send_language_value(key, &soyeht_lsp::initialized())?;
        let file_ids: Vec<_> = language(&self.languages, key)?
            .documents
            .values()
            .map(|document| document.file_id.clone())
            .collect();
        for file_id in file_ids {
            let file = self.editor.stored(&file_id)?.clone();
            match self.sync_language_document(key, &file) {
                // The server goes on with the other files.
                Err(errors::Error::FileTooLarge(_)) => {}
                synced => synced?,
            }
        }
        self.start_language_queries(key)?;
        Ok(())
    }

    fn sync_language_document(&mut self, key: &str, file: &EditorFile) -> Result<()> {
        let uri = file_uri(
            Path::new(&language(&self.languages, key)?.root),
            &file.relative_path,
        )?;
        let server = language_mut(&mut self.languages, key)?;
        let diagnosed = server.diagnostics.len();
        let stale = server.retain_current_revision(&file.file_id, file.revision);
        let forgot = !stale.is_empty() || server.diagnostics.len() != diagnosed;
        self.fail_language_contexts(
            &stale,
            errors::stale_version("File revision changed during language request"),
        )?;
        let ready = language(&self.languages, key)?.state == soyeht_protocol::LspState::Ready;
        let text = file.draft_text.as_ref().unwrap_or(&file.disk_text);
        if text.len() > soyeht_lsp::DOCUMENT_BYTES {
            self.close_language_document(key, &uri)?;
            return Err(errors::file_too_large(
                "This file is too large for its language server",
            ));
        }
        let generation = language(&self.languages, key)?.generation;
        if !ready {
            let added = language_mut(&mut self.languages, key)?.keep_for_ready(uri, file);
            if added || forgot {
                self.persist_language_server(key, Vec::new())?;
            }
            return Ok(());
        }
        parking::close_stale_documents(self, key, &file.file_id)?;
        let current = language(&self.languages, key)?.documents.get(&uri).cloned();
        if current.as_ref().is_some_and(|item| {
            item.file_id == file.file_id
                && item.revision == file.revision
                && item.generation == generation
        }) {
            return Ok(());
        }
        let config = soyeht_lsp::config(&file.language)
            .ok_or_else(|| errors::invalid("File language has no language server"))?;
        let version = i64::try_from(file.revision)
            .map_err(|_| errors::internal("File revision exceeds the language protocol"))?;
        let reopen = current.as_ref().is_some_and(|item| {
            item.generation == generation
                && (item.file_id != file.file_id || file.revision < item.revision)
        });
        if reopen {
            self.close_language_document(key, &uri)?;
        }
        let value = if reopen
            || current
                .as_ref()
                .is_none_or(|item| item.generation != generation)
        {
            soyeht_lsp::did_open(&uri, config.language_id, version, text)
        } else {
            soyeht_lsp::did_change(&uri, version, text)
        };
        self.send_language_document(
            key,
            &uri,
            super::state::OpenDocument {
                file_id: file.file_id.clone(),
                revision: file.revision,
                generation,
            },
            &value,
        )
    }

    /// A document that closed or outgrew what a server is told is closed there: the text the
    /// server has is not the file's any more. It is opened again when it is open and small enough.
    pub(super) fn close_language_document(&mut self, key: &str, uri: &str) -> Result<()> {
        let server = language_mut(&mut self.languages, key)?;
        let Some(document) = server.documents.remove(uri) else {
            return Ok(());
        };
        server.forget_diagnostics(&document.file_id);
        if document.generation == server.generation
            && server.state == soyeht_protocol::LspState::Ready
        {
            self.send_language_value(key, &soyeht_lsp::did_close(uri))?;
        } else {
            self.persist_language_server(key, Vec::new())?;
        }
        Ok(())
    }

    fn send_language_document(
        &mut self,
        key: &str,
        uri: &str,
        document: super::state::OpenDocument,
        value: &Value,
    ) -> Result<()> {
        self.queue_language_write(key, value, Some((uri, document)))
    }

    pub(crate) fn persist_language_server(
        &mut self,
        key: &str,
        events: Vec<(String, Value)>,
    ) -> Result<()> {
        let checkpoint = self.languages.checkpoint(key)?;
        let mutation = StorePort::mutate(
            &mut self.store,
            "engine-lsp",
            &Uuid::new_v4().to_string(),
            "language-server-checkpoint",
            |change| {
                change.save_language_server_checkpoint(&checkpoint)?;
                Ok((json!({}), events))
            },
        )
        .map_err(errors::storage)?;
        self.publish(&mutation.events)
    }

    fn start_language_queries(&mut self, key: &str) -> Result<()> {
        let contexts = language(&self.languages, key)?.waiting_contexts();
        for context in contexts {
            let query = language(&self.languages, key)?
                .query(&context)
                .cloned()
                .ok_or_else(|| errors::internal("Language request disappeared"))?;
            if let Some(value) = language_mut(&mut self.languages, key)?.queue(&context, query)? {
                let now = self.now_ms();
                language_mut(&mut self.languages, key)?.note_request_sent(&context, now);
                self.send_language_value(key, &value)?;
            }
        }
        Ok(())
    }

    fn fail_language_waiters(&mut self, key: &str, error: crate::errors::Error) -> Result<()> {
        let contexts: Vec<_> = language(&self.languages, key)?
            .requests
            .keys()
            .cloned()
            .collect();
        self.fail_language_contexts(&contexts, error)
    }

    pub(super) fn fail_language_contexts(
        &mut self,
        contexts: &[String],
        error: crate::errors::Error,
    ) -> Result<()> {
        let error = errors::wire(error);
        for context in contexts {
            let waiters = self.language_waiters.remove(context).unwrap_or_default();
            for waiter in waiters {
                if let Some(client) = self.clients.get(&waiter.connection) {
                    client
                        .outbox
                        .send(crate::model::failure(waiter.request_id, error.clone())?);
                }
            }
        }
        Ok(())
    }

    /// Sends the next part of the oldest pending write to the process, off the lock (ADR 0126),
    /// unless it is on its way: the end of each part sends the one after it, and the tick asks
    /// again for one whose job ended without a receipt (its link was replaced meanwhile), and for
    /// what the process did not take, when its wait is over.
    fn resume_language_writes(&mut self, key: &str) -> Result<()> {
        let Some(part) = language(&self.languages, key)?.next_part() else {
            return Ok(());
        };
        let job = format!("lsp-write:{key}:{part}");
        // With no link the write waits, pending: the tick sends it on the next one. A process that
        // took nothing is left alone for a while.
        if !self.background.accepts(&job)
            || self.ptyd.is_none()
            || self.hooks.hold_language_write()
            || language(&self.languages, key)?
                .write_due_ms(self.now_ms())
                .is_some()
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
    fn settle_language_write(&mut self, key: &str, part: String, accepted: Result<Option<usize>>) {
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
            // The tick asks again when its wait is over.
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

    pub(super) fn restart_language_server(&mut self, key: &str, detail: &str) -> Result<()> {
        let pending = self.close_language_process(key)?;
        language_mut(&mut self.languages, key)?.restart(detail)?;
        self.persist_language_server(key, Vec::new())?;
        self.confirm_language_writes(pending);
        // A server that ended with nothing left to do stays ended.
        if language(&self.languages, key)?.refusal().is_some()
            || !parking::requires_process(self, key)?
        {
            return Ok(());
        }
        self.spawn_language_server(key)
    }

    /// Sends the close of the server's process, and returns the writes it never confirmed. Best
    /// effort: the generation bump that follows makes any late output from it stale, and a
    /// replacement starts under a new instance key.
    pub(super) fn close_language_process(&mut self, key: &str) -> Result<Vec<String>> {
        let pending = language(&self.languages, key)?.receipts();
        if let Some(instance_id) = language(&self.languages, key)?.instance_id.clone() {
            self.send_later(Request::Close { instance_id });
        }
        self.forget_reads(&crate::read_ahead::language(key));
        Ok(pending)
    }

    pub(super) fn mark_language_unavailable(&mut self, key: &str, detail: &str) -> Result<()> {
        let failed = self.fail_language_waiters(
            key,
            errors::harness_unavailable("Language server became unavailable"),
        );
        // A failure here can leave editor requests waiting: it must reach the log.
        errors::log_if_failed("engine.lsp_fail_waiters_failed", failed);
        let pending = self.close_language_process(key)?;
        let server = language_mut(&mut self.languages, key)?;
        // They have their answer: a request nobody waits for must not keep a server.
        server.drop_unanswered(|_| true);
        server.restart(detail)?;
        server.state = soyeht_protocol::LspState::Unavailable;
        server.detail = Some(detail.chars().take(1024).collect());
        self.persist_language_server(key, Vec::new())?;
        self.confirm_language_writes(pending);
        Ok(())
    }
}

fn status_file_matches(
    file: &EditorFile,
    request: &LspStatusParams,
    panes: &std::collections::BTreeMap<String, crate::model::RunningPane>,
) -> bool {
    parking::in_open_pane(file, panes)
        && request
            .workspace_id
            .as_ref()
            .is_none_or(|value| *value == file.workspace_id)
        && request
            .language
            .as_ref()
            .is_none_or(|value| *value == file.language)
}

pub(super) fn language<'a>(service: &'a Service, key: &str) -> Result<&'a Server> {
    service
        .get(key)
        .ok_or_else(|| errors::internal("Language server disappeared"))
}

pub(super) fn language_mut<'a>(service: &'a mut Service, key: &str) -> Result<&'a mut Server> {
    service
        .get_mut(key)
        .ok_or_else(|| errors::internal("Language server disappeared"))
}

fn required_instance(server: &Server) -> Result<String> {
    server
        .instance_id
        .clone()
        .ok_or_else(|| errors::harness_unavailable("Language server is not running"))
}

fn root_uri(root: &Path) -> Result<String> {
    super::uri::path_to_uri(root)
        .ok_or_else(|| errors::invalid("Workspace path must be an absolute UTF-8 path"))
}

pub(crate) fn file_uri(root: &Path, relative: &str) -> Result<String> {
    let path = root.join(relative);
    root_uri(&path)
}

pub(super) fn workspace_file_uri(
    workspace: &soyeht_protocol::Workspace,
    relative: &str,
) -> Result<String> {
    let root = crate::project_trust::root_of(&workspace.path);
    file_uri(Path::new(&root), relative)
}

#[cfg(test)]
mod tests;
