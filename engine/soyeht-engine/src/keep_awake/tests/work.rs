//! The mode that keeps the computer awake only while an agent works (contract 27, section 7),
//! through the engine's own dispatch, its look at the panes and the watch's pass.

use super::*;
use crate::{
    keep_awake::work,
    ports::{Clock, StorePort},
    test_panes,
    tick_due::Next,
};
use soyeht_protocol::{
    PaneState, TerminalHarness,
    limits::{POWER_AGENT_GRACE_SEC, POWER_AGENT_WAITING_HOLD_SEC},
};
use std::sync::atomic::{AtomicI64, Ordering};

const GRACE_MS: i64 = POWER_AGENT_GRACE_SEC as i64 * 1000;
const WAITING_MS: i64 = POWER_AGENT_WAITING_HOLD_SEC as i64 * 1000;
const MODE: &str = setting::POWER_KEEP_AWAKE_ONLY_WHILE_AGENTS_WORK;

/// A clock the test moves.
struct Hands(AtomicI64);

impl Clock for Hands {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// A rig with two agent panes, `first` and `second`, and a clock in the test's hand.
struct Office {
    rig: Rig,
    clock: Arc<Hands>,
}

impl Office {
    fn new() -> Self {
        let mut rig = Rig::new();
        let clock = Arc::new(Hands(AtomicI64::new(1_000_000)));
        rig.core.clock = Arc::clone(&clock) as Arc<dyn Clock>;
        let root = rig.directory.to_path_buf();
        test_panes::insert_workspace(&mut rig.core, "office", &root);
        for pane in ["first", "second"] {
            test_panes::insert_agent_pane(&mut rig.core, &root, pane, "office");
        }
        Self { rig, clock }
    }

    /// The person asks for the lock only while an agent works.
    fn only_while_working() -> Self {
        let mut office = Self::new();
        office.follow_work();
        office
    }

    /// The person chooses the mode that follows the agents' work.
    fn follow_work(&mut self) {
        self.rig.set(MODE, json!(true)).unwrap();
        self.rig
            .set(setting::POWER_KEEP_AWAKE, json!(true))
            .unwrap();
    }

    /// Puts the pane in `state`, with the turn it has in that state open or closed.
    fn state(&mut self, pane: &str, state: PaneState) {
        match state {
            PaneState::Working | PaneState::Cancelling => self.agent(pane).active = Some(prompt()),
            PaneState::Idle => self.agent(pane).active = None,
            _ => {}
        }
        self.rig.core.panes.get_mut(pane).unwrap().stored.pane.state = state;
    }

    fn agent(&mut self, pane: &str) -> &mut crate::agents::state::State {
        &mut self.rig.core.agents.get_mut(pane).unwrap().state
    }

    /// The first agent works and stops, each seen by the tick.
    fn works_and_stops(&mut self) {
        self.state("first", PaneState::Working);
        self.look();
        self.state("first", PaneState::Idle);
        self.look();
    }

    /// A subagent `session` of the pane, still going.
    fn helper(&mut self, pane: &str, session: &str) {
        let run = json!({"row": null, "last_message": null, "finished": false});
        let run = serde_json::from_value(run).unwrap();
        self.agent(pane).subagents.insert(session.into(), run);
    }

    /// The subagent `session` of the pane asks the person something that is not answered.
    fn ask(&mut self, pane: &str, session: &str) {
        let generation = self.rig.core.panes[pane].stored.pane.generation;
        let asked = StorePort::agent_open_requests(&self.rig.core.store, pane).unwrap();
        let request = soyeht_store::agents::NativeRequest {
            request_id: session.into(),
            pane_id: pane.into(),
            generation,
            source_seq: asked.len() as u64,
            native_id: json!(session),
            method: "session/request_permission".into(),
            params: json!({"sessionId": session}),
            public: json!({}),
            expires_ms: i64::MAX,
            result: None,
        };
        StorePort::mutate(&mut self.rig.core.store, "test", session, "ask", |change| {
            soyeht_store::agents::receive(change, &request)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
    }

    fn later(&mut self, milliseconds: i64) {
        self.clock.0.fetch_add(milliseconds, Ordering::SeqCst);
    }

    /// What the tick does with a change: it looks, and the watch makes a pass when woken.
    fn look(&mut self) -> bool {
        work::observe(&mut self.rig.core).unwrap();
        let wake = Arc::clone(&self.rig.core.host.power.wake);
        let woken = runtime().block_on(async {
            tokio::time::timeout(std::time::Duration::from_millis(5), wake.notified())
                .await
                .is_ok()
        });
        if woken {
            self.rig.watch_once();
        }
        woken
    }

    /// The state the clients are told.
    fn told(&mut self) -> (PowerState, Option<PowerPauseReason>) {
        let status = self.rig.status();
        (status.state, status.paused_reason)
    }
}

fn prompt() -> soyeht_protocol::PromptItem {
    serde_json::from_value(json!({
        "promptId": "prompt", "text": "go", "origin": "human", "status": "active",
        "queuedAt": "2026-01-01T00:00:00Z",
    }))
    .unwrap()
}

const HELD: (PowerState, Option<PowerPauseReason>) = (PowerState::Held, None);
/// Kept with no agent at work.
const KEPT: (PowerState, Option<PowerPauseReason>) =
    (PowerState::Held, Some(PowerPauseReason::NoAgentWorking));
const IDLE: (PowerState, Option<PowerPauseReason>) =
    (PowerState::Paused, Some(PowerPauseReason::NoAgentWorking));

#[test]
fn with_no_agent_at_work_nothing_is_held_and_the_state_says_idle() {
    let mut office = Office::only_while_working();
    assert!(!office.rig.held());
    assert_eq!(office.told(), IDLE);
    assert!(
        office.rig.status().keep_awake,
        "the person's request stands"
    );
    assert!(!office.look(), "nothing changed, so nothing is woken");
}

#[test]
fn the_first_agent_at_work_takes_the_lock_and_the_grace_after_the_last_lets_it_go() {
    let mut office = Office::only_while_working();
    office.rig.told_of_state();
    office.state("first", PaneState::Working);
    assert!(office.look());
    assert!(office.rig.held());
    assert_eq!(office.told(), HELD);
    assert_eq!(office.rig.told_of_state(), 1);
    assert!(!office.look(), "still working: nothing to do");

    office.state("second", PaneState::Working);
    office.state("first", PaneState::Idle);
    assert!(!office.look(), "another agent works");

    office.state("second", PaneState::Idle);
    assert!(office.look(), "the grace is told");
    assert_eq!(office.told(), KEPT);
    assert_eq!(office.rig.told_of_state(), 1);
    office.later(GRACE_MS - 1);
    assert!(!office.look());
    assert!(office.rig.held(), "within the grace");
    office.later(1);
    assert!(office.look());
    assert!(!office.rig.held());
    assert_eq!(office.told(), IDLE);
    assert_eq!(office.rig.told_of_state(), 1);
}

#[test]
fn a_new_turn_within_the_grace_keeps_the_lock_and_starts_the_grace_again() {
    let mut office = Office::only_while_working();
    office.works_and_stops();
    office.later(GRACE_MS / 2);
    office.state("first", PaneState::Working);
    office.look();
    assert_eq!(office.told(), HELD);
    office.state("first", PaneState::Idle);
    office.look();
    office.later(GRACE_MS - 1);
    assert!(!office.look());
    assert!(office.rig.held());
}

#[test]
fn the_grace_counts_from_the_look_that_found_the_work_over() {
    let mut office = Office::only_while_working();
    office.state("first", PaneState::Working);
    office.look();
    // A turn longer than the grace during which nothing looked.
    office.later(3 * GRACE_MS);
    office.state("first", PaneState::Idle);
    office.look();
    assert_eq!(office.told(), KEPT);
}

#[test]
fn the_end_of_the_grace_is_a_deadline_of_the_tick() {
    let mut office = Office::only_while_working();
    let due = |office: &Office| {
        let mut next = Next::default();
        office
            .rig
            .core
            .host
            .power
            .due(&mut next, office.rig.core.now_ms());
        next.soonest()
    };
    assert_eq!(due(&office), None, "idle: nothing is waited for");
    office.works_and_stops();
    office.later(1_000);
    let wait = std::time::Duration::from_millis(u64::try_from(GRACE_MS - 1_000).unwrap());
    assert_eq!(due(&office), Some(wait));
    office.later(GRACE_MS);
    office.look();
    assert_eq!(due(&office), None);
}

#[test]
fn a_pane_with_no_turn_and_nothing_queued_is_not_work() {
    let mut office = Office::only_while_working();
    for state in [
        PaneState::Starting,
        PaneState::Idle,
        PaneState::Recovering,
        PaneState::NoSignal,
        PaneState::Unknown,
    ] {
        office.state("first", state.clone());
        assert!(!office.look(), "{state:?}");
    }
    office.state("first", PaneState::Cancelling);
    assert!(office.look());
    assert!(office.rig.held());
}

#[test]
fn an_open_turn_is_work_however_the_pane_reads_unless_its_process_is_gone() {
    let mut office = Office::only_while_working();
    office.agent("first").active = Some(prompt());
    office.state("first", PaneState::Dead);
    assert!(!office.look());
    office.state("first", PaneState::NoSignal);
    assert!(office.look());
    assert_eq!(office.told(), HELD);
}

#[test]
fn a_queued_prompt_a_switch_and_a_start_are_work_of_a_session_that_can_go_on() {
    let switch = serde_json::from_value(json!({
        "user": {"scope": "person", "key": "switch"},
        "from_harness": "one", "to_harness": "two", "candidate_instance_key": "next",
        "previous_queue_paused": false,
    }))
    .unwrap();
    type Change = Box<dyn Fn(&mut Office, bool)>;
    let cases: [(&str, Change); 3] = [
        (
            "queued",
            Box::new(|office, on| {
                let queue = &mut office.agent("first").queue;
                queue.clear();
                queue.extend(on.then(prompt));
            }),
        ),
        (
            "switching",
            Box::new(move |office, on| {
                office.agent("first").harness_switch =
                    on.then(|| crate::agents::state::HarnessSwitchCheckpoint::clone(&switch));
            }),
        ),
        (
            "starting",
            Box::new(|office, on| {
                let job = crate::process_start::pane_start_job("first", "first-key");
                if on {
                    office.rig.core.background.busy(&job);
                } else {
                    office.rig.core.background = crate::offload::Background::inline();
                }
            }),
        ),
    ];
    for (name, change) in cases {
        let mut office = Office::only_while_working();
        office.state("first", PaneState::Recovering);
        change(&mut office, true);
        assert!(office.look(), "{name}");
        assert_eq!(office.told(), HELD, "{name}");
        change(&mut office, false);
        office.look();
        assert_eq!(office.told(), KEPT, "{name}");
    }

    let mut office = Office::only_while_working();
    office.agent("first").queue.push_back(prompt());
    office.agent("first").queue_paused = true;
    assert!(!office.look(), "the person paused the queue");
    office.agent("first").queue_paused = false;
    office.agent("first").phase = crate::agents::state::Phase::NeedsLogin;
    assert!(!office.look(), "nothing runs before a sign-in");
}

#[test]
fn a_move_of_a_session_is_work() {
    let mut office = Office::only_while_working();
    office.rig.core.background.busy("move-pack:one");
    assert!(office.look());
    assert_eq!(office.told(), HELD);
    office.rig.core.background = crate::offload::Background::inline();
    office.look();
    office.later(GRACE_MS);
    office.look();
    assert_eq!(office.told(), IDLE);

    // A part carried in, with no job between two of them.
    let params = json!({"moveId": "one", "artifact": "transcript", "index": 0});
    assert!(
        office.rig.call("move.part.get", params).is_err(),
        "no such move"
    );
    assert!(office.look());
    assert_eq!(office.told(), KEPT);
}

#[test]
fn helpers_that_go_on_after_the_turn_are_work() {
    let mut office = Office::only_while_working();
    office.helper("first", "helper");
    office.state("first", PaneState::Idle);
    assert!(office.look());
    assert_eq!(office.told(), HELD);
}

#[test]
fn helpers_go_on_under_a_parent_that_waits_unless_each_of_them_asks() {
    let mut office = Office::only_while_working();
    office.helper("first", "one");
    office.helper("first", "two");
    office.ask("first", "one");
    office.state("first", PaneState::WaitingForYou);
    office.look();
    assert_eq!(office.told(), HELD, "the other helper goes on");
    office.later(WAITING_MS + GRACE_MS);
    office.look();
    assert_eq!(office.told(), HELD, "for as long as it does");

    office.ask("first", "two");
    office.look();
    office.later(GRACE_MS);
    office.look();
    assert_eq!(office.told(), IDLE, "both ask, and have asked for long");
}

#[test]
fn a_pane_that_waits_for_the_person_keeps_the_computer_for_a_bounded_time() {
    let mut office = Office::only_while_working();
    office.state("first", PaneState::WaitingForYou);
    assert!(office.look());
    assert_eq!(office.told(), KEPT);
    office.later(WAITING_MS - 1);
    assert!(!office.look());
    assert!(office.rig.held());
    office.later(1);
    assert!(office.look());
    assert_eq!(office.told(), IDLE);

    // Another question has its own time, and an answer is followed by the grace.
    office.state("first", PaneState::Idle);
    office.look();
    office.state("first", PaneState::WaitingForYou);
    office.look();
    office.later(WAITING_MS - 1);
    office.state("first", PaneState::Idle);
    office.look();
    office.later(GRACE_MS - 1);
    office.look();
    assert_eq!(office.told(), KEPT);
}

#[test]
fn a_wait_counts_from_when_it_began_whatever_the_mode_was() {
    let mut office = Office::new();
    office.state("first", PaneState::WaitingForYou);
    office.look();
    office.later(WAITING_MS);
    office.follow_work();
    assert!(!office.rig.held());
}

#[test]
fn the_battery_floor_applies_to_an_agent_at_work() {
    let mut office = Office::only_while_working();
    office.rig.on_battery(Some(19));
    office.state("first", PaneState::Working);
    office.look();
    assert!(!office.rig.held());
    assert_eq!(
        office.told(),
        (PowerState::Paused, Some(PowerPauseReason::BatteryFloor))
    );
    office.rig.on_mains();
    office.rig.watch_once();
    assert!(office.rig.held());
}

#[test]
fn the_mode_may_change_while_an_agent_works_or_rests() {
    let mut office = Office::new();
    office.state("first", PaneState::Working);
    office
        .rig
        .set(setting::POWER_KEEP_AWAKE, json!(true))
        .unwrap();
    office.rig.set(MODE, json!(true)).unwrap();
    assert!(office.rig.held(), "an agent works, so the lock stays");
    assert_eq!(office.told(), HELD);

    office.state("first", PaneState::Idle);
    office.look();
    office.later(GRACE_MS);
    office.look();
    assert!(!office.rig.held());

    office.rig.set(MODE, json!(false)).unwrap();
    assert!(
        office.rig.held(),
        "always: held at once with nobody at work"
    );
    office.rig.set(MODE, json!(true)).unwrap();
    assert!(!office.rig.held());

    office
        .rig
        .set(setting::POWER_KEEP_AWAKE, json!(false))
        .unwrap();
    office.state("first", PaneState::Working);
    assert!(!office.look(), "off: the agents are not looked at");
    assert!(!office.rig.held());
}

#[test]
fn a_client_that_only_knows_on_and_off_keeps_the_mode_the_person_chose() {
    let mut office = Office::only_while_working();
    for wish in [false, true] {
        office
            .rig
            .set(setting::POWER_KEEP_AWAKE, json!(wish))
            .unwrap();
    }
    assert_eq!(office.told(), IDLE);
    let mode = office
        .rig
        .call("settings.get", json!({"key": MODE}))
        .unwrap();
    assert_eq!(mode["value"], json!(true));
}

#[test]
fn a_terminal_harness_works_while_it_prints_and_a_plain_shell_does_not() {
    let mut office = Office::only_while_working();
    let root = office.rig.directory.to_path_buf();
    let core = &mut office.rig.core;
    let shell = test_panes::insert_terminal_pane(core, &root, "shell", false);
    let harness = test_panes::insert_terminal_pane(core, &root, "harness", false);
    core.panes
        .get_mut(&harness)
        .unwrap()
        .stored
        .pane
        .terminal_harness = Some(TerminalHarness {
        id: "claude".into(),
        name: "Claude".into(),
        version: None,
    });

    work::note_output(&mut office.rig.core, &shell);
    assert!(!office.look());
    work::note_output(&mut office.rig.core, &harness);
    assert!(office.look());
    assert!(office.rig.held());

    office.later(GRACE_MS - 1);
    work::note_output(&mut office.rig.core, &harness);
    office.later(GRACE_MS - 1);
    assert!(!office.look(), "it printed again");
    office.later(1);
    assert!(office.look());
    assert!(!office.rig.held());
}

#[test]
fn a_refusal_is_not_logged_again_after_the_agents_rest() {
    let mut office = Office::only_while_working();
    office.rig.system.lock().unwrap().refuse = Some(power::Error::Refused);
    office.state("first", PaneState::Working);
    let Office { rig, clock } = office;
    let core = rig.core;
    let shared: Shared = Arc::new(Mutex::new(core));
    let runtime = runtime();
    let mut failures = Streak::once();
    let mut round_in = |state: PaneState, later: i64| {
        clock.0.fetch_add(later, Ordering::SeqCst);
        shared
            .lock()
            .unwrap()
            .panes
            .get_mut("first")
            .unwrap()
            .stored
            .pane
            .state = state;
        runtime.block_on(round(&shared, &mut failures)).to_log
    };
    assert!(round_in(PaneState::Working, 0).is_some());
    // The round that finds it stopped, and the one after the grace, which only lets go.
    round_in(PaneState::Idle, 0);
    assert_eq!(round_in(PaneState::Idle, GRACE_MS), None);
    assert_eq!(round_in(PaneState::Working, 0), None, "the same refusal");
}
