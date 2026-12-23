use crate::{
    errors::{self, Result},
    hooks::{Hooks, NoHooks},
    model::{self, Connected, RunningPane, StoredPane, Waiter},
    offload::SharedPort,
    ports::{Clock, StorePort, SystemClock},
    supervisor_handle::Supervisor,
    tasks::{revision::GitRevision, worktree::CommandWorktree},
};
use serde_json::{Value, json};
use soyeht_platform::log::{self, Line};
use soyeht_protocol::{
    PaneState, PaneStateChangedDraft, StateSource, event,
    profile::{DEV, PTYD_SOCKET, Profile},
};
use soyeht_ptyd::{
    client::Client,
    wire::{Instance, Request, Response},
};
use soyeht_store::database::{Change, Event, Mutation, Store};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

/// What the supervisor holds when a link to it is made: the inputs it still owes a confirmation
/// for, and its processes. A link made while the engine runs reads it in the connect job, before
/// the link is the engine's, so the reconciliation under the Core lock waits for nothing; no
/// request goes to the new link in between, so the registry is as it was except for processes
/// that ended, which the next read of each says.
pub(crate) struct Registry {
    receipts: Vec<String>,
    instances: Vec<Instance>,
}

impl Registry {
    pub(crate) fn read(supervisor: &Supervisor) -> Result<Self> {
        let Response::InputReceipts(receipts) = supervisor.call(Request::PendingInputs)? else {
            return Err(errors::ptyd_unavailable("Invalid input registry"));
        };
        let Response::Instances(instances) = supervisor.call(Request::List)? else {
            return Err(errors::ptyd_unavailable("Invalid registry response"));
        };
        Ok(Self {
            receipts,
            instances,
        })
    }
}

pub struct Core {
    pub store: Store,
    pub directory: PathBuf,
    pub generation: u64,
    pub ptyd: Option<Supervisor>,
    /// Requests to the supervisor nobody waits for, in the order they were made (see
    /// `Core::send_later`).
    pub(crate) supervisor_later: Vec<Request>,
    /// The last send to each process that is ordered against the ones after it (see
    /// `Core::turn`).
    pub(crate) send_turns: BTreeMap<String, Arc<crate::offload::Done>>,
    /// The reads of a process's output that ended off the lock and wait for the poll that asked
    /// for them (see `read_ahead`).
    pub(crate) reads: crate::read_ahead::Reads,
    pub(crate) supervisor_retry: crate::supervisor_link::Retry,
    /// The outcomes of inputs the supervisor accepted that wait for the next write of inputs
    /// (ADR 0147, step R).
    pub(crate) input_receipts: Vec<crate::input_receipts::Waiting>,
    /// The operations the supervisor holds whose intent the store still holds, when the engine
    /// first saw them: an input accepted just before the engine ended, which nobody retries.
    pub(crate) orphan_inputs: BTreeMap<String, i64>,
    /// The folder of each workspace whose files the editor watches, until it is closed.
    pub(crate) workspace_roots: BTreeMap<String, PathBuf>,
    /// What the supervisor says about its processes' output (ADR 0147, step 1a).
    pub(crate) watch: crate::supervisor_watch::Watch,
    pub clock: Arc<dyn Clock>,
    /// What a test makes the engine do; [`NoHooks`] in a product (ADR 0091).
    pub hooks: Arc<dyn Hooks>,
    pub revision: SharedPort<dyn crate::tasks::revision::RevisionPort>,
    pub worktrees: SharedPort<dyn crate::tasks::worktree::WorktreePort>,
    pub(crate) background: crate::offload::Background,
    pub usage: crate::usage::Service,
    pub web: crate::web::Service,
    pub ink: crate::ink::Service,
    pub vcs: soyeht_vcs::Service,
    pub editor: crate::editor::Service,
    pub(crate) project_watches: crate::editor::ProjectWatches,
    pub(crate) skill_watches: crate::skills::Watches,
    /// What the tick remembers between its runs (ADR 0147, step 1b).
    tick: crate::tick_due::State,
    pub languages: crate::languages::Service,
    pub(crate) task_revision_due: BTreeMap<(String, String), i64>,
    pub panes: BTreeMap<String, RunningPane>,
    pub(crate) terminal_captures: BTreeMap<String, crate::terminal_capture::TerminalCapture>,
    pub(crate) agent_captures: BTreeMap<String, crate::agent_capture::AgentCapture>,
    pub(crate) engine_build: &'static crate::engine_build::EngineBuildCell,
    /// Panes whose capture is on and waits for the engine build to restore (see `experiment_build`).
    pub(crate) capture_restore: BTreeSet<String>,
    /// When the panes in `capture_restore` stop waiting for the build.
    pub(crate) capture_restore_deadline: Option<std::time::Instant>,
    pub(crate) terminal_harnesses:
        BTreeMap<String, crate::terminal_harness::TerminalHarnessSession>,
    pub agents: crate::agents::roster::Agents,
    pub language_waiters: BTreeMap<String, Vec<Waiter>>,
    /// The search path the language servers of folders that are not trusted are started from.
    pub language_search_path: Option<std::ffi::OsString>,
    pub web_waiters: BTreeMap<String, crate::web::WebWaiter>,
    pub clients: BTreeMap<String, Connected>,
    /// The address a pairing link names, and what the person's code mode remembers.
    pub(crate) pairing: crate::pairing_approval::Pairing,
    /// Signs what proves this engine to a paired device (ADR 0132); kept with the database.
    pub(crate) engine_key: ed25519_dalek::SigningKey,
    /// What the engine tells its clients of where it runs: whether paired devices can reach it
    /// (ADR 0078), its machine and whether it outlives the logout (contract 22, section 6).
    pub(crate) host: crate::machine::Host,
    pub push: crate::push::Notifier,
    task_notices: crate::tasks::notices::TaskNotices,
    /// When each move last told the clients how far it had come (`moves::Progress`).
    move_progress: crate::moves::Progress,
}

/// Removes export temporaries a crashed engine left behind and logs the outcome.
fn log_stale_export_cleanup(directory: &Path) {
    match crate::experiment_export::cleanup_stale_export_temporaries_on_start(directory) {
        Ok((cleaned_files, cleaned_bytes)) if cleaned_files > 0 => {
            Line::new("engine.experiment_export_temporary_cleanup")
                .field("files", cleaned_files)
                .field("bytes", cleaned_bytes)
                .emit();
        }
        Err(error) => {
            log::failure("engine.experiment_export_temporary_cleanup_failed", &error);
        }
        _ => (),
    }
}

/// The address a paired device reaches the engine at before the listeners say otherwise.
fn loopback_address(profile: &Profile) -> String {
    format!("127.0.0.1:{}", profile.tcp_port)
}

/// The generation of this start of the engine.
fn next_generation(store: &mut Store) -> Result<u64> {
    let generation = store.next_engine_generation().map_err(errors::storage)?;
    if generation > u32::MAX as u64 {
        return Err(errors::internal("Engine generation exhausted"));
    }
    Ok(generation)
}

/// The key that signs for this engine, made on the first start and kept with its database.
fn engine_signing_key(store: &Store) -> Result<ed25519_dalek::SigningKey> {
    let seed = store
        .metadata_or_insert("engine_key", &crate::auth::new_engine_seed()?)
        .map_err(errors::storage)?;
    crate::auth::engine_key(&seed)
}

impl Core {
    /// Whether the last pump left a subscriber behind (see `tick_due`).
    pub(crate) fn streams_behind(&self) -> bool {
        self.tick.streams_behind
    }

    pub(crate) fn note_streams_behind(&mut self, behind: bool) {
        self.tick.streams_behind = behind;
    }

    /// Makes the address this engine shows for pairing follow the port of `profile`.
    pub fn use_port_of(&mut self, profile: &Profile) {
        self.pairing.address = loopback_address(profile);
    }

    pub fn open(directory: &Path) -> Result<Self> {
        Self::open_with(directory, Arc::new(NoHooks))
    }

    pub fn open_with(directory: &Path, hooks: Arc<dyn Hooks>) -> Result<Self> {
        // The user's interactive launch path, remembered from the last start: asking the login
        // shell takes seconds on a busy machine and the engine must not wait for it to listen.
        crate::agents::environment::warm_launch_path(directory);
        // The account's shell, which a terminal may need when `$SHELL` is unset, is read here and
        // not by the first terminal under the lock.
        soyeht_ptyd::shell::warm_default_login_shell();
        log_stale_export_cleanup(directory);
        let mut store = Store::open(directory).map_err(errors::storage)?;
        crate::avatars::sweep_orphans(directory, &store);
        let workspaces = store.workspaces().map_err(errors::storage)?;
        for line in crate::workspace_layout::fallback_diagnostics(
            workspaces
                .iter()
                .map(|workspace| (workspace.workspace_id.as_str(), &workspace.layout)),
        ) {
            line.emit();
        }
        let generation = next_generation(&mut store)?;
        let usage_readings = store.usage_readings().map_err(errors::storage)?;
        let editor_files = store.editor_files().map_err(errors::storage)?;
        let language_servers = store
            .language_server_checkpoints()
            .map_err(errors::storage)?;
        let mut core = Self {
            engine_key: engine_signing_key(&store)?,
            store,
            directory: directory.into(),
            generation,
            ptyd: None,
            supervisor_later: Vec::new(),
            send_turns: BTreeMap::new(),
            reads: Default::default(),
            supervisor_retry: Default::default(),
            input_receipts: Vec::new(),
            orphan_inputs: BTreeMap::new(),
            workspace_roots: BTreeMap::new(),
            watch: Default::default(),
            clock: Arc::new(SystemClock),
            hooks: Arc::clone(&hooks),
            revision: SharedPort::new(Box::new(GitRevision)),
            worktrees: SharedPort::new(Box::new(CommandWorktree::default())),
            background: Default::default(),
            usage: crate::usage::service_over(usage_readings, directory, hooks.usage_host()),
            web: crate::web::Service::new(
                hooks
                    .port_scan()
                    .unwrap_or_else(|| Box::new(crate::web::SystemPortScan::default())),
            ),
            ink: crate::ink::Service::new(
                hooks.ink_recognizer().map_or_else(soyeht_ink::system, Ok),
            ),
            vcs: soyeht_vcs::Service::new(Box::new(soyeht_vcs::SystemGit)),
            editor: crate::editor::Service::new(Box::new(crate::editor::timed_files::TimedFiles(
                hooks
                    .editor_disk()
                    .unwrap_or_else(|| Box::new(crate::editor::SystemFiles)),
            ))),
            project_watches: Default::default(),
            skill_watches: Default::default(),
            tick: Default::default(),
            languages: crate::languages::Service::restore(language_servers)?,
            task_revision_due: BTreeMap::new(),
            panes: BTreeMap::new(),
            terminal_captures: BTreeMap::new(),
            agent_captures: BTreeMap::new(),
            engine_build: crate::engine_build::cell(),
            capture_restore: BTreeSet::new(),
            capture_restore_deadline: None,
            terminal_harnesses: BTreeMap::new(),
            agents: Default::default(),
            language_waiters: BTreeMap::new(),
            language_search_path: std::env::var_os("PATH"),
            web_waiters: BTreeMap::new(),
            clients: BTreeMap::new(),
            pairing: crate::pairing_approval::Pairing::at(loopback_address(&DEV)),
            host: crate::machine::Host::new(
                hooks.keep_awake_port(),
                hooks.keep_awake_grace(),
                directory,
            ),
            push: crate::push::Notifier::disabled(),
            task_notices: Default::default(),
            move_progress: Default::default(),
        };
        // The event streams of the file followers raise the tick, which sleeps until a deadline.
        let kick = core.background.kicker();
        core.project_watches.kicked_by(Arc::clone(&kick));
        core.web.pages.kicked_by(Arc::clone(&kick));
        core.skill_watches.kicked_by(kick);
        core.restore_panes(directory)?;
        crate::pane_size::settle_after_restart(&mut core);
        core.serve_project_pages_again();
        core.restore_experiment_captures()?;
        if let Err(error) = core.start_skills() {
            // Skills are optional: the engine serves everything else without them.
            log::failure("engine.skills_unavailable", &error);
        }
        let editor_restore_ms = core.now_ms();
        for file in editor_files {
            core.editor.restore(file, editor_restore_ms);
        }
        // The supervisor can start after the engine under the service manager.
        // No process is declared dead until its registry has been reconciled.
        // ignored: the engine is not shared yet; the tick connects again and logs a failure with
        // its streak (`ensure_supervisor`).
        let _ = core.connect_supervisor();
        core.system_event(event::ENGINE_RESTARTED, json!({"generation":generation}))?;
        // A build that was running when the engine stopped is failed now, so `building` only ever
        // names a build that is running.
        crate::avatars::interrupt_builds(&mut core);
        // A commit that was reading the folder when the engine stopped is asked for again.
        crate::moves::reconcile(&mut core);
        Ok(core)
    }

    pub(crate) fn system_event(&mut self, method: &str, params: Value) -> Result<()> {
        let mutation = StorePort::mutate(
            &mut self.store,
            "engine",
            &Uuid::new_v4().to_string(),
            method,
            |_| Ok((json!({}), vec![(method.into(), params)])),
        )
        .map_err(errors::storage)?;
        self.publish(&mutation.events)
    }

    pub(crate) fn transient_event(&self, method: &str, params: Value) -> Result<()> {
        let transient = soyeht_protocol::EVENTS
            .iter()
            .any(|event| event.name.as_str() == method && !event.durable);
        if !transient || !params.is_object() || params.get("eventId").is_some() {
            return Err(errors::internal("Invalid transient event"));
        }
        let frame = model::notification(method, params)?;
        for client in self
            .clients
            .values()
            .filter(|client| client.events && client.actor.is_some())
        {
            client.outbox.send(frame.clone());
        }
        Ok(())
    }

    /// The client of a connection that is still open, which everything a connection sends is asked
    /// for: a request, an attachment frame, a web host's response.
    pub(crate) fn open_client(&self, connection: &str) -> Result<&Connected> {
        self.clients
            .get(connection)
            .filter(|client| !client.outbox.is_closed())
            .ok_or_else(|| errors::unauthorized("Connection closed"))
    }

    pub(crate) fn move_progress(&mut self) -> &mut crate::moves::Progress {
        &mut self.move_progress
    }

    pub(crate) fn task_notices(&self) -> &crate::tasks::notices::TaskNotices {
        &self.task_notices
    }

    pub fn publish(&self, events: &[Event]) -> Result<()> {
        // Checked for every event, whether or not a client is subscribed to hear it.
        for event in events {
            model::check_event(&event.method, &event.params)?;
        }
        self.notify_push(events);
        self.task_notices.note(events);
        for client in self
            .clients
            .values()
            .filter(|c| c.events && c.actor.is_some())
        {
            for event in events {
                client
                    .outbox
                    .send(model::notification(&event.method, event.params.clone())?);
            }
        }
        Ok(())
    }

    pub fn mutate<F>(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
        change: F,
    ) -> Result<Mutation>
    where
        F: FnOnce(&Change<'_>) -> soyeht_store::database::Result<(Value, Vec<(String, Value)>)>,
    {
        let client = self
            .clients
            .get(connection)
            .ok_or_else(|| errors::unauthorized("Connection not found"))?;
        let actor = self.actor_json(connection)?;
        let key = params["idempotencyKey"]
            .as_str()
            .ok_or_else(|| errors::invalid("Missing idempotency key"))?;
        let fingerprint = crate::auth::call_fingerprint(method, params);
        let mutation = StorePort::mutate_as(
            &mut self.store,
            &client.scope,
            key,
            &fingerprint,
            Some(&actor),
            change,
        )
        .map_err(errors::storage)?;
        self.publish(&mutation.events)?;
        Ok(mutation)
    }

    /// Who the connection is, as the store records it with an idempotency receipt.
    pub(crate) fn actor_json(&self, connection: &str) -> Result<Value> {
        let client = self
            .clients
            .get(connection)
            .ok_or_else(|| errors::unauthorized("Connection not found"))?;
        serde_json::to_value(
            client
                .actor
                .as_ref()
                .ok_or_else(|| errors::unauthorized("Handshake required"))?,
        )
        .map_err(|_| errors::internal("Connection actor serialization failed"))
    }

    pub(crate) fn repeated_mutation(
        &self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<Option<Value>> {
        let client = self
            .clients
            .get(connection)
            .ok_or_else(|| errors::unauthorized("Connection not found"))?;
        let key = params["idempotencyKey"]
            .as_str()
            .ok_or_else(|| errors::invalid("Missing idempotency key"))?;
        let fingerprint = crate::auth::call_fingerprint(method, params);
        let receipt = StorePort::idempotency_receipt(&self.store, &client.scope, key)
            .map_err(errors::storage)?;
        match receipt {
            Some(receipt) if receipt.fingerprint == fingerprint => Ok(Some(receipt.result)),
            Some(_) => Err(errors::idempotency_conflict(
                "Idempotency key belongs to another mutation",
            )),
            None => Ok(None),
        }
    }

    /// Drops the link to the supervisor and records `ptyd.lost`. A lost event that cannot be
    /// recorded must at least reach the log.
    pub(crate) fn lose_supervisor_link(&mut self) {
        self.ptyd = None;
        self.watch.stop();
        self.supervisor_later.clear();
        self.forget_all_reads();
        if let Err(error) = self.system_event(
            event::PTYD_LOST,
            json!({"reason":"Supervisor connection closed"}),
        ) {
            log::failure("engine.ptyd_lost_unrecorded", &error);
        }
    }

    pub fn connect_supervisor(&mut self) -> Result<()> {
        let client = Client::connect(&self.directory.join(PTYD_SOCKET), self.generation)
            .map_err(|_| errors::ptyd_unavailable("Supervisor unavailable"))?;
        self.adopt_supervisor(client)
    }

    /// Makes `client` the link, reconciles the registry with the panes and records the
    /// reconnection; the link is dropped again when the reconciliation fails. It reads the
    /// registry in place, for a Core that is not shared yet: a link made on a running engine
    /// is read by its connect job (see [`Registry`]).
    pub(crate) fn adopt_supervisor(&mut self, client: Client) -> Result<()> {
        let supervisor = Supervisor::new(self.hooks.supervisor_port(Box::new(client)));
        let registry = Registry::read(&supervisor)?;
        self.adopt_registry(supervisor, registry)
    }

    /// Makes `supervisor` the link and reconciles `registry`, which was read through it.
    pub(crate) fn adopt_registry(
        &mut self,
        supervisor: Supervisor,
        registry: Registry,
    ) -> Result<()> {
        self.ptyd = Some(supervisor);
        let result = self.reconcile_registry(registry);
        if result.is_err() {
            self.ptyd = None;
        } else {
            self.watch.link_made();
            let generation = errors::invariant(
                self.ptyd.as_ref(),
                "Supervisor disappeared after registry reconciliation",
            )?
            .supervisor_generation();
            self.system_event(event::PTYD_RECONNECTED, json!({"generation":generation}))?;
        }
        result
    }

    fn reconcile_registry(&mut self, registry: Registry) -> Result<()> {
        let Registry {
            receipts,
            instances,
        } = registry;
        for operation_key in receipts {
            let pending = StorePort::input_intent_operation_pending(&self.store, &operation_key)
                .map_err(errors::storage)?;
            if pending {
                self.watch_orphan_input(operation_key);
            } else if !crate::agents::delivery::receipt_pending(&self.store, &operation_key)?
                && !self.languages.has_pending_write(&operation_key)
            {
                // Nobody waits for it: an unconfirmed receipt is reconciled at the next link.
                self.send_later(Request::ConfirmInput { operation_key });
            }
        }
        self.recover_harness_switches(&instances)?;
        self.cleanup_retired_agent_processes()?;
        let reserved_panes: std::collections::BTreeSet<_> = self
            .store
            .dispatch_checkpoints()
            .map_err(errors::storage)?
            .into_iter()
            .filter(|(_, _, checkpoint)| {
                matches!(checkpoint.stage.as_str(), "reserved" | "worktree_created")
            })
            .filter_map(|(_, _, checkpoint)| checkpoint.pane_id)
            .collect();
        let ids: Vec<_> = self.panes.keys().cloned().collect();
        for id in ids {
            if let Err(error) = self.reconcile_pane(&id, &instances, &reserved_panes) {
                self.stop_unrestartable_pane(&id, error)?;
            }
        }
        self.close_orphaned_agent_processes(&instances)?;
        self.reconcile_language_servers(&instances)
    }

    fn reconcile_pane(
        &mut self,
        id: &str,
        instances: &[Instance],
        reserved_panes: &std::collections::BTreeSet<String>,
    ) -> Result<()> {
        let saved = self.pane(id)?.stored.clone();
        if matches!(
            saved.pane.mode,
            soyeht_protocol::PaneMode::Editor
                | soyeht_protocol::PaneMode::Web
                | soyeht_protocol::PaneMode::Writing
        ) || (saved.instance_id.is_none() && reserved_panes.contains(id))
        {
            return Ok(());
        }
        let existing = instances
            .iter()
            .find(|instance| instance.spawn.instance_key == saved.instance_key);
        if saved.closed {
            let child_keys: Vec<_> = self
                .agents
                .get(id)
                .map(|agent| {
                    agent
                        .state
                        .terminals
                        .values()
                        .map(|terminal| terminal.spawn.instance_key.clone())
                        .collect()
                })
                .unwrap_or_default();
            for instance in instances.iter().filter(|instance| {
                !instance.closed && child_keys.contains(&instance.spawn.instance_key)
            }) {
                self.close_process(&instance.instance_id);
            }
            if let Some(instance) = existing.filter(|instance| !instance.closed) {
                self.close_process(&instance.instance_id);
            }
            return Ok(());
        }
        if let Some(instance) = existing.filter(|instance| !instance.closed) {
            self.adopt(id, instance)?;
            // What it printed meanwhile is old.
            self.terminal_status_mut().found_again(id);
            return Ok(());
        }
        if self.agents.has(id) {
            if self.agents.require(id)?.state.phase == crate::agents::state::Phase::Faulted {
                return self.close_agent_processes(id);
            }
            return self.recover_missing_agent(id);
        }
        if self.terminal_harnesses.contains_key(id) && saved.instance_id.is_some() {
            let mut stopped = saved;
            stopped.pane.pid = None;
            stopped.pane.state = PaneState::Dead;
            stopped.pane.phrase = "Terminal harness exited".into();
            return self.save_runtime(id, stopped);
        }
        let auth_launch = StorePort::has_pane_launch(&self.store, id).map_err(errors::storage)?;
        if auth_launch && saved.pane.state == PaneState::Dead {
            // Already reported lost; a sign-in terminal is never started again by recovery.
            return Ok(());
        }
        if auth_launch && saved.instance_id.is_some() {
            // The pane keeps its output for review but no longer names a process the
            // supervisor does not have, which would fail every output poll after it.
            let mut stopped = saved;
            stopped.pane.pid = None;
            stopped.instance_id = None;
            stopped.supervisor_id = None;
            stopped.pane.state = PaneState::Dead;
            stopped.pane.phrase = crate::agents::authentication::SIGN_IN_PROCESS_LOST.into();
            return self.save_runtime(id, stopped);
        }
        if saved.instance_id.is_some() {
            // A new supervisor cannot adopt an old process identifier.
            // Reserve the replacement identity durably before spawning.
            let mut next = saved;
            next.pane.generation = next
                .pane
                .generation
                .checked_add(1)
                .ok_or_else(|| errors::internal("Pane generation exhausted"))?;
            next.pane.stream_id = Some(Uuid::new_v4().to_string());
            next.pane.pid = None;
            next.pane.state = PaneState::Recovering;
            next.pane.phrase = "Restoring shell after process loss".into();
            next.instance_key = Uuid::new_v4().to_string();
            next.instance_id = None;
            next.supervisor_id = None;
            next.sequence_base = self.pane(id)?.screen.next_offset();
            self.save_runtime(id, next)?;
        }
        self.spawn(id)
    }

    pub(crate) fn adopt(&mut self, id: &str, instance: &Instance) -> Result<()> {
        if self.agents.has(id) {
            return self.adopt_agent(id, instance);
        }
        // A harness that is already running, and idle, prints nothing to be noticed by: read the
        // pane once now that it has a process.
        self.foreground_mut().note_output(id);
        self.terminal_status_mut()
            .adopted(id, &instance.instance_id);
        let mut saved = self.pane(id)?.stored.clone();
        saved.instance_id = Some(instance.instance_id.clone());
        saved.supervisor_id = Some(instance.supervisor_id.clone());
        saved.pane.pid = Some(instance.pid);
        saved.pane.state = if instance.exit_code.is_some() {
            PaneState::Dead
        } else {
            PaneState::Unknown
        };
        saved.pane.exit_code = instance.exit_code.map(i64::from);
        saved.pane.source = StateSource::None;
        saved.pane.confidence = 0.0;
        saved.pane.phrase = if instance.exit_code.is_some() {
            "Shell exited"
        } else {
            crate::terminal_status::SHELL_ACTIVE
        }
        .into();
        // The size is durable: nobody waits for the supervisor to take it.
        self.send_later(Request::Resize {
            instance_id: instance.instance_id.clone(),
            cols: saved.pane.cols as u16,
            rows: saved.pane.rows as u16,
        });
        self.save_runtime(id, saved)
    }

    pub fn save_runtime(&mut self, id: &str, mut saved: StoredPane) -> Result<()> {
        crate::terminal_status::end_with_the_process(&mut saved.pane);
        let state_changed = state_event(&saved)?;
        self.save_pane(id, saved, "runtime", vec![state_changed])
    }

    /// The scans of what the terminal panes run (ADR 0165).
    pub(crate) fn foreground(&self) -> &crate::terminal_foreground::Service {
        &self.tick.foreground
    }

    pub(crate) fn foreground_mut(&mut self) -> &mut crate::terminal_foreground::Service {
        &mut self.tick.foreground
    }

    pub(crate) fn terminal_status(&self) -> &crate::terminal_status::Service {
        &self.tick.terminal_status
    }

    pub(crate) fn terminal_status_mut(&mut self) -> &mut crate::terminal_status::Service {
        &mut self.tick.terminal_status
    }

    /// The records of the harnesses in terminal panes that clients read (contract 28).
    pub(crate) fn rendered_views(&self) -> &crate::rendered_view::Service {
        &self.tick.rendered_views
    }

    pub(crate) fn rendered_views_mut(&mut self) -> &mut crate::rendered_view::Service {
        &mut self.tick.rendered_views
    }

    /// One engine tick, under the Core lock. Blocking work never runs here
    /// (ADR 0079). A failing subsystem is reported under its own name and
    /// never stops the terminal drain or the subsystems after it.
    pub fn poll_output(&mut self) -> Result<()> {
        self.apply_background();
        self.isolated("editor", Self::advance_editor);
        self.isolated("project_tree", Self::advance_project_tree);
        self.isolated("skills", Self::advance_skills);
        self.isolated("local_servers", Self::advance_local_servers);
        self.isolated("input_receipts", Self::flush_input_receipts);
        self.isolated("web_commands", Self::advance_web_commands);
        self.isolated("project_pages", Self::reload_project_pages);
        if self.ensure_supervisor() == crate::supervisor_link::Link::Down {
            return Ok(());
        }
        self.flush_later();
        self.isolated("spawn_retries", Self::advance_spawn_retries);
        self.isolated("close_retries", Self::advance_close_retries);
        self.isolated("harness_switches", Self::advance_harness_switches);
        self.isolated("retired_agents", Self::cleanup_retired_agent_processes);
        self.isolated("experiment_captures", Self::reconcile_experiment_captures);
        let drained = self.drain_panes();
        self.isolated("foreground", Self::advance_foreground);
        self.isolated("terminal_status", crate::terminal_status::advance);
        self.isolated("rendered_views", crate::rendered_view::advance);
        self.advance_language_servers();
        self.isolated("task_reviews", Self::advance_task_reviews);
        self.isolated("task_feedback", Self::advance_task_feedback);
        self.isolated("task_blocking", Self::advance_task_blocking);
        self.isolated("task_dispatches", Self::advance_task_dispatches);
        self.isolated("task_loops", Self::advance_task_loops);
        self.isolated("task_notices", crate::tasks::notices::advance);
        self.isolated("moves", crate::moves::advance);
        drained
    }

    fn isolated(&mut self, subsystem: &'static str, step: fn(&mut Self) -> Result<()>) {
        let result = step(self);
        self.background.report(subsystem, &result);
    }

    /// Moves new terminal and agent output from the supervisor into each
    /// pane's screen. This is the terminal path.
    pub(crate) fn drain_panes(&mut self) -> Result<()> {
        self.sweep_watch();
        let ids: Vec<_> = self
            .panes
            .iter()
            .filter(|(_, p)| !p.stored.closed && p.stored.instance_id.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            // Its output waits in the supervisor until the capture it belongs to is restored.
            if self.capture_restore_pending(&id) {
                continue;
            }
            // A tick woken by a read polls the agents and the panes a notice marked.
            if self.polling_woken() && !self.agents.has(&id) && !self.pane_marked(&id) {
                continue;
            }
            if self.agents.has(&id) {
                let polled = self.poll_agent(&id);
                self.settle_agent_poll(&id, polled)?;
                continue;
            }
            self.drain_terminal(&id)?;
        }
        Ok(())
    }

    /// The pane `id` runs, for a caller that needs it to exist: an internal error when it does
    /// not, so a request for a pane that went away stops and never the engine.
    pub(crate) fn pane(&self, id: &str) -> Result<&RunningPane> {
        errors::invariant(self.panes.get(id), "Pane disappeared")
    }

    pub fn now_ms(&self) -> i64 {
        self.clock.now_ms()
    }

    pub fn now_unix(&self) -> i64 {
        self.clock.now_unix()
    }

    pub fn timestamp(&self) -> String {
        self.clock.timestamp()
    }
}

pub fn write_pane(tx: &Change<'_>, saved: &StoredPane) -> soyeht_store::database::Result<()> {
    tx.update_pane(saved)
}

/// Writes a pane and, once it is closed, releases any client focus on it.
pub fn persist_pane(tx: &Change<'_>, saved: &StoredPane) -> soyeht_store::database::Result<()> {
    write_pane(tx, saved)?;
    if saved.closed {
        tx.close_pane(&saved.pane.pane_id)?;
    }
    Ok(())
}
pub fn state_event(saved: &StoredPane) -> Result<(String, Value)> {
    model::pending(&PaneStateChangedDraft {
        pane_id: saved.pane.pane_id.clone(),
        state: saved.pane.state.clone(),
        source: saved.pane.source.clone(),
        confidence: saved.pane.confidence,
        phrase: saved.pane.phrase.clone(),
    })
}
