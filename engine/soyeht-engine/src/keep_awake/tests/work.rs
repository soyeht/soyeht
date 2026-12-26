//! The mode that keeps the computer awake only while an agent works (contract 27, section 7),
//! through the engine's own dispatch, its look at the panes and the watch's pass.

use super::*;
use crate::{
    agents::{questions::QUESTION_TIMEOUT_MS, state::Phase},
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
    /// How many native requests the harnesses have sent.
    requests: u64,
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
        Self {
            rig,
            clock,
            requests: 0,
        }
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

    /// A native request `id` of the subagent `session`, of `method`, that is not answered.
    fn open(&mut self, pane: &str, id: &str, session: &str, method: &str) {
        let generation = self.rig.core.panes[pane].stored.pane.generation;
        self.requests += 1;
        let request = soyeht_store::agents::NativeRequest {
            request_id: id.into(),
            pane_id: pane.into(),
            generation,
            source_seq: self.requests,
            native_id: json!(id),
            method: method.into(),
            params: json!({"sessionId": session}),
            public: json!({}),
            expires_ms: self.rig.core.now_ms() + QUESTION_TIMEOUT_MS,
            result: None,
        };
        StorePort::mutate(&mut self.rig.core.store, "test", id, "open", |change| {
            soyeht_store::agents::receive(change, &request)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
    }

    /// The subagent `session` of the pane asks the person something.
    fn ask(&mut self, pane: &str, session: &str) {
        self.open(pane, session, session, "session/request_permission");
    }

    /// The pane's agent asks the person the question `id`, and waits.
    fn question(&mut self, pane: &str, id: &str) {
        self.ask(pane, id);
        self.state(pane, PaneState::WaitingForYou);
    }

    fn answer(&mut self, id: &str) {
        StorePort::mutate(&mut self.rig.core.store, "answer", id, "answer", |change| {
            soyeht_store::agents::answer(change, id, &json!({}))?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
    }

    /// Adds a terminal pane running a known harness.
    fn harness_terminal(&mut self, name: &str) -> String {
        let root = self.rig.directory.to_path_buf();
        let id = test_panes::insert_terminal_pane(&mut self.rig.core, &root, name, false);
        let pane = &mut self.rig.core.panes.get_mut(&id).unwrap().stored.pane;
        pane.terminal_harness = Some(TerminalHarness {
            id: "claude".into(),
            name: "Claude".into(),
            version: None,
        });
        id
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

    /// The state the clients are told, and whether with a time of release.
    fn told(&mut self) -> Told {
        let status = self.rig.status();
        (
            status.state,
            status.paused_reason,
            status.release_at.is_some(),
        )
    }

    /// The time of release the clients are told, as the engine's clock reads it.
    fn release_ms(&mut self) -> Option<i64> {
        let at = self.rig.status().release_at?;
        let at = chrono::DateTime::parse_from_rfc3339(&at).unwrap();
        Some(at.timestamp_millis())
    }
}

fn prompt() -> soyeht_protocol::PromptItem {
    serde_json::from_value(json!({
        "promptId": "prompt", "text": "go", "origin": "human", "status": "active",
        "queuedAt": "2026-01-01T00:00:00Z",
    }))
    .unwrap()
}

type Told = (PowerState, Option<PowerPauseReason>, bool);

const HELD: Told = (PowerState::Held, None, false);
/// Kept with no agent at work, until a time.
const KEPT: Told = (PowerState::Held, None, true);
const IDLE: Told = (
    PowerState::Paused,
    Some(PowerPauseReason::NoAgentWorking),
    false,
);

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
    let release = office.rig.core.now_ms() + GRACE_MS;
    assert_eq!(office.release_ms(), Some(release));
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
    office.agent("first").active = Some(prompt());
    for phase in [Phase::NeedsLogin, Phase::Faulted] {
        office.agent("first").phase = phase;
        assert!(!office.look(), "nothing runs before a sign-in or a restart");
    }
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

    // A part carried out, with no job between two of them. A request that is refused is no sign.
    let params = json!({"moveId": "one", "artifact": "transcript", "index": 0});
    assert!(
        office.rig.call("move.part.get", params.clone()).is_err(),
        "no such move"
    );
    assert!(!office.look());
    assert_eq!(office.told(), IDLE);

    prepared_move(&mut office, "one", 1);
    // The part's file is not there, which the read after the validation finds.
    assert!(office.rig.call("move.part.get", params).is_err());
    assert!(office.look());
    assert_eq!(office.told(), HELD);
    office.later(GRACE_MS);
    assert!(office.look());
    assert_eq!(office.told(), IDLE);
}

#[test]
fn a_move_is_told_once_however_many_parts_it_has() {
    for parts in [3, 30] {
        let mut office = Office::only_while_working();
        prepared_move(&mut office, "one", parts);
        office.rig.told_of_state();
        for index in 0..parts {
            let params = json!({"moveId": "one", "artifact": "transcript", "index": index});
            assert!(office.rig.call("move.part.get", params).is_err());
            office.look();
            assert_eq!(office.told(), HELD, "part {index}");
            office.later(GRACE_MS - 1);
        }
        office.later(1);
        office.look();
        assert_eq!(office.told(), IDLE);
        assert_eq!(office.rig.told_of_state(), 2, "{parts} parts");
    }
}

/// A move `id` of this computer's side whose transcript is ready to be read in `parts` parts.
fn prepared_move(office: &mut Office, id: &str, parts: usize) {
    let hash = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    let row = serde_json::from_value(json!({
        "moveId": id, "repoKey": "host/a/b", "origin": "https://host/a/b.git", "branch": "main",
        "head": "4b825dc642cb6eb9a060e54bf8d69288fbee4904", "subfolder": "",
        "artifacts": [{"kind": "transcript", "bytes": "1", "sha256": hash, "parts": parts,
                       "partHashes": vec![hash; parts]}],
        "pane": {"name": "first", "harness": "one"},
        "leftBehind": {"ignored": 0, "large": {"names": [], "count": 0},
                       "secret": {"names": [], "count": 0}},
        "sourceName": "here", "at": "2026-01-01T00:00:00Z",
    }))
    .map(|manifest| soyeht_store::moves::MoveRow {
        move_id: id.into(),
        side: soyeht_protocol::MoveSide::Source,
        state: soyeht_protocol::MoveState::Prepared,
        pane_id: None,
        workspace_id: None,
        peer: soyeht_protocol::MovePeer {
            engine_id: "there".into(),
            name: "there".into(),
        },
        reason: None,
        branch: None,
        repository: None,
        worktree: None,
        head: None,
        manifest: Some(manifest),
        commit_seq: None,
        committed_unix: None,
        created_unix: 0,
        updated_unix: 0,
    })
    .unwrap();
    StorePort::mutate(&mut office.rig.core.store, "test", id, "move", |change| {
        soyeht_store::moves::save(change, &row)?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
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
    // A request the engine answers is no question, however long it takes.
    office.open("first", "command", "two", "terminal/wait_for_exit");
    office.open("first", "read", "two", "fs/read_text_file");
    office.state("first", PaneState::WaitingForYou);
    office.look();
    assert_eq!(office.told(), HELD, "the other helper goes on");
    office.later(WAITING_MS + GRACE_MS);
    office.look();
    assert_eq!(office.told(), HELD, "for as long as it does");

    office.ask("first", "two");
    office.look();
    office.later(WAITING_MS);
    office.look();
    assert_eq!(office.told(), IDLE, "both ask, and have asked for long");
}

#[test]
fn a_question_for_the_person_keeps_the_computer_for_a_bounded_time() {
    let mut office = Office::only_while_working();
    office.state("first", PaneState::WaitingForYou);
    assert!(!office.look(), "a sign-in asks no question");

    office.question("first", "one");
    let asked = office.rig.core.now_ms();
    assert!(office.look());
    assert_eq!(office.told(), KEPT);
    assert_eq!(office.release_ms(), Some(asked + WAITING_MS));
    office.later(WAITING_MS - 1);
    assert!(!office.look());
    assert!(office.rig.held());
    office.later(1);
    assert!(office.look());
    assert_eq!(office.told(), IDLE);
}

#[test]
fn each_question_has_its_own_time_and_an_answer_is_followed_by_the_grace() {
    let mut office = Office::only_while_working();
    office.question("first", "one");
    office.look();
    office.later(WAITING_MS / 2);
    // Asked again while the pane never stopped waiting.
    office.answer("one");
    office.question("first", "two");
    let asked = office.rig.core.now_ms();
    office.look();
    assert_eq!(office.release_ms(), Some(asked + WAITING_MS));

    office.later(WAITING_MS - 1);
    office.answer("two");
    office.state("first", PaneState::Idle);
    office.look();
    office.later(GRACE_MS - 1);
    office.look();
    assert_eq!(office.told(), KEPT);
}

#[test]
fn a_request_that_is_no_question_does_not_start_the_hold() {
    let mut office = Office::only_while_working();
    office.open("first", "command", "main", "terminal/wait_for_exit");
    office.later(WAITING_MS / 2);
    office.question("first", "one");
    let asked = office.rig.core.now_ms();
    office.look();
    assert_eq!(office.release_ms(), Some(asked + WAITING_MS));
}

#[test]
fn a_tick_with_nothing_changed_reads_no_request() {
    let mut office = Office::only_while_working();
    office.helper("first", "helper");
    office.question("first", "one");
    office.look();
    office.look();
    let reads = |office: &Office| office.rig.core.host.power.request_reads();
    let settled = reads(&office);
    assert!(settled > 0);
    for _ in 0..3 {
        office.later(1_000);
        office.look();
    }
    assert_eq!(reads(&office), settled, "nothing changed");

    // A row written, and a pane that starts to wait with none, are each read.
    office.answer("one");
    office.look();
    assert_eq!(reads(&office), settled + 1);
    office.state("second", PaneState::WaitingForYou);
    office.look();
    assert_eq!(reads(&office), settled + 3);
}

#[test]
fn a_question_counts_from_when_it_was_asked_whatever_the_mode_was() {
    let mut office = Office::new();
    office.question("first", "one");
    office.look();
    office.later(WAITING_MS);
    office.follow_work();
    assert!(!office.rig.held());
}

#[test]
fn the_terminals_are_not_read_for_a_lock_that_no_agent_can_change() {
    let mut office = Office::only_while_working();
    assert!(office.rig.core.host.power.scans_terminals());
    office.rig.on_battery(Some(19));
    office.rig.watch_once();
    assert!(!office.rig.core.host.power.scans_terminals());
    office.rig.on_mains();
    office.rig.watch_once();
    assert!(office.rig.core.host.power.scans_terminals());

    office.rig.system.lock().unwrap().refuse = Some(power::Error::Unsupported);
    office.state("first", PaneState::Working);
    office.look();
    assert!(!office.rig.core.host.power.scans_terminals());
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
        (
            PowerState::Paused,
            Some(PowerPauseReason::BatteryFloor),
            false
        )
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
    let shell = test_panes::insert_terminal_pane(&mut office.rig.core, &root, "shell", false);
    let harness = office.harness_terminal("harness");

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
    let Office { rig, clock, .. } = office;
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

#[test]
fn two_open_questions_in_one_pane_hold_until_the_last_one_ends() {
    let mut office = Office::only_while_working();
    office.question("first", "one");
    office.look();
    office.later(WAITING_MS / 2);
    office.question("first", "two");
    let second = office.rig.core.now_ms();
    office.look();
    assert_eq!(office.release_ms(), Some(second + WAITING_MS));
    office.later(WAITING_MS - 1);
    assert!(!office.look() && office.rig.held());
    office.later(1);
    assert!(office.look() && office.told() == IDLE);
}

#[test]
fn a_clock_set_back_never_extends_a_hold_past_its_length() {
    let assert_clamped = |office: &mut Office, hold: i64| {
        office.later(-10 * hold);
        let back = office.rig.core.now_ms();
        office.look();
        assert_eq!(office.release_ms(), Some(back + hold));
        office.later(hold);
        office.look();
        assert_eq!(office.told(), IDLE);
    };
    let mut office = Office::only_while_working();
    office.works_and_stops();
    assert_clamped(&mut office, GRACE_MS);
    office.question("first", "one");
    office.look();
    assert_clamped(&mut office, WAITING_MS);
}

#[test]
fn signs_from_while_off_do_not_hold_when_switched_on_but_live_work_does() {
    let mut office = Office::new();
    let harness = office.harness_terminal("harness");
    work::note_output(&mut office.rig.core, &harness);
    work::note_work(&mut office.rig.core);
    office.follow_work();
    assert_eq!(office.told(), IDLE);
    office.works_and_stops();
    assert_eq!(office.told(), KEPT);
    for on in [false, true] {
        let key = setting::POWER_KEEP_AWAKE;
        office.rig.set(key, json!(on)).unwrap();
    }
    assert_eq!(office.told(), IDLE);
    work::note_output(&mut office.rig.core, &harness);
    office.look();
    assert_eq!(office.told(), HELD);
}
