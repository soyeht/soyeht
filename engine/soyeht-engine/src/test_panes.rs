//! Panes for unit tests: a bare one to build on, and a running terminal with no process behind it.

use crate::{
    core::Core,
    dispatch::Outcome,
    model::{RunningPane, StoredPane},
    outbox,
    pane_observations::SegmentStore,
    panes::persist_new_pane,
    ports::{StorePort, SupervisorPort, testing::FixedClock},
    screen::Screen,
    supervisor_link::tests::short_directory,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::json;
use soyeht_pane_state::{EngineBuild, HarnessIdentity, ObservationPaneKind, RecordedRow};
use soyeht_protocol::{Actor, Pane, PaneMode, Role, Workspace};
use soyeht_ptyd::{
    Error as PtydError,
    wire::{Instance, Output, ProcessKind, Request, Response, Spawn},
    wire_kind,
};
use std::{
    collections::VecDeque,
    path::Path,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// Adds the pane `{label}-pane` to `core`, with its experiment capture `capture`, and returns
/// its id. Its screen is kept under `root`.
pub(crate) fn insert_terminal_pane(
    core: &mut Core,
    root: &Path,
    label: &str,
    capture: bool,
) -> String {
    let pane_id = format!("{label}-pane");
    let pane: Pane = serde_json::from_value(json!({
        "paneId": pane_id, "workspaceId": "workspace", "name": label,
        "cwd": root.display().to_string(), "mode": "terminal", "state": "unknown",
        "source": "none", "confidence": 0.0, "phrase": "Shell active", "generation": 1,
        "cols": 120, "rows": 40, "record": false, "pid": 1,
        "experimentCapture": {"on": capture}, "streamId": format!("{label}-stream"),
    }))
    .unwrap();
    let screen = Screen::open(&root.join("sessions").join(&pane_id), false).unwrap();
    core.panes.insert(
        pane_id.clone(),
        RunningPane {
            stored: StoredPane {
                pane,
                closed: false,
                instance_key: format!("{label}-key"),
                instance_id: Some(format!("{label}-instance")),
                supervisor_id: Some(format!("{label}-supervisor")),
                sequence_base: 0,
            },
            screen,
        },
    );
    pane_id
}

/// A connection that speaks for the agent in the pane `id`.
pub(crate) fn as_agent(core: &mut Core, id: &str, outbox: crate::outbox::Outbox) -> String {
    let connection = core.connect(true, false, outbox).unwrap();
    let client = core.clients.get_mut(&connection).unwrap();
    client.scope = format!("agent:{id}");
    client.actor = Some(Actor {
        role: Role::Agent,
        client: "test".into(),
        device_id: None,
        pane_id: Some(id.into()),
    });
    connection
}

/// A connection of the person at a device, and what it receives.
pub(crate) fn human_client(core: &mut Core) -> (String, crate::outbox::Receiver) {
    let (outbox, received) = crate::outbox::channel();
    let connection = core.connect(true, false, outbox).unwrap();
    core.clients.get_mut(&connection).unwrap().actor = Some(Actor {
        role: Role::HumanDevice,
        client: "test".into(),
        device_id: None,
        pane_id: None,
    });
    (connection, received)
}

/// A core in a new short folder, with a fixed clock and background work run inline, and the
/// workspace `workspace_id` at that folder.
pub(crate) fn core_with_workspace(workspace_id: &str) -> (Core, std::path::PathBuf) {
    let directory = short_directory();
    let mut core = Core::open(&directory).unwrap();
    core.clock = Arc::new(FixedClock(1_000_000));
    core.background = crate::offload::Background::inline();
    insert_workspace(&mut core, workspace_id, &directory);
    (core, directory)
}

/// Stores the workspace `workspace_id` at `folder`.
pub(crate) fn insert_workspace(core: &mut Core, workspace_id: &str, folder: &Path) {
    let workspace = Workspace {
        workspace_id: workspace_id.into(),
        name: "Tasks".into(),
        path: folder.to_string_lossy().into(),
        layout: json!({}),
    };
    StorePort::mutate(&mut core.store, "test", "workspace", "seed", |change| {
        change.insert_workspace(&workspace)?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
}

/// Adds the idle agent pane `id`, ready for work and with no process, to `core` and to its
/// store. Its workspace `workspace_id` must exist.
pub(crate) fn insert_agent_pane(core: &mut Core, root: &Path, id: &str, workspace_id: &str) {
    let state = ready_agent_state();
    let pane = Pane {
        record: true,
        agent: Some(state.public(0)),
        ..pane(id, workspace_id, PaneMode::Agent, &root.to_string_lossy())
    };
    let saved = StoredPane {
        pane,
        closed: false,
        instance_key: format!("{id}-key"),
        instance_id: None,
        supervisor_id: None,
        sequence_base: 0,
    };
    StorePort::mutate(&mut core.store, "test", id, "seed-agent-pane", |change| {
        persist_new_pane(change, &saved, Some(&state))?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
    let screen = Screen::open(&root.join("sessions").join(id), true).unwrap();
    core.panes.insert(
        id.into(),
        RunningPane {
            stored: saved,
            screen,
        },
    );
    core.agents.track(id.into(), state);
}

/// Every row the terminal capture of `pane_id` under `root` recorded, across its segments.
pub(crate) fn replay_rows(root: &Path, pane_id: &str, build: EngineBuild) -> Vec<RecordedRow> {
    SegmentStore::open(
        root,
        pane_id,
        ObservationPaneKind::Terminal,
        HarnessIdentity::Unknown,
        build,
    )
    .unwrap()
    .replay()
    .unwrap()
    .into_iter()
    .flat_map(|segment| segment.rows)
    .collect()
}

/// The state of an agent that is ready for work, with nothing queued or open.
pub(crate) fn ready_agent_state() -> crate::agents::state::State {
    use crate::agents::state::{Phase, State};
    let mut state = State::new(
        soyeht_protocol::HarnessLaunch {
            id: "test".into(),
            name: "Test".into(),
            command: "/test".into(),
            args: Vec::new(),
            version: "1".into(),
            environment: None,
        },
        "digest".into(),
        None,
    )
    .unwrap();
    state.phase = Phase::Ready;
    state.requested_options.clear();
    state
}

/// An idle pane with no optional field set: a test overrides what it exercises with
/// `Pane { name: .., ..pane(..) }`.
pub(crate) fn pane(id: &str, workspace_id: &str, mode: PaneMode, cwd: &str) -> Pane {
    use crate::model::PaneSetup as _;
    Pane {
        phrase: String::new(),
        cols: 80,
        rows: 24,
        experiment_capture: None,
        ..crate::model::new_pane(mode, workspace_id, id, cwd).with_id(id)
    }
}

/// The request to start a terminal process with the instance key `key`.
pub(crate) fn pty_spawn(key: &str) -> Spawn {
    Spawn {
        instance_key: key.into(),
        generation: 1,
        kind: ProcessKind::Pty,
        cwd: "/".into(),
        argv: Vec::new(),
        env: Default::default(),
        cols: 80,
        rows: 24,
    }
}

/// A supervisor that answers each request with `answer`.
pub(crate) struct Answering<F>(pub(crate) F);

impl<F: FnMut(Request) -> soyeht_ptyd::Result<Response> + Send> SupervisorPort for Answering<F> {
    fn request(&mut self, request: Request) -> soyeht_ptyd::Result<Response> {
        (self.0)(request)
    }

    fn supervisor_id(&self) -> &str {
        "answering"
    }

    fn supervisor_generation(&self) -> u32 {
        1
    }
}

/// Answers for one process that ended with `exit_code` (the wire's) and has no output left.
pub(crate) fn ended_process(
    instance_id: &'static str,
    key: &'static str,
    exit_code: Option<i32>,
) -> impl FnMut(Request) -> soyeht_ptyd::Result<Response> + Send {
    move |request| {
        Ok(match request {
            Request::Drain { from_seq, .. } => Response::Output(Output {
                from_seq,
                next_seq: from_seq,
                end_seq: from_seq,
                bytes: String::new(),
                gap: None,
                exited: true,
            }),
            Request::List => Response::Instances(vec![Instance {
                instance_id: instance_id.into(),
                supervisor_id: "answering".into(),
                spawn: pty_spawn(key),
                pid: 7,
                closed: false,
                exit_code,
            }]),
            _ => Response::Ok,
        })
    }
}

/// How long a [`Gate`] is waited at before the wait is called a hang. No test proves anything by
/// it. It is shorter than the time the engine gives a request to the supervisor
/// (`supervisor_handle::DEADLINE`), so a caller that waits for a held request is found even
/// though the engine would give up on the request by itself.
pub(crate) const GATE_HANG: Duration = Duration::from_secs(20);
const _: () = assert!(GATE_HANG.as_secs() < crate::supervisor_handle::DEADLINE.as_secs());

/// A gate that a test double waits at until the test opens it. A call that returns while the gate
/// is closed did not wait for the double, however slow the host is.
#[derive(Clone)]
pub(crate) struct Gate {
    /// The double that waits at it, as a failure names it.
    double: &'static str,
    state: Arc<(Mutex<GateState>, Condvar)>,
}

#[derive(Default)]
struct GateState {
    open: bool,
    arrived: usize,
    gave_up: bool,
}

impl Gate {
    /// A closed gate for the double `double`.
    pub(crate) fn new(double: &'static str) -> Self {
        Self {
            double,
            state: Arc::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, GateState> {
        self.state.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits, with `state`, while `held` says so. True when it gave up.
    fn wait_while(
        &self,
        state: MutexGuard<'_, GateState>,
        held: impl Fn(&GateState) -> bool,
    ) -> bool {
        let (mut state, waited) = self
            .state
            .1
            .wait_timeout_while(state, GATE_HANG, |state| held(state))
            .unwrap_or_else(PoisonError::into_inner);
        state.gave_up |= waited.timed_out();
        waited.timed_out()
    }

    /// The double's side: returns when the gate is open.
    pub(crate) fn wait(&self) {
        let mut state = self.state();
        state.arrived += 1;
        self.state.1.notify_all();
        let gave_up = self.wait_while(state, |state| !state.open);
        assert!(!gave_up, "hung: nothing opened the gate of {}", self.double);
    }

    /// Returns when `count` calls have reached the gate.
    pub(crate) fn wait_for_arrivals(&self, count: usize) {
        let gave_up = self.wait_while(self.state(), |state| state.arrived < count);
        assert!(
            !gave_up,
            "hung: {count} calls never reached the gate of {}",
            self.double
        );
    }

    /// Lets through the calls that wait and the ones to come. It fails when a wait was given up:
    /// something waited for the gate before the test could get here to open it.
    pub(crate) fn open(&self) {
        let mut state = self.state();
        assert!(
            !state.gave_up,
            "hung: a call waited at the closed gate of {} until it gave up",
            self.double
        );
        state.open = true;
        self.state.1.notify_all();
    }
}

/// A supervisor port that lists `features` in its welcome and otherwise is the one it wraps.
pub(crate) struct Featured(pub(crate) Box<dyn SupervisorPort>, pub(crate) Vec<String>);

impl SupervisorPort for Featured {
    fn request(&mut self, request: Request) -> soyeht_ptyd::Result<Response> {
        self.0.request(request)
    }

    fn supervisor_id(&self) -> &str {
        self.0.supervisor_id()
    }

    fn supervisor_generation(&self) -> u32 {
        self.0.supervisor_generation()
    }

    fn supports(&self, feature: &str) -> bool {
        self.1.iter().any(|listed| listed == feature)
    }
}

/// The answer of a supervisor whose process has produced no output since `from_seq`.
pub(crate) fn quiet_read(from_seq: u64) -> Response {
    read_of(from_seq, &[])
}

/// The answer of a supervisor whose process printed `bytes` since `from_seq`, and nothing more.
pub(crate) fn read_of(from_seq: u64, bytes: &[u8]) -> Response {
    let next_seq = from_seq + bytes.len() as u64;
    Response::Output(Output {
        from_seq,
        next_seq,
        end_seq: next_seq,
        bytes: STANDARD.encode(bytes),
        gap: None,
        exited: false,
    })
}

/// Applies the finished background jobs until `job` is no longer running, for a test that runs its
/// jobs on the pool.
pub(crate) fn apply_until_done(core: &mut Core, job: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while core.background.is_active(job) {
        assert!(std::time::Instant::now() < deadline, "{job} never ended");
        core.apply_background();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Applies the finished background jobs until none is running or waiting to be applied, for a
/// test whose jobs start others.
pub(crate) fn apply_until_idle(core: &mut Core) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while core.background.has_work() {
        assert!(std::time::Instant::now() < deadline, "the jobs never ended");
        core.apply_background();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// A supervisor that fails the next spawns with the kinds it is given, starts the one
/// after them, reports `instance-0` as missing when drained, takes every input, and answers the rest with `Ok`.
pub(crate) struct Spawning {
    pub(crate) failures: VecDeque<&'static str>,
    pub(crate) spawns: usize,
    /// The kind every close fails with, when set.
    pub(crate) close_failure: Option<&'static str>,
}

impl SupervisorPort for Spawning {
    fn request(&mut self, request: Request) -> soyeht_ptyd::Result<Response> {
        match request {
            Request::Spawn(config) => {
                self.spawns += 1;
                if let Some(kind) = self.failures.pop_front() {
                    return Err(PtydError::Remote {
                        kind: kind.into(),
                        message: "x".into(),
                    });
                }
                Ok(Response::Instance(Instance {
                    instance_id: format!("instance-{}", self.spawns),
                    supervisor_id: "spawning".into(),
                    spawn: config,
                    pid: 7,
                    closed: false,
                    exit_code: None,
                }))
            }
            Request::Input { bytes, .. } => Ok(Response::Accepted {
                bytes: STANDARD.decode(bytes).unwrap().len(),
            }),
            // The agent's process is gone from the registry: the first drain says so.
            Request::Drain { instance_id, .. } if instance_id == "instance-0" => {
                Err(PtydError::Remote {
                    kind: wire_kind::NOT_FOUND.into(),
                    message: "x".into(),
                })
            }
            Request::Close { .. } if self.close_failure.is_some() => Err(PtydError::Remote {
                kind: self.close_failure.unwrap_or_default().into(),
                message: "x".into(),
            }),
            _ => Ok(Response::Ok),
        }
    }

    fn supervisor_id(&self) -> &str {
        "spawning"
    }

    fn supervisor_generation(&self) -> u32 {
        1
    }
}

/// A core with an agent pane that has a process, linked to a supervisor that fails the
/// next spawns with `failures`; the clock is the test's.
pub(crate) fn core_with_agent(failures: &[&'static str]) -> (Core, std::path::PathBuf) {
    let directory = short_directory();
    let state = crate::test_panes::ready_agent_state();
    let cwd = directory.to_string_lossy().into_owned();
    let pane = Pane {
        record: true,
        agent: Some(state.public(0)),
        ..crate::test_panes::pane("agent", "workspace", PaneMode::Agent, &cwd)
    };
    let saved = StoredPane {
        pane,
        closed: false,
        instance_key: "key".into(),
        instance_id: Some("instance-0".into()),
        supervisor_id: Some("spawning".into()),
        sequence_base: 0,
    };
    let workspace = Workspace {
        workspace_id: "workspace".into(),
        name: "W".into(),
        path: cwd,
        layout: json!({}),
    };
    let mut core = Core::open(&directory).unwrap();
    StorePort::mutate(&mut core.store, "test", "seed", "seed", |change| {
        change.insert_workspace(&workspace)?;
        persist_new_pane(change, &saved, Some(&state))?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
    let screen = Screen::open(&directory.join("sessions/agent"), true).unwrap();
    core.panes.insert(
        "agent".into(),
        RunningPane {
            stored: saved,
            screen,
        },
    );
    core.agents.track("agent".into(), state);
    core.clock = Arc::new(FixedClock(1_000_000));
    // Reads and closes end in the caller, so a tick sees their result.
    core.background = crate::offload::Background::inline();
    core.link_supervisor(Box::new(Spawning {
        failures: failures.iter().copied().collect(),
        spawns: 0,
        close_failure: None,
    }));
    (core, directory)
}

impl Core {
    /// Sends `request` and waits for the answer with the Core lock held, for a test that scripts
    /// the supervisor. No engine code does: `tests/blocking_io_rule.rs` fails on any caller.
    pub(crate) fn pty_request(&mut self, request: Request) -> crate::errors::Result<Response> {
        let supervisor = self.supervisor()?;
        let result = supervisor.call(request);
        self.settle_supervisor(&supervisor, result)
    }
}

/// The state of a ready agent of `harness`, in the mode `current` of the modes `choices` (a value
/// and the kind its harness announces for it).
pub(crate) fn agent_with_modes(
    harness: &str,
    current: &str,
    choices: &[(&str, &str)],
) -> crate::agents::state::State {
    let choices: Vec<_> = choices
        .iter()
        .map(|(value, kind)| json!({"value":value,"name":value,"_meta":{"kind":kind}}))
        .collect();
    agent_with_mode_options(harness, current, json!(choices))
}

/// The state of a ready agent of `harness` in `current`, announcing the mode `options` as given.
fn agent_with_mode_options(
    harness: &str,
    current: &str,
    options: serde_json::Value,
) -> crate::agents::state::State {
    let mut state = ready_agent_state();
    state.launch.id = harness.into();
    state.options = soyeht_acp::config::Options::from_response(&json!({"configOptions":[{
        "id":"mode","name":"Mode","category":"mode","type":"select","currentValue":current,
        "options":options}]}))
    .unwrap();
    state
}

/// The modes the Claude adapter announces, with the kind each carries.
pub(crate) const CLAUDE_MODES: [(&str, &str); 5] = [
    ("default", "standard"),
    ("acceptEdits", "standard"),
    ("plan", "plan"),
    ("auto", "auto_review"),
    ("bypassPermissions", "full_access"),
];

/// The modes the Codex adapter announces: it has no plan mode, and its `read-only` is the
/// standard one that asks before editing outside the workspace.
pub(crate) const CODEX_MODES: [(&str, &str); 3] = [
    ("read-only", "standard"),
    ("agent", "auto_review"),
    ("agent-full-access", "full_access"),
];

/// The state of a ready agent of `harness` in `current`, with the mode selector codex-acp 2.6.0
/// announces to a client that declares the AIR extension (as the engine does): the kind of each
/// mode under `_meta.jetbrains.air`, `workspace-write` among them, and a permission profile of the
/// person's, which has no kind.
pub(crate) fn codex_2_agent(harness: &str, current: &str) -> crate::agents::state::State {
    let sandbox: Vec<_> = [
        ("read-only", "Read-only", "standard"),
        ("workspace-write", "Workspace access", "standard"),
        ("agent", "Auto review", "auto_review"),
        ("agent-full-access", "Full access", "full_access"),
    ]
    .iter()
    .map(|(value, name, kind)| {
        json!({"value":value,"name":name,
            "_meta":{"jetbrains":{"air":{"version":1,"kind":kind}}}})
    })
    .collect();
    agent_with_mode_options(
        harness,
        current,
        json!([
            {"group":"sandbox-modes","name":"Sandbox Modes","options":sandbox},
            {"group":"permission-profiles","name":"Permission Profiles","options":[
                {"value":"permission-profile:work","name":"work"}]}
        ]),
    )
}

/// What an agent announced at `initialize`, with or without the ACP `systemPrompt` capability.
pub(crate) fn initialization(system_prompt: bool) -> soyeht_acp::session::Initialization {
    let capabilities = if system_prompt {
        json!({"systemPrompt": {"mode": {"override": {}}}})
    } else {
        json!({"additionalDirectories": {}})
    };
    soyeht_acp::session::Initialization::parse(&json!({"protocolVersion": 1,
        "agentCapabilities": {"sessionCapabilities": capabilities}}))
    .unwrap()
}

/// An avatar of the library, with the name given.
pub(crate) fn avatar(avatar_id: &str, name: &str) -> soyeht_protocol::Avatar {
    soyeht_protocol::Avatar {
        avatar_id: avatar_id.into(),
        name: name.into(),
        kind: "uploaded".into(),
        source_hash: "a".repeat(64),
        image_provider: None,
        image_model: None,
        voice: None,
        created_at: "2026-11-15T10:00:00Z".into(),
        build: Some(soyeht_protocol::AvatarBuild {
            state: "none".into(),
            failure: None,
            package_hash: None,
            files: None,
        }),
    }
}

/// A local, signed connection that has said `hello`; the receiver keeps its outbox open.
pub(crate) fn handshaken_connection(core: &mut Core) -> (String, outbox::Receiver) {
    let (sender, receiver) = outbox::channel();
    let connection = core.connect(true, true, sender).unwrap();
    let hello = json!({"jsonrpc":"2.0","id":"hello","method":"hello",
        "params":{"client":"test","clientVersion":"1","protocolVersion":1}});
    assert!(matches!(
        core.dispatch(&connection, hello).unwrap(),
        Outcome::Reply(_)
    ));
    (connection, receiver)
}

/// A connection of `role` that has said `hello` (the computer) or been given its actor (a device,
/// with `device` as its id); its notifications are never read.
pub(crate) fn connect_as(core: &mut Core, role: Role, device: Option<&str>) -> String {
    let (outbox, receiver) = outbox::channel();
    std::mem::forget(receiver);
    let connection = core.connect(true, true, outbox).unwrap();
    if role == Role::HumanLocal {
        let hello = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
            "client":"test","clientVersion":"1","protocolVersion":1}});
        core.dispatch(&connection, hello).unwrap();
        return connection;
    }
    let client = core.clients.get_mut(&connection).unwrap();
    client.scope = format!("device:{}", device.unwrap_or("test"));
    client.actor = Some(Actor {
        role,
        client: "test".into(),
        device_id: device.map(str::to_owned),
        pane_id: None,
    });
    connection
}

/// The messages a connection was sent, until it has been quiet for a moment.
pub(crate) fn messages(receiver: &mut outbox::Receiver) -> Vec<serde_json::Value> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let mut found = Vec::new();
    loop {
        let next = runtime.block_on(async {
            tokio::time::timeout(std::time::Duration::from_millis(20), receiver.next()).await
        });
        let Ok(Ok(Some(packet))) = next else {
            return found;
        };
        if let soyeht_protocol::frame::Frame::Json(bytes) = packet.frame {
            found.push(serde_json::from_slice(&bytes).unwrap());
        }
    }
}

/// The method and the params of each of its [`messages`].
pub(crate) fn notifications(receiver: &mut outbox::Receiver) -> Vec<(String, serde_json::Value)> {
    messages(receiver)
        .into_iter()
        .map(|message| {
            let method = message["method"].as_str().unwrap_or("");
            (method.to_owned(), message["params"].clone())
        })
        .collect()
}
