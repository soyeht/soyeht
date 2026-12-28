use crate::{
    agents::{preparation::prepare_harness, registry::PreparedHarness},
    core::{Core, persist_pane, write_pane},
    dispatch::Outcome,
    errors::{self, Result},
    model::{self, PaneSetup as _, RunningPane, StoredPane},
    ports::StorePort,
    screen::Screen,
    settings,
    terminal_harness::TerminalHarnessSession,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    Pane, PaneCreateParams, PaneExperimentCapture, PaneMode, StateSource, event, method, setting,
};
use soyeht_store::database::{Change, Result as StoreResult};
use std::path::Path;
use uuid::Uuid;

pub(crate) mod create_offload;

#[derive(Debug, PartialEq, Eq)]
struct PaneDefaults {
    cols: u32,
    rows: u32,
    record: bool,
}

enum PreparedExperimentCapture {
    Terminal(crate::terminal_capture::TerminalCapture),
    Agent(crate::agent_capture::AgentCapture),
}

/// The methods `pane_edit` answers.
pub(crate) fn edits(method: &str) -> bool {
    matches!(
        method,
        method::PANE_CLOSE
            | method::PANE_FOCUS
            | method::PANE_RENAME
            | method::PANE_RESIZE
            | method::PANE_RECORD_SET
            | method::PANE_EXPERIMENT_DELETE
    )
}

fn pane_defaults(store: &impl StorePort) -> Result<PaneDefaults> {
    let cols = settings::read(store, setting::TERMINAL_DEFAULT_COLS)?
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| errors::internal("Stored terminal column setting is invalid"))?;
    let rows = settings::read(store, setting::TERMINAL_DEFAULT_ROWS)?
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| errors::internal("Stored terminal row setting is invalid"))?;
    let record = settings::read(store, setting::RECORD_DEFAULT)?
        .as_bool()
        .ok_or_else(|| errors::internal("Stored recording setting is invalid"))?;
    Ok(PaneDefaults { cols, rows, record })
}

/// Refuses a `folder` that nothing can start in, in words the person reads: it may have been
/// deleted, moved, or on a disk that was taken out since the client learned of it.
pub(crate) fn folder_is_there(folder: &str) -> Result<()> {
    if Path::new(folder).is_absolute() && Path::new(folder).is_dir() {
        return Ok(());
    }
    Err(errors::invalid(
        "This folder is not there any more, or the system does not let Soyeht open it",
    ))
}

/// The folder a pane's process starts in, always in the platform's canonical form: a client may
/// send any spelling of the folder, including the extended `\\?\C:\...` one that `cmd.exe` cannot
/// start in.
pub(crate) fn process_directory(requested: &str) -> Result<String> {
    folder_is_there(requested)?;
    let canonical = soyeht_platform::fs::canonicalize(Path::new(requested)).map_err(errors::io)?;
    canonical
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| errors::invalid("Working directory must be UTF-8"))
}

pub(crate) fn persist_new_pane(
    change: &soyeht_store::database::Change<'_>,
    saved: &StoredPane,
    agent: Option<&crate::agents::state::State>,
) -> soyeht_store::database::Result<()> {
    change.insert_pane(saved)?;
    if let Some(agent) = agent {
        soyeht_store::agents::save_runtime(
            change,
            &saved.pane.pane_id,
            saved.pane.generation,
            agent,
        )?;
    }
    Ok(())
}

pub(crate) fn pane_created(saved: &StoredPane) -> Result<(Value, Vec<(String, Value)>)> {
    Ok((
        json!({"paneId":saved.pane.pane_id}),
        vec![model::pane_created(&saved.pane)?],
    ))
}

/// The harness an agent pane is asked to run.
fn agent_harness(create: &PaneCreateParams) -> Result<&str> {
    create
        .harness
        .as_deref()
        .ok_or_else(|| errors::invalid("Agent panes require a harness"))
}

fn new_agent(
    prepared: PreparedHarness,
    store: &impl StorePort,
    create: &PaneCreateParams,
) -> Result<crate::agents::state::State> {
    let harness = agent_harness(create)?;
    let (launch, digest) = prepared.of(harness)?;
    let mode = match &create.permission_mode {
        Some(mode) => Some(mode.clone()),
        None => settings::default_agent_mode(store, harness)?,
    };
    let mut agent = crate::agents::state::State::new(launch, digest, mode)?;
    for (name, value) in [("model", &create.model), ("effort", &create.effort)] {
        if let Some(value) = value {
            agent
                .requested_options
                .insert(name.into(), soyeht_protocol::ConfigValue::V0(value.clone()));
        }
    }
    Ok(agent)
}

/// The session of a harness a terminal pane runs, and the harness's name.
type HarnessTerminal = (TerminalHarnessSession, String);

/// What the process of a new pane was prepared with, off the lock, and the folder that was looked at
/// there (a harness's session holds its own).
pub(crate) enum Prepared {
    Shell(String),
    Terminal(HarnessTerminal),
    Agent(PreparedHarness, String),
}

/// A reply and the events that go ahead of a new pane's own.
pub(crate) type Reply = (Value, Vec<(String, Value)>);

type ReplyFn<'a> = Box<dyn FnOnce(&str) -> Result<Reply> + 'a>;
type ApplyFn<'a> = Box<dyn FnOnce(&Change<'_>, &str) -> StoreResult<()> + 'a>;

/// What a pane that is made as part of another request adds to `pane.create`.
pub(crate) struct Extras<'a> {
    /// Sets the new agent's state up before it is stored.
    pub(crate) setup: Box<dyn FnOnce(&mut crate::agents::state::State) + 'a>,
    /// Takes the new pane's id and answers with the request's reply and the events that go ahead
    /// of the pane's own.
    pub(crate) reply: ReplyFn<'a>,
    /// Writes what the request changes, in the change that stores the pane, which it is told the id of.
    pub(crate) apply: ApplyFn<'a>,
}

impl Core {
    /// Stores a pane and tells the apps `before`, then that the pane was updated.
    pub(crate) fn save_pane(
        &mut self,
        id: &str,
        saved: StoredPane,
        operation: &str,
        before: Vec<(String, Value)>,
    ) -> Result<()> {
        let updated = model::pane_updated(&saved.pane)?;
        let mut events = before;
        events.push(updated);
        let change = StorePort::mutate(
            &mut self.store,
            "engine",
            &Uuid::new_v4().to_string(),
            operation,
            |tx| {
                write_pane(tx, &saved)?;
                Ok((json!({}), events))
            },
        )
        .map_err(errors::storage)?;
        errors::invariant(
            self.panes.get_mut(id),
            "Pane disappeared before its change was published",
        )?
        .stored = saved;
        self.publish(&change.events)
    }

    fn prepare_process_pane(
        &self,
        create: &PaneCreateParams,
        defaults: &PaneDefaults,
        agent: Option<&crate::agents::state::State>,
        terminal_harness: Option<&HarnessTerminal>,
        prepared_cwd: Option<&str>,
    ) -> Result<StoredPane> {
        let agent_mode = create.mode == PaneMode::Agent;
        let workspace = model::workspace(&self.store, &create.workspace_id)?;
        // A harness's session was prepared for a folder and an instance, which are the pane's.
        let (cwd, instance_key) = match (terminal_harness, prepared_cwd) {
            (Some((session, _)), _) => (
                session.spawn.cwd.clone(),
                session.spawn.instance_key.clone(),
            ),
            (None, Some(cwd)) => (cwd.to_owned(), Uuid::new_v4().to_string()),
            (None, None) => return Err(errors::internal("The pane's folder was not prepared")),
        };
        let name = match (create.name.as_deref(), agent, terminal_harness) {
            (Some(name), ..) => name.to_owned(),
            (None, Some(state), _) => self.default_agent_name(
                &workspace.workspace_id,
                crate::agents::naming::harness_label(&state.launch),
                None,
            ),
            (None, None, Some((_, harness_name))) => format!("{harness_name} Terminal"),
            (None, None, None) => "Shell".into(),
        };
        let mode = if agent_mode {
            PaneMode::Agent
        } else {
            PaneMode::Terminal
        };
        let pane = Pane {
            source: if agent_mode {
                StateSource::Protocol
            } else {
                StateSource::None
            },
            confidence: if agent_mode { 1.0 } else { 0.0 },
            cols: create.cols.unwrap_or(defaults.cols),
            rows: create.rows.unwrap_or(defaults.rows),
            record: agent_mode || defaults.record,
            stream_id: (!agent_mode).then(|| Uuid::new_v4().to_string()),
            agent: agent.map(|state| state.public(self.now_ms())),
            ..model::new_pane(mode, workspace.workspace_id, name, cwd).starting(if agent_mode {
                "Starting agent"
            } else {
                "Starting shell"
            })
        };
        Ok(StoredPane {
            pane,
            closed: false,
            instance_key,
            instance_id: None,
            supervisor_id: None,
            sequence_base: 0,
        })
    }

    /// Creates a pane. A pane with a process replies once the supervisor has started it, so the
    /// reply still means a pane that takes input; the wait is off the Core lock (ADR 0126).
    pub fn pane_create(&mut self, connection: &str, params: &Value) -> Result<Outcome> {
        let create: PaneCreateParams = model::typed_params(params)?;
        crate::pane_size::check_new(params)?;
        let editor_like = match create.mode {
            PaneMode::Editor => Some(self.editor_pane_create(
                connection,
                (method::PANE_CREATE, params),
                &create.workspace_id,
            )),
            PaneMode::Web => Some(self.web_pane_create(connection, params)),
            PaneMode::Writing => Some(self.writing_pane_create(connection, params)),
            PaneMode::Terminal | PaneMode::Agent => None,
        };
        if let Some(created) = editor_like {
            return created.map(Outcome::Reply);
        }
        if create.mode == PaneMode::Terminal
            && let Some(harness) = create.harness.clone()
        {
            return self.harness_terminal_create(connection, params, create, harness);
        }
        if create.mode == PaneMode::Agent {
            return create_offload::agent(self, connection, params, create);
        }
        create_offload::shell(self, connection, params, create)
    }

    /// `pane.create` of a terminal that runs a harness. The pane is made under the lock, from what is
    /// true then: a workspace that closed meanwhile refuses it.
    fn harness_terminal_create(
        &mut self,
        connection: &str,
        params: &Value,
        create: PaneCreateParams,
        harness: String,
    ) -> Result<Outcome> {
        let defaults = pane_defaults(&self.store)?;
        let workspace = model::workspace(&self.store, &create.workspace_id)?;
        let managed_servers = self.hooks.claude_managed_servers();
        let asked = create.clone();
        Ok(prepare_harness(
            self,
            connection,
            method::PANE_CREATE,
            params,
            move |directory| {
                let cwd = process_directory(asked.cwd.as_deref().unwrap_or(&workspace.path))?;
                TerminalHarnessSession::prepare(
                    directory,
                    &harness,
                    managed_servers,
                    Uuid::new_v4().to_string(),
                    model::FIRST_GENERATION,
                    cwd,
                    u16::try_from(asked.cols.unwrap_or(defaults.cols))
                        .map_err(|_| errors::invalid("Pane columns exceed the terminal range"))?,
                    u16::try_from(asked.rows.unwrap_or(defaults.rows))
                        .map_err(|_| errors::invalid("Pane rows exceed the terminal range"))?,
                )
            },
            move |core, connection, params, prepared| {
                let request = (method::PANE_CREATE, params);
                let prepared = Prepared::Terminal(prepared);
                core.create_process_pane(connection, request, &create, prepared, None)
            },
        ))
    }

    /// The agent `create` asks for, and the package the request acknowledges, after the checks that can
    /// refuse it: an unknown harness, and a package nobody acknowledged (ADR 0143: such an agent starts
    /// only once a person acknowledged that exact package, and this request's own acknowledgement
    /// counts). It is judged on the launch whose program was read.
    fn agent_to_start(
        &self,
        connection: &str,
        create: &PaneCreateParams,
        prepared: PreparedHarness,
    ) -> Result<(crate::agents::state::State, Option<String>)> {
        let agent = new_agent(prepared, &self.store, create)?;
        let package = self.acknowledgement_of(
            connection,
            create.acknowledged_package.as_deref(),
            &agent.launch,
        )?;
        crate::agents::adapter_consent::require(&self.store, &agent.launch, package.as_deref())?;
        Ok((agent, package))
    }

    /// Whether the pane `create` describes would be refused for what it asks (see `agent_to_start`),
    /// before anything is changed for it.
    pub(crate) fn check_agent_pane(
        &self,
        connection: &str,
        create: &PaneCreateParams,
        prepared: &PreparedHarness,
    ) -> Result<()> {
        self.agent_to_start(connection, create, prepared.clone())
            .map(drop)
    }

    /// The pane and the agent `create` describes with no process to start for them, and the
    /// screen storage opened for it: what a move's arrival is made of (contract 26). Nothing is
    /// stored or started; [`Core::adopt_unstarted_pane`] takes the pane once its change is made.
    pub(crate) fn unstarted_agent_pane(
        &self,
        create: &PaneCreateParams,
        prepared: PreparedHarness,
        cwd: &str,
    ) -> Result<(StoredPane, crate::agents::state::State, Screen)> {
        let defaults = pane_defaults(&self.store)?;
        let (agent, _) = self.agent_to_start("", create, prepared)?;
        let saved = self.prepare_process_pane(create, &defaults, Some(&agent), None, Some(cwd))?;
        let screen = Screen::open(
            &self.directory.join("sessions").join(&saved.pane.pane_id),
            saved.pane.record,
        )?;
        Ok((saved, agent, screen))
    }

    /// Takes a pane [`Core::unstarted_agent_pane`] made, once the change that stores it is made.
    pub(crate) fn adopt_unstarted_pane(
        &mut self,
        saved: StoredPane,
        agent: crate::agents::state::State,
        screen: Screen,
    ) {
        let id = saved.pane.pane_id.clone();
        self.panes.insert(
            id.clone(),
            RunningPane {
                stored: saved,
                screen,
            },
        );
        self.agents.track(id, agent);
    }

    /// Creates the process pane `create` describes, in one change with whatever `extras` adds. The
    /// request that asked for it is `(method, params)`, whose idempotency key makes a repeat answer
    /// with the stored reply and start nothing. `prepared` is what the harness of the pane was
    /// prepared with, off the lock (`prepare_harness`).
    pub(crate) fn create_process_pane(
        &mut self,
        connection: &str,
        (request, params): (&str, &Value),
        create: &PaneCreateParams,
        prepared: Prepared,
        extras: Option<Extras<'_>>,
    ) -> Result<Outcome> {
        let defaults = pane_defaults(&self.store)?;
        let harness = create.harness.is_some();
        let (mut agent, acknowledging, terminal_harness, prepared_cwd) =
            match (prepared, &create.mode) {
                (Prepared::Agent(prepared, cwd), PaneMode::Agent) => {
                    let (agent, package) = self.agent_to_start(connection, create, prepared)?;
                    (Some(agent), package, None, Some(cwd))
                }
                (Prepared::Terminal(session), PaneMode::Terminal) => {
                    (None, None, Some(session), None)
                }
                (Prepared::Shell(cwd), PaneMode::Terminal) if !harness => {
                    (None, None, None, Some(cwd))
                }
                _ => return Err(errors::internal("The pane's harness was not prepared")),
            };
        let extras = extras.map(|extras| {
            if let Some(agent) = agent.as_mut() {
                (extras.setup)(agent);
            }
            (extras.reply, extras.apply)
        });
        let acknowledged_at = self.now_ms();
        let saved = self.prepare_process_pane(
            create,
            &defaults,
            agent.as_ref(),
            terminal_harness.as_ref(),
            prepared_cwd.as_deref(),
        )?;
        // Open storage before accepting a process creation. No child exists yet.
        let screen = Screen::open(
            &self.directory.join("sessions").join(&saved.pane.pane_id),
            saved.pane.record,
        )?;
        let (mut result, mut events) = pane_created(&saved)?;
        let mut apply = None;
        if let Some((reply, change)) = extras {
            let (replied, before) = reply(&saved.pane.pane_id)?;
            result = replied;
            events.splice(0..0, before);
            apply = Some(change);
        }
        let mutation = self.mutate(connection, request, params, |tx| {
            persist_new_pane(tx, &saved, agent.as_ref())?;
            if let Some(package) = &acknowledging {
                soyeht_store::adapter_acknowledgement::acknowledge(tx, package, acknowledged_at)?;
            }
            if let Some((session, _)) = &terminal_harness {
                tx.insert_pane_launch(&saved.pane.pane_id, session)?;
            }
            if let Some(apply) = apply {
                apply(tx, &saved.pane.pane_id)?;
            }
            Ok((result, events))
        })?;
        if !mutation.repeated {
            let id = saved.pane.pane_id.clone();
            self.panes.insert(
                id.clone(),
                RunningPane {
                    stored: saved,
                    screen,
                },
            );
            if let Some(agent) = agent {
                crate::agents::adapter_install::forget_failure(&self.directory, &agent.launch);
                self.agents.track(id.clone(), agent);
            }
            if let Some((session, _)) = terminal_harness {
                self.terminal_harnesses.insert(id.clone(), session);
            }
            // A disconnected supervisor leaves a durable creation intent for
            // reconciliation, never a second process on an RPC retry.
            return self.spawn_then_reply(&id, mutation.result);
        }
        Ok(Outcome::Reply(mutation.result))
    }

    pub(crate) fn prepare_pane_close(
        &self,
        saved: &mut StoredPane,
        events: &mut Vec<(String, Value)>,
    ) -> Result<Option<soyeht_protocol::Workspace>> {
        saved.closed = true;
        // A closed pane holds no one's size.
        saved.pane.sized_by = None;
        let workspace =
            self.workspace_after_closing_pane(&saved.pane.workspace_id, &saved.pane.pane_id)?;
        events.push(model::pane_closed(
            &saved.pane.pane_id,
            &saved.pane.workspace_id,
        )?);
        if let Some(workspace) = &workspace {
            events.push((
                event::WORKSPACE_LAYOUT_UPDATED.into(),
                json!({"workspace":workspace}),
            ));
        }
        Ok(workspace)
    }

    pub fn pane_edit(&mut self, connection: &str, method: &str, params: &Value) -> Result<Value> {
        if method == method::PANE_EXPERIMENT_DELETE {
            return self.delete_experiment_capture_data(connection, params);
        }
        let id = errors::param_str(params, "paneId")?;
        if method == method::PANE_CLOSE && self.agents.has(id) {
            crate::moves::refuse_close(&self.pane(id)?.stored.pane)?;
            let user = Some((connection, method, params));
            return self.close_agent(id, "returned: the pane closed", user);
        }
        if method == method::PANE_CLOSE {
            self.settle_editor_pane_before_close(id);
        }
        let mut saved = self
            .panes
            .get(id)
            .filter(|p| !p.stored.closed)
            .ok_or_else(|| errors::not_found("Pane not found"))?
            .stored
            .clone();
        let mut layout_workspace = None;
        let requested_capture = (method == method::PANE_EXPERIMENT_SET)
            .then(|| errors::param_bool(params, "on"))
            .transpose()?;
        let capture_is_active =
            self.terminal_captures.contains_key(id) || self.agent_captures.contains_key(id);
        let prepared_capture = if requested_capture == Some(true) && !capture_is_active {
            Some(match saved.pane.mode {
                PaneMode::Terminal => {
                    PreparedExperimentCapture::Terminal(self.prepare_terminal_capture(id)?)
                }
                PaneMode::Agent => {
                    PreparedExperimentCapture::Agent(self.prepare_agent_capture(id)?)
                }
                _ => {
                    return Err(errors::invalid(
                        "Experiment capture requires a terminal or agent pane",
                    ));
                }
            })
        } else {
            None
        };
        let mut events = vec![];
        let result = match method {
            method::PANE_CLOSE => {
                layout_workspace = self.prepare_pane_close(&mut saved, &mut events)?;
                json!({"paneId":id})
            }
            method::PANE_RENAME => {
                saved.pane.name = errors::param_str(params, "name")?.into();
                events.push((event::PANE_RENAMED.into(), json!({"pane":saved.pane})));
                json!({"pane":saved.pane})
            }
            method::PANE_RESIZE => {
                crate::pane_size::resize(self, connection, &mut saved.pane, params)?
            }
            method::PANE_RECORD_SET => {
                if saved.pane.mode == soyeht_protocol::PaneMode::Agent {
                    return Err(errors::invalid("Agent protocol history is always durable"));
                }
                saved.pane.record = errors::param_bool(params, "on")?;
                json!({"on":saved.pane.record})
            }
            method::PANE_EXPERIMENT_SET => {
                if !matches!(saved.pane.mode, PaneMode::Terminal | PaneMode::Agent) {
                    return Err(errors::invalid(
                        "Experiment capture requires a terminal or agent pane",
                    ));
                }
                saved.pane.experiment_capture = Some(PaneExperimentCapture {
                    on: errors::invariant(
                        requested_capture,
                        "Experiment capture request disappeared",
                    )?,
                    failure: None,
                });
                json!({"capture":saved.pane.experiment_capture})
            }
            method::PANE_FOCUS => {
                crate::pane_size::computer_acted(self, connection, id);
                let scope =
                    errors::invariant(self.clients.get(connection), "Pane connection disappeared")?
                        .scope
                        .clone();
                return Ok(self
                    .mutate(connection, method, params, |tx| {
                        tx.focus_pane(&scope, &saved.pane.workspace_id, id)?;
                        Ok((json!({"paneId":id}), vec![]))
                    })?
                    .result);
            }
            _ => {
                return Err(errors::invalid("Unknown pane mutation"));
            }
        };
        if matches!(
            method,
            method::PANE_RESIZE | method::PANE_RECORD_SET | method::PANE_EXPERIMENT_SET
        ) {
            events.push(model::pane_updated(&saved.pane)?);
        }
        let closes_editor = saved.closed && saved.pane.mode == PaneMode::Editor;
        let mutation = self.mutate(connection, method, params, |tx| {
            persist_pane(tx, &saved)?;
            if let Some(workspace) = &layout_workspace {
                tx.update_workspace(workspace)?;
            }
            if closes_editor {
                events.push(crate::editor::refresh_tabs(tx, &saved.pane.workspace_id)?);
            }
            Ok((result, events))
        })?;
        if !mutation.repeated {
            self.apply_committed_pane_edit(id, method, saved, prepared_capture)?;
        }
        Ok(mutation.result)
    }

    fn apply_committed_pane_edit(
        &mut self,
        id: &str,
        method: &str,
        saved: StoredPane,
        prepared_capture: Option<PreparedExperimentCapture>,
    ) -> Result<()> {
        let running = errors::invariant(
            self.panes.get_mut(id),
            "Pane disappeared after its mutation committed",
        )?;
        running.screen.recording = saved.pane.record;
        running.stored = saved.clone();
        if method == method::PANE_EXPERIMENT_SET {
            if saved
                .pane
                .experiment_capture
                .as_ref()
                .is_some_and(|capture| capture.on)
            {
                if let Some(capture) = prepared_capture {
                    match capture {
                        PreparedExperimentCapture::Terminal(capture) => {
                            self.terminal_captures.insert(id.into(), capture);
                        }
                        PreparedExperimentCapture::Agent(capture) => {
                            self.agent_captures.insert(id.into(), capture);
                            self.record_agent_label(id)?;
                        }
                    }
                }
            } else {
                self.terminal_captures.remove(id);
                self.agent_captures.remove(id);
            }
        }
        if saved.closed {
            self.finish_close(id)?;
        }
        if method == method::PANE_RESIZE {
            self.apply_terminal_size(id, &saved)?;
        }
        Ok(())
    }

    /// Tells what holds a terminal pane's process the size the pane has now.
    pub(crate) fn apply_terminal_size(&mut self, id: &str, saved: &StoredPane) -> Result<()> {
        if saved.pane.mode != PaneMode::Terminal {
            return Ok(());
        }
        self.resize_terminal_capture(id)?;
        // Best effort: the size is already durable, and a lost supervisor is
        // recorded when the request is sent.
        self.send_size(id, saved);
        Ok(())
    }

    pub fn finish_close(&mut self, id: &str) -> Result<()> {
        let process = self.release_closed_pane(id)?;
        self.end_process(process);
        Ok(())
    }

    /// Everything of a closed pane that the Core holds, released; what the supervisor holds for
    /// it is returned to end, so a caller that closes many panes ends their processes together.
    pub(crate) fn release_closed_pane(&mut self, id: &str) -> Result<PaneProcess> {
        let files = crate::languages::parking::pane_files(self, id);
        self.editor.remove_pane(id);
        crate::languages::parking::files_left(self, &files);
        self.web.pages.forget(id);
        self.terminal_captures.remove(id);
        self.agent_captures.remove(id);
        crate::terminal_harness::release(self, id);
        crate::rendered_view::forget_pane(self, id);
        self.terminal_status_mut().forget(id);
        self.foreground_mut().forget(id);
        self.supervisor_retry.dispatch_retries.forget_lost_tasks(id);
        self.forget_reads(&crate::read_ahead::agent(id));
        for client in self.clients.values_mut() {
            client.streams.remove(id);
        }
        let closing = errors::invariant(self.panes.get_mut(id), "Closing pane disappeared")?;
        let unwritten = closing.screen.release();
        let saved = closing.stored.clone();
        if let Some(unwritten) = unwritten {
            crate::terminal_writes::finish_closed(self, id, unwritten);
        }
        self.remove_damaged_history(id);
        if matches!(
            saved.pane.mode,
            PaneMode::Editor | PaneMode::Web | PaneMode::Writing
        ) {
            return Ok(PaneProcess::Nothing);
        }
        Ok(match saved.instance_id {
            Some(instance_id) => PaneProcess::Recorded(instance_id),
            // A process the engine never recorded: a start that outran the pane's close ends by
            // closing its own (`finish_pane_start`), and one that was lost on the way is found
            // by the identity it was asked for.
            None => PaneProcess::Unrecorded(saved.instance_key),
        })
    }

    /// Ends the process a closed pane left with the supervisor.
    fn end_process(&mut self, process: PaneProcess) {
        match process {
            PaneProcess::Nothing => {}
            PaneProcess::Recorded(instance_id) => self.close_process(&instance_id),
            PaneProcess::Unrecorded(key) => self.close_unrecorded_process(&key),
        }
    }

    /// Ends the processes of closed panes: those the engine recorded together, the others each.
    pub(crate) fn end_processes(&mut self, processes: Vec<PaneProcess>) {
        let mut recorded = Vec::new();
        for process in processes {
            match process {
                PaneProcess::Recorded(instance_id) => recorded.push(instance_id),
                other => self.end_process(other),
            }
        }
        self.close_processes(recorded);
    }
}

/// What a closed pane leaves with the supervisor.
pub(crate) enum PaneProcess {
    /// Nothing: the pane has no process.
    Nothing,
    /// The process the engine recorded, by its instance id.
    Recorded(String),
    /// A process the engine may not have recorded, by the identity its start asked for.
    Unrecorded(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::testing::MemoryStore;

    #[test]
    fn pane_rule_reads_defaults_through_the_store_port() {
        let mut store = MemoryStore::default();
        store
            .settings
            .insert(setting::TERMINAL_DEFAULT_COLS.into(), json!(132));
        store
            .settings
            .insert(setting::TERMINAL_DEFAULT_ROWS.into(), json!(44));
        store
            .settings
            .insert(setting::RECORD_DEFAULT.into(), json!(false));

        assert_eq!(
            pane_defaults(&store).unwrap(),
            PaneDefaults {
                cols: 132,
                rows: 44,
                record: false,
            }
        );
    }
}
