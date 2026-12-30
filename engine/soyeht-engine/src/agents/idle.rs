//! Idle agents cost nothing. An agent that is ready, has no turn, no queued
//! work, no operation and no open request needs nothing from the engine until
//! its state is committed or an open request expires, and one whose queued work
//! all waits for a draft, until that hold ends. The tick still reads
//! the agent's output, at the idle pace of `read_ahead` (ADR 0119), but it
//! skips the whole advance pass: no SQL, no state clones and no deadline checks.
//!
//! The rule is event driven. `Idle::touch` runs on every committed change of
//! the agent's state, and a pass settles the agent only after it changed
//! nothing and the durable inputs it reads (open requests, outbox) were empty.

use super::{
    Running,
    state::{Phase, State},
};
use crate::{
    core::Core,
    errors::{self, Result},
    ports::StorePort,
    streak::Streak,
    tick_due::{Next, Pause},
};
use std::collections::{BTreeMap, BTreeSet};

/// What the engine remembers between ticks so an idle agent is not re-read.
#[derive(Default)]
pub struct Idle {
    /// Counts committed changes of this agent's state.
    revision: u64,
    /// The agent needs no advance pass before this time, unless it changes.
    quiet_until_ms: Option<i64>,
    /// The last output position confirmed to the supervisor.
    acknowledged: Option<(String, u64)>,
    /// Ended inline terminals whose final position has been acknowledged to the supervisor.
    acknowledged_terminals: BTreeSet<String>,
    /// Supervisor processes already told to close; a close is sent once.
    closed: BTreeSet<String>,
    /// The pace of the closes of the processes this agent retired, while the supervisor refuses
    /// them.
    retired_close: Retry,
    /// The pace of the end of a draft hold, while it fails.
    pub(super) draft_end: Retry,
    /// The short waits under way: the stamp each began with, and when that was in the time the
    /// engine was awake.
    pub(super) waits: BTreeMap<&'static str, (i64, i64)>,
}

/// A step of one agent that failed: its failures, and when it is tried again.
pub(super) struct Retry {
    streak: Streak,
    pause: Pause,
}

impl Default for Retry {
    fn default() -> Self {
        Self {
            streak: Streak::retrying(250, 4_000),
            pause: Pause::default(),
        }
    }
}

impl Retry {
    /// Whether the step may be tried at `now_ms`.
    pub(super) fn is_due(&self, now_ms: i64) -> bool {
        self.pause.is_over(now_ms)
    }

    /// Reports when the next try is due to `next`.
    pub(super) fn due(&self, next: &mut Next, now_ms: i64) {
        self.pause.due(next, now_ms);
    }

    /// Counts a failure and delays the next try. Returns whether to log it: the first, and each
    /// change of kind.
    pub(super) fn failed(&mut self, now_ms: i64, kind: &str) -> bool {
        let log = self.streak.fail(kind);
        self.pause = Pause::new(now_ms, self.streak.next_delay_ms());
        log
    }

    pub(super) fn succeeded(&mut self) {
        self.streak.succeed();
        self.pause = Pause::default();
    }
}

impl Idle {
    /// The agent's state changed: it must be advanced again.
    pub(crate) fn touch(&mut self) {
        self.revision += 1;
        self.quiet_until_ms = None;
    }

    /// True once per distinct position of one process. Acknowledging again
    /// changes nothing for the supervisor.
    pub(crate) fn needs_acknowledgement(&mut self, instance_id: &str, seq: u64) -> bool {
        let position = (instance_id.to_owned(), seq);
        if self.acknowledged.as_ref() == Some(&position) {
            return false;
        }
        self.acknowledged = Some(position);
        true
    }

    /// True once per ended inline terminal; forgotten when the terminal leaves the state.
    pub(crate) fn acknowledge_ended_terminal(&mut self, terminal_id: &str) -> bool {
        self.acknowledged_terminals.insert(terminal_id.to_owned())
    }

    /// Drops acknowledged terminals that are no longer in the agent's state.
    pub(crate) fn retain_acknowledged_terminals(&mut self, keep: impl Fn(&str) -> bool) {
        self.acknowledged_terminals.retain(|id| keep(id));
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Reports to `next` when the retired processes may be closed again.
    pub(crate) fn retired_close_next(&self, next: &mut Next, now_ms: i64) {
        self.retired_close.due(next, now_ms);
    }

    /// Whether the retired processes may be closed now.
    pub(crate) fn retired_close_due(&self, now_ms: i64) -> bool {
        self.retired_close.is_due(now_ms)
    }

    /// Counts a refused close and delays the next. Returns whether to log it: the first, and each
    /// change of kind.
    pub(crate) fn retired_close_refused(&mut self, now_ms: i64, kind: &str) -> bool {
        self.retired_close.failed(now_ms, kind)
    }

    /// Ends the streak of refused closes.
    pub(crate) fn retired_close_done(&mut self) {
        self.retired_close.succeeded();
    }

    pub(crate) fn already_closed(&self, instance_id: &str) -> bool {
        self.closed.contains(instance_id)
    }

    pub(crate) fn mark_closed(&mut self, instance_id: String) {
        self.closed.insert(instance_id);
    }
}

/// Counts clones of the agent state in tests, so a tick that copies it is
/// caught. It is zero-sized and does nothing outside tests.
#[derive(Debug, Default)]
pub struct CloneProbe;

impl Clone for CloneProbe {
    fn clone(&self) -> Self {
        #[cfg(test)]
        tests::CLONES.with(|count| count.set(count.get() + 1));
        Self
    }
}

/// Whether the state itself leaves the advance pass nothing to do. Open
/// requests and the outbox are durable and are checked separately.
fn has_nothing_to_advance(state: &State) -> bool {
    matches!(state.phase, Phase::Ready | Phase::NeedsLogin)
        && state.active.is_none()
        && state.operation.is_none()
        && (state.phase != Phase::Ready || state.requested_options.is_empty())
        && state.cancel_at_ms.is_none()
        && state.probe_started_ms.is_none()
        && state.login_pane_id.is_none()
        && state.unconfirmed_login_pane_id.is_none()
        && state.terminals.is_empty()
        && state.client.pending.is_empty()
        && state.harness_switch.is_none()
}

impl Running {
    /// True while the agent is settled and no request of it can have expired.
    pub(crate) fn is_settled(&self, now_ms: i64) -> bool {
        self.idle.quiet_until_ms.is_some_and(|until| now_ms < until)
    }
}

impl Core {
    /// Whether the poll of the agent `pane` can wait. It is at rest and nothing needs it: no mark
    /// of the watch, no read that ended and waits to be taken. It then waits for its pace, or,
    /// with the watch heard, for the notice that marks it.
    pub(crate) fn agent_may_rest(&self, pane: &str) -> bool {
        let owner = crate::read_ahead::agent(pane);
        self.agents
            .get(pane)
            .is_some_and(|agent| agent.is_settled(self.now_ms()))
            && !self.pane_marked(pane)
            && !self.read_ready(&owner)
            && (self.reads_paused(&owner) || self.watch.is_active())
    }

    /// When the tick must poll the agent of `pane`: now unless it may rest, and then when an open
    /// request of it can expire, or, while no watch is heard, when its pause ends.
    pub(crate) fn agent_poll_due(&self, pane: &str, next: &mut Next, now: i64) {
        let Some(agent) = self.agents.get(pane) else {
            return;
        };
        if agent.state.phase == Phase::Faulted {
            if self.faulted_agent_has_work(pane) {
                next.now();
            }
            return;
        }
        if !self.agent_may_rest(pane) {
            return next.now();
        }
        if let Some(until) = agent.idle.quiet_until_ms {
            next.at_ms(now, until);
        }
        if let Some(until) = self.reads_paused_until(&crate::read_ahead::agent(pane))
            && !self.watch.is_active()
        {
            next.at_ms(now, until);
        }
    }

    /// Settles the agent after an advance pass that committed nothing.
    /// `revision` is the agent's revision before the pass.
    pub(crate) fn settle_agent(&mut self, pane: &str, revision: u64) -> Result<()> {
        let Some(agent) = self.agents.get(pane) else {
            return Ok(());
        };
        if agent.idle.revision != revision || !has_nothing_to_advance(&agent.state) {
            return Ok(());
        }
        let open = self
            .store
            .agent_open_requests(pane)
            .map_err(errors::storage)?;
        let ready = agent.state.phase == Phase::Ready;
        let held_until = ready
            .then(|| agent.state.held_until(self.now_ms()))
            .flatten();
        if (ready && agent.state.queued_work() && open.is_empty() && held_until.is_none())
            || open
                .iter()
                .any(|r| r.method.starts_with("fs/") || r.method.starts_with("terminal/"))
            || !self
                .store
                .agent_outbox(pane)
                .map_err(errors::storage)?
                .is_empty()
        {
            return Ok(());
        }
        // An open question waits for a person and held work for the end of a draft; only their
        // deadlines need a tick.
        let wake = open.iter().map(|r| r.expires_ms).chain(held_until).min();
        errors::invariant(
            self.agents.get_mut(pane),
            "Agent runtime disappeared while settling",
        )?
        .idle
        .quiet_until_ms = Some(wake.unwrap_or(i64::MAX));
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{
        model::{RunningPane, StoredPane},
        ports::{
            SupervisorPort,
            testing::{EmptyPortScan, FixedClock},
        },
        screen::Screen,
    };
    use soyeht_protocol::Pane;
    use soyeht_ptyd::wire::{Request, Response};
    use std::{
        cell::Cell,
        fs,
        sync::{Arc, Mutex},
    };
    use uuid::Uuid;

    thread_local! {
        pub(in crate::agents) static CLONES: Cell<u64> = const { Cell::new(0) };
    }

    /// Answers like a supervisor whose process has produced no output, after `delay`, and
    /// counts the requests of each kind that arrived.
    fn quiet_supervisor(
        counters: [Arc<Mutex<u64>>; 3],
        delay: std::time::Duration,
    ) -> impl SupervisorPort {
        let [drains, acknowledgements, others] = counters;
        crate::test_panes::Answering(move |request| {
            std::thread::sleep(delay);
            let count = match request {
                Request::Drain { .. } => &drains,
                Request::Ack { .. } => &acknowledgements,
                _ => &others,
            };
            *count.lock().unwrap() += 1;
            Ok(match request {
                Request::Drain { from_seq, .. } => crate::test_panes::quiet_read(from_seq),
                _ => Response::Ok,
            })
        })
    }

    #[test]
    fn a_paused_queue_lets_the_prompt_a_move_starts_with_run_and_nothing_else() {
        let mut state = ready_state();
        state.queue_paused = true;
        let at = "2026-12-17T00:00:00Z".to_owned();
        state
            .enqueue_identified(
                "continuation:move:one".into(),
                "package".into(),
                soyeht_protocol::PromptOrigin::Automatic,
                at.clone(),
            )
            .unwrap();
        state
            .enqueue_identified(
                "queued-before".into(),
                "later".into(),
                soyeht_protocol::PromptOrigin::Human,
                at,
            )
            .unwrap();
        assert!(state.move_prompt_waits());
        let first = state.take_next(1, 0, false).unwrap().unwrap();
        assert_eq!(first.prompt_id, "continuation:move:one");
        // The person's own prompt waits for them to resume the queue.
        state.active = None;
        assert!(!state.move_prompt_waits());
        assert!(state.take_next(1, 0, false).unwrap().is_none());
    }

    /// An agent that is ready for work, with nothing queued or open.
    pub(in crate::agents) fn ready_state() -> State {
        let launch = serde_json::json!({
            "id": "test", "name": "Test", "command": "/test", "args": [], "version": "1"
        });
        let mut state = State::new(
            serde_json::from_value(launch).unwrap(),
            "digest".into(),
            None,
        )
        .unwrap();
        state.phase = Phase::Ready;
        state.session_id = Some("session".into());
        state.requested_options.clear();
        state
    }

    fn idle_core(panes: usize) -> (Core, [Arc<Mutex<u64>>; 3], std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("soyeht-idle-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let mut core = Core::open(&root).unwrap();
        core.clock = Arc::new(FixedClock(0));
        core.web = crate::web::Service::new(Box::new(EmptyPortScan));
        // Reads end in the caller, so a tick takes the read it started.
        core.background = crate::offload::Background::inline();
        let counters: [Arc<Mutex<u64>>; 3] = Default::default();
        core.link_supervisor(Box::new(quiet_supervisor(
            counters.clone(),
            std::time::Duration::ZERO,
        )));
        for index in 0..panes {
            let id = format!("agent-{index}");
            let pane: Pane = serde_json::from_value(serde_json::json!({
                "paneId": id, "workspaceId": "workspace", "name": id,
                "cwd": root.display().to_string(), "mode": "agent", "state": "idle",
                "source": "protocol", "confidence": 1.0, "phrase": "Waiting",
                "generation": 1, "cols": 80, "rows": 24, "record": true, "pid": 1,
            }))
            .unwrap();
            let screen = Screen::open(&root.join("sessions").join(&id), true).unwrap();
            core.panes.insert(
                id.clone(),
                RunningPane {
                    stored: StoredPane {
                        pane,
                        closed: false,
                        instance_key: format!("key-{index}"),
                        instance_id: Some(format!("instance-{index}")),
                        supervisor_id: Some("idle-supervisor".into()),
                        sequence_base: 0,
                    },
                    screen,
                },
            );
            core.agents.track(id, ready_state());
        }
        (core, counters, root)
    }

    fn total(counter: &Arc<Mutex<u64>>) -> u64 {
        *counter.lock().unwrap()
    }

    /// The regression guard for the idle engine. Ticks with settled agents
    /// run no SQL, copy no agent state, send no acknowledgement and read each
    /// agent only at the idle pace (`read_ahead`); and a change of an agent
    /// wakes it again.
    #[test]
    fn an_idle_tick_runs_no_sql_and_clones_no_agent_state() {
        let (mut core, [drains, acknowledgements, others], root) = idle_core(3);
        // The first ticks verify each agent is idle and settle it; the one after finds its
        // read empty and leaves it alone.
        for _ in 0..4 {
            core.poll_output().unwrap();
        }
        assert!(core.agents.values().all(|a| a.is_settled(core.now_ms())));
        let statements = soyeht_store::test_support::statements_started();
        let clones = CLONES.with(Cell::get);
        let (drained, acknowledged, other) =
            (total(&drains), total(&acknowledgements), total(&others));

        for _ in 0..50 {
            core.poll_output().unwrap();
        }

        assert_eq!(
            soyeht_store::test_support::statements_started() - statements,
            0,
            "an idle tick ran SQL"
        );
        assert_eq!(
            CLONES.with(Cell::get) - clones,
            0,
            "an idle tick cloned an agent state"
        );
        assert_eq!(
            total(&drains) - drained,
            0,
            "an idle agent was read on every tick"
        );
        assert_eq!(total(&acknowledgements) - acknowledged, 0);
        assert_eq!(total(&others) - other, 0);

        // When the idle pace has passed, each agent is read once and left alone again.
        core.clock = Arc::new(FixedClock(crate::read_ahead::IDLE_PACE_MS));
        for _ in 0..50 {
            core.poll_output().unwrap();
        }
        assert_eq!(total(&drains) - drained, 3, "one read per agent per pace");
        assert!(core.agents.values().all(|a| a.is_settled(core.now_ms())));

        let mut changed = core.agent_state("agent-1").unwrap();
        changed.queue_paused = true;
        core.replace_agent_state("agent-1", changed).unwrap();
        assert!(!core.agents.agent("agent-1").is_settled(core.now_ms()));
        assert!(core.agents.agent("agent-0").is_settled(core.now_ms()));
        // The agent that changed is read at once, not at the idle pace.
        let before = total(&drains);
        core.poll_output().unwrap();
        assert!(total(&drains) > before, "the changed agent was not read");
        crate::test_paths::remove_after(core, root);
    }

    /// What the tick would wait for the agent `pane`, from `agent_poll_due`.
    fn poll_due(core: &Core, pane: &str) -> Option<std::time::Duration> {
        let mut next = Next::default();
        core.agent_poll_due(pane, &mut next, core.now_ms());
        next.soonest()
    }

    #[test]
    fn a_settled_agent_is_read_on_a_pace_without_the_watch_and_on_a_notice_with_it() {
        let (mut core, [drains, ..], root) = idle_core(1);
        assert_eq!(
            poll_due(&core, "agent-0"),
            Some(std::time::Duration::ZERO),
            "not at rest"
        );
        for _ in 0..4 {
            core.poll_output().unwrap();
        }
        assert!(core.agents.agent("agent-0").is_settled(core.now_ms()));

        // Without the watch it is read once per pace.
        assert_eq!(
            poll_due(&core, "agent-0"),
            Some(std::time::Duration::from_millis(
                u64::try_from(crate::read_ahead::IDLE_PACE_MS).unwrap()
            ))
        );

        // With it, nothing but a notice, a read that ended or an open request's expiry (none
        // here) needs the tick, and the pace no longer reads it.
        core.watch.pretend_active();
        core.clock = Arc::new(FixedClock(crate::read_ahead::IDLE_PACE_MS));
        for _ in 0..50 {
            core.poll_output().unwrap();
        }
        let read = total(&drains);
        core.clock = Arc::new(FixedClock(10 * crate::read_ahead::IDLE_PACE_MS));
        for _ in 0..50 {
            core.poll_output().unwrap();
        }
        assert_eq!(total(&drains), read, "a settled agent was read on a pace");
        assert!(poll_due(&core, "agent-0").unwrap() > std::time::Duration::from_secs(3_600));

        core.watch.pretend_notice("instance-0", 5);
        assert_eq!(poll_due(&core, "agent-0"), Some(std::time::Duration::ZERO));
        crate::test_paths::remove_after(core, root);
    }

    fn retired(instance_id: &str, supervisor_id: &str) -> super::super::state::RetiredAgentProcess {
        super::super::state::RetiredAgentProcess {
            instance_key: format!("key-{instance_id}"),
            instance_id: instance_id.into(),
            supervisor_id: supervisor_id.into(),
        }
    }

    #[test]
    fn a_slow_supervisor_does_not_hold_the_tick_of_an_agent() {
        use crate::test_panes::{Answering, Gate, core_with_agent, quiet_read};
        let (mut core, directory) = core_with_agent(&[]);
        let gate = Gate::new("the supervisor");
        let held = gate.clone();
        let closed = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&closed);
        core.background = crate::offload::Background::default();
        core.link_supervisor(Box::new(Answering(move |request| {
            held.wait();
            Ok(match request {
                Request::Close { instance_id } => {
                    record.lock().unwrap().push(instance_id);
                    Response::Ok
                }
                Request::Drain { from_seq, .. } => quiet_read(from_seq),
                _ => Response::Ok,
            })
        })));
        // The port is "answering", and so is the supervisor of the retired process.
        core.agents
            .get_mut("agent")
            .unwrap()
            .state
            .retired_processes
            .push(retired("old", "answering"));

        // The tick starts the read of the agent and the close of the retired process, and goes
        // on with no wait for either.
        core.poll_output().unwrap();
        assert!(core.background.is_active("retired:agent"));
        assert!(core.background.is_active("read:agent:agent"));
        // Nor does a later tick wait while one of them is inside the supervisor.
        gate.wait_for_arrivals(1);
        for _ in 0..3 {
            core.poll_output().unwrap();
        }
        assert!(closed.lock().unwrap().is_empty());
        gate.open();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !core
            .agents
            .agent("agent")
            .state
            .retired_processes
            .is_empty()
        {
            assert!(
                std::time::Instant::now() < deadline,
                "hung: the close never settled"
            );
            core.poll_output().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(*closed.lock().unwrap(), ["old"]);
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn a_retired_process_leaves_the_ledger_once_it_is_closed_and_not_before() {
        use crate::test_panes::{Spawning, core_with_agent};
        let (mut core, directory) = core_with_agent(&[]);
        let ledger = |core: &Core| -> Vec<String> {
            core.agents
                .agent("agent")
                .state
                .retired_processes
                .iter()
                .map(|process| process.instance_id.clone())
                .collect()
        };
        core.agents
            .get_mut("agent")
            .unwrap()
            .state
            .retired_processes
            .extend([retired("mine", "spawning"), retired("gone", "dead")]);
        core.link_supervisor(Box::new(Spawning {
            failures: Default::default(),
            spawns: 0,
            close_failure: Some("refused"),
        }));

        // The supervisor refuses the close: the process stays, and the one of a supervisor that
        // is gone is forgotten.
        core.cleanup_retired_agent_processes().unwrap();
        assert_eq!(ledger(&core), ["mine"]);

        core.link_supervisor(Box::new(Spawning {
            failures: Default::default(),
            spawns: 0,
            close_failure: None,
        }));
        // The refusal delayed the next try; when it is due, the close is sent.
        core.clock = Arc::new(FixedClock(1_100_000));
        core.cleanup_retired_agent_processes().unwrap();
        assert!(ledger(&core).is_empty());
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn a_close_the_supervisor_keeps_refusing_is_tried_again_after_a_delay_not_on_every_tick() {
        use crate::test_panes::{Answering, core_with_agent};
        let (mut core, directory) = core_with_agent(&[]);
        core.background = crate::offload::Background::inline();
        let asked = Arc::new(Mutex::new(0_u32));
        let count = Arc::clone(&asked);
        core.link_supervisor(Box::new(Answering(move |request| {
            if matches!(request, Request::Close { .. }) {
                *count.lock().unwrap() += 1;
                return Err(soyeht_ptyd::Error::Remote {
                    kind: "refused".into(),
                    message: "refused".into(),
                });
            }
            Ok(Response::Ok)
        })));
        core.agents
            .get_mut("agent")
            .unwrap()
            .state
            .retired_processes
            .push(retired("mine", "answering"));

        for _ in 0..20 {
            core.cleanup_retired_agent_processes().unwrap();
        }
        assert_eq!(
            *asked.lock().unwrap(),
            1,
            "a refused close was sent on every tick"
        );

        // After the delay it is tried again, and the delay grows.
        core.clock = Arc::new(FixedClock(1_000_000 + 10_000));
        core.cleanup_retired_agent_processes().unwrap();
        assert_eq!(*asked.lock().unwrap(), 2);
        core.clock = Arc::new(FixedClock(1_000_000 + 10_000 + 300));
        core.cleanup_retired_agent_processes().unwrap();
        assert_eq!(*asked.lock().unwrap(), 2);
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn an_agent_whose_queued_work_a_draft_holds_rests_until_the_hold_ends() {
        let (mut core, _, root) = idle_core(1);
        let until = core.now_ms() + 10_000;
        let mut state = core.agent_state("agent-0").unwrap();
        state
            .enqueue(
                "do work".into(),
                soyeht_protocol::PromptOrigin::Automatic,
                "fixed".into(),
            )
            .unwrap();
        state.draft_until_ms = until;
        core.replace_agent_state("agent-0", state).unwrap();
        for _ in 0..3 {
            core.poll_output().unwrap();
        }
        let agent = core.agents.agent("agent-0");
        assert!(agent.is_settled(core.now_ms()));
        assert!(
            !agent.is_settled(until),
            "it must be advanced when the hold ends"
        );
        crate::test_paths::remove_after(core, root);
    }

    /// Makes `agent-1` owe the close of a process it retired.
    fn retire_a_process(core: &mut Core) -> &mut Running {
        let agent = core.agents.get_mut("agent-1").unwrap();
        agent
            .state
            .retired_processes
            .push(super::super::state::RetiredAgentProcess {
                instance_key: "old-key".into(),
                instance_id: "old-instance".into(),
                supervisor_id: "idle-supervisor".into(),
            });
        agent
    }

    #[test]
    fn cleanup_visits_only_agents_that_retired_a_process() {
        let (mut core, _, root) = idle_core(2);
        assert!(core.agents.panes_with_retired_processes().is_empty());
        retire_a_process(&mut core);
        assert_eq!(core.agents.panes_with_retired_processes(), ["agent-1"]);
        crate::test_paths::remove_after(core, root);
    }

    #[test]
    fn a_refused_close_of_a_retired_process_is_a_deadline_of_the_tick() {
        let (mut core, _, root) = idle_core(2);
        let now = core.now_ms();
        let mut next = Next::default();
        core.agents.retired_processes_due(&mut next, now);
        assert_eq!(next.soonest(), None, "nothing is retired");

        retire_a_process(&mut core)
            .idle
            .retired_close_refused(now, "refused");
        core.agents.retired_processes_due(&mut next, now);
        assert_eq!(
            next.soonest(),
            Some(std::time::Duration::from_millis(500)),
            "the delay a refusal left"
        );
        crate::test_paths::remove_after(core, root);
    }

    #[test]
    fn acknowledgement_and_close_are_sent_once_per_position() {
        let mut idle = Idle::default();
        assert!(idle.needs_acknowledgement("a", 4));
        assert!(!idle.needs_acknowledgement("a", 4));
        assert!(idle.needs_acknowledgement("a", 5));
        assert!(idle.needs_acknowledgement("b", 5));
        assert!(!idle.already_closed("a"));
        idle.mark_closed("a".into());
        assert!(idle.already_closed("a"));
    }

    #[test]
    fn a_clock_step_back_does_not_freeze_an_idle_retry() {
        let start = 10_000_000;
        let mut idle = Idle::default();
        assert!(idle.retired_close_refused(start, "refused"));
        assert!(!idle.retired_close_due(start));
        let earlier = start - 3_600_000;
        assert!(idle.retired_close_due(earlier));
        let mut next = Next::default();
        idle.retired_close_next(&mut next, earlier);
        assert_eq!(next.soonest(), Some(std::time::Duration::ZERO));
    }

    #[test]
    fn stopped_and_needs_login_agents_ask_for_no_tick_once_settled() {
        use soyeht_protocol::PromptOrigin;
        use std::time::Duration;
        let (mut core, root) = crate::tick_due::tests::quiet_core();
        crate::test_panes::insert_workspace(&mut core, "w", &root);
        crate::test_panes::insert_agent_pane(&mut core, &root, "a", "w");
        let stored = &mut core.panes.get_mut("a").unwrap().stored;
        (stored.instance_id, stored.supervisor_id) = (Some("i".into()), Some("answering".into()));
        let mut state = core.agent_state("a").unwrap();
        let set = |core: &mut Core, state: &State| {
            core.replace_agent_state("a", state.clone()).unwrap();
            poll_due(core, "a")
        };
        state.phase = Phase::Faulted;
        assert_eq!(set(&mut core, &state), Some(Duration::ZERO));
        (0..4).for_each(|_| core.poll_output().unwrap());
        assert_eq!(poll_due(&core, "a"), None);
        assert_eq!(crate::tick_due::wait(&core), crate::tick_due::CEILING);
        state.login_pane_id = Some("login".into());
        assert_eq!(set(&mut core, &state), Some(Duration::ZERO));
        state.login_pane_id = None;
        assert_eq!(set(&mut core, &state), None);
        state.phase = Phase::NeedsLogin;
        state
            .enqueue("hi".into(), PromptOrigin::Human, "t".into())
            .unwrap();
        assert_eq!(set(&mut core, &state), Some(Duration::ZERO));
        core.watch.pretend_active();
        (0..4).for_each(|_| core.poll_output().unwrap());
        assert!(core.agents.agent("a").is_settled(core.now_ms()));
        assert!(poll_due(&core, "a").unwrap() > Duration::from_secs(3_600));
        assert!(crate::tick_due::wait(&core) > Duration::from_millis(500));
        state.phase = Phase::RestartAfterProbe;
        assert_eq!(set(&mut core, &state), Some(Duration::ZERO));
        crate::test_paths::remove_after(core, root);
    }
}
