mod producers;

use crate::{
    agents::mode_ceiling::ModeCeiling,
    core::Core,
    dispatch::Outcome,
    outbox,
    ports::Clock as _,
    supervisor_link::tests::Manual,
    test_panes::{self, Answering},
    tick_due::Next,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use soyeht_acp::config::Options;
use soyeht_protocol::{PromptOrigin, event, limits, method};
use soyeht_ptyd::wire::{Request, Response};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};

const PANE: &str = "agent-pane";
const BEAT_MS: i64 = soyeht_protocol::client_policy::DRAFT_BEAT_MS as i64;

struct Rig {
    core: Core,
    clock: Arc<Manual>,
    connection: String,
    directory: PathBuf,
    calls: u32,
    _notifications: outbox::Receiver,
}

impl Rig {
    /// A ready agent pane with no process, and a person's connection.
    fn new() -> Self {
        let (mut core, directory) = test_panes::core_with_workspace("workspace");
        test_panes::insert_agent_pane(&mut core, &directory, PANE, "workspace");
        let clock = Arc::new(Manual(AtomicI64::new(1_000_000)));
        core.clock = clock.clone();
        let (connection, _notifications) = test_panes::handshaken_connection(&mut core);
        Self {
            core,
            clock,
            connection,
            directory,
            calls: 0,
            _notifications,
        }
    }

    /// The pane also has a process that says nothing, so a queued prompt can start.
    fn running() -> Self {
        let mut rig = Self::new();
        let stored = &mut rig.core.panes.get_mut(PANE).unwrap().stored;
        stored.instance_id = Some("instance".into());
        stored.supervisor_id = Some("answering".into());
        rig.core.agents.get_mut(PANE).unwrap().state.session_id = Some("session".into());
        rig.core.link_supervisor(Box::new(Answering(|request| {
            Ok(match request {
                Request::Drain { from_seq, .. } => test_panes::quiet_read(from_seq),
                Request::Input { bytes, .. } => Response::Accepted {
                    bytes: STANDARD.decode(bytes).map_or(0, |written| written.len()),
                },
                _ => Response::Ok,
            })
        })));
        rig
    }

    fn call_from(&mut self, connection: &str, method: &str, mut params: Value) {
        self.calls += 1;
        params["paneId"] = json!(PANE);
        if method != method::PANE_QUEUE_LIST {
            params["idempotencyKey"] = json!(format!("call-{}", self.calls));
        }
        let request = json!({"jsonrpc":"2.0","id":self.calls,"method":method,"params":params});
        assert!(matches!(
            self.core.dispatch(connection, request).unwrap(),
            Outcome::Reply(_)
        ));
    }

    fn call(&mut self, method: &str, params: Value) {
        let connection = self.connection.clone();
        self.call_from(&connection, method, params);
    }

    fn draft(&mut self, active: bool) {
        self.call(method::PANE_DRAFT, json!({"active":active}));
    }

    fn prompt(&mut self, text: &str, origin: PromptOrigin) {
        self.call(method::PANE_PROMPT, json!({"text":text,"origin":origin}));
    }

    fn pass(&mut self, ms: i64) {
        self.clock.0.fetch_add(ms, Ordering::SeqCst);
    }

    /// One full run of the engine's tick.
    fn tick(&mut self) {
        self.try_tick().unwrap();
    }

    fn try_tick(&mut self) -> crate::errors::Result<()> {
        crate::tick::tests::run_tick(&mut self.core)
    }

    /// The `draft` of each `pane.queued` event of the pane, in order.
    fn queued_events(&mut self) -> Vec<bool> {
        self.core
            .store
            .replay(0)
            .unwrap()
            .1
            .into_iter()
            .filter(|found| found.method == event::PANE_QUEUED)
            .map(|found| found.params["draft"].as_bool().unwrap())
            .collect()
    }

    fn writes(&self) -> u64 {
        self.core.store.change_counter()
    }

    fn queued(&self) -> usize {
        self.core.agents.agent(PANE).state.queue.len()
    }

    fn started(&self) -> Option<&str> {
        let state = &self.core.agents.agent(PANE).state;
        state.active.as_ref().map(|prompt| prompt.text.as_str())
    }

    /// The `draft` the last `pane.updated` event of the pane told clients.
    fn told_draft(&mut self) -> bool {
        let events = self.core.store.replay(0).unwrap().1;
        let told = events
            .iter()
            .rev()
            .find(|found| found.method == event::PANE_UPDATED);
        told.unwrap().params["pane"]["agent"]["draft"] == true
    }

    /// The store refuses a checkpoint as large as the one this makes, so no change is stored.
    fn refuses_checkpoints(&mut self, refuses: bool) {
        let state = &mut self.core.agents.get_mut(PANE).unwrap().state;
        let size = if refuses {
            16 * limits::JSON_BYTES + 1
        } else {
            0
        };
        state.fingerprint = "x".repeat(size);
    }

    fn shows_draft(&self) -> bool {
        let pane = &self.core.panes[PANE].stored.pane;
        pane.agent.as_ref().unwrap().draft
    }

    /// The person writes, and an automatic prompt waits for them.
    fn holds_automatic_work(&mut self) {
        self.draft(true);
        self.prompt("automatic work", PromptOrigin::Automatic);
        self.tick();
        assert_eq!((self.queued(), self.started()), (1, None));
    }

    /// The hold is over: the next tick starts the automatic prompt.
    fn lets_automatic_work_go(mut self) {
        self.tick();
        assert!(!self.shows_draft());
        assert_eq!((self.queued(), self.started()), (0, Some("automatic work")));
        self.end();
    }

    fn end(self) {
        crate::test_paths::remove_after(self.core, self.directory);
    }
}

#[test]
fn renewals_of_a_draft_store_and_publish_nothing() {
    let mut rig = Rig::new();
    rig.draft(true);
    rig.tick();
    assert_eq!(rig.queued_events(), [true]);
    let (writes, cursor) = (rig.writes(), rig.core.store.replay(0).unwrap().0);
    for _ in 0..20 {
        rig.pass(BEAT_MS);
        rig.tick();
        rig.draft(true);
    }
    assert_eq!(rig.writes(), writes, "a renewal wrote to the store");
    assert_eq!(rig.core.store.replay(0).unwrap().0, cursor);
    assert!(rig.shows_draft());
    let until = rig.core.agents.agent(PANE).state.draft_until_ms;
    assert!(until > rig.clock.now_ms() + BEAT_MS, "the hold moved on");
    rig.end();
}

#[test]
fn ending_a_draft_publishes_once() {
    let mut rig = Rig::new();
    rig.draft(false);
    assert!(rig.queued_events().is_empty(), "there was no draft to end");
    rig.draft(true);
    rig.draft(false);
    assert_eq!(rig.queued_events(), [true, false]);
    assert!(!rig.shows_draft());
    let writes = rig.writes();
    rig.draft(false);
    assert_eq!(rig.writes(), writes);
    assert_eq!(rig.queued_events(), [true, false]);
    rig.end();
}

#[test]
fn a_draft_whose_reports_stop_is_ended_once() {
    let mut rig = Rig::new();
    rig.draft(true);
    rig.pass(9_999);
    rig.tick();
    assert_eq!(rig.queued_events(), [true]);
    rig.pass(1);
    rig.tick();
    assert_eq!(rig.queued_events(), [true, false]);
    assert!(!rig.shows_draft());
    let writes = rig.writes();
    rig.pass(BEAT_MS);
    rig.tick();
    assert_eq!(rig.writes(), writes);
    assert_eq!(rig.queued_events(), [true, false]);
    rig.end();
}

#[test]
fn a_pane_is_updated_when_its_draft_lapses() {
    // With a process, whose advance pass ends the hold, and with none.
    for mut rig in [Rig::running(), Rig::new()] {
        rig.draft(true);
        rig.tick();
        assert!(rig.told_draft());
        rig.pass(10_000);
        rig.tick();
        assert!(!rig.told_draft());
        rig.end();
    }
}

#[test]
fn the_tick_is_due_when_a_draft_runs_out() {
    // A linked core with nothing else to wake for.
    let (mut core, directory) = crate::tick_due::tests::quiet_core();
    test_panes::insert_workspace(&mut core, "workspace", &directory);
    test_panes::insert_agent_pane(&mut core, &directory, PANE, "workspace");
    // The inserts wake the polls that read the store; a run lets them rest again.
    core.poll_output().unwrap();
    let soon = Duration::from_millis(400);
    assert!(crate::tick_due::wait(&core) > soon);
    let until = core.now_ms() + 400;
    core.agents.get_mut(PANE).unwrap().state.draft_until_ms = until;
    assert_eq!(crate::tick_due::wait(&core), soon);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn the_queue_goes_on_when_the_reports_stop() {
    let mut rig = Rig::running();
    rig.draft(true);
    rig.prompt("automatic work", PromptOrigin::Automatic);
    for _ in 0..3 {
        rig.pass(BEAT_MS);
        rig.tick();
        rig.draft(true);
        rig.tick();
    }
    assert_eq!((rig.queued(), rig.started()), (1, None));
    let published = rig.queued_events().len();
    rig.pass(10_000);
    rig.tick();
    assert_eq!((rig.queued(), rig.started()), (0, Some("automatic work")));
    assert_eq!(rig.queued_events()[published..], [false]);
    rig.tick();
    assert_eq!(rig.queued_events().len(), published + 1);
    assert!(!rig.shows_draft());
    rig.end();
}

#[test]
fn a_renewed_draft_holds_the_continuation_package_and_what_follows_it() {
    let mut rig = Rig::running();
    rig.draft(true);
    let mut state = rig.core.agent_state(PANE).unwrap();
    state
        .enqueue_identified(
            "continuation:one".into(),
            "package".into(),
            PromptOrigin::Automatic,
            rig.core.timestamp(),
        )
        .unwrap();
    let saved = rig.core.panes[PANE].stored.clone();
    rig.core
        .commit_agent(saved, state, Default::default(), None, json!({}))
        .unwrap();
    rig.prompt("typed meanwhile", PromptOrigin::Human);
    // Sending that ended the draft; the person is writing again.
    rig.draft(true);
    for _ in 0..3 {
        rig.pass(BEAT_MS);
        // Past the deadline of the report before the last: only a renewal still holds.
        rig.tick();
        rig.draft(true);
        rig.tick();
    }
    assert_eq!((rig.queued(), rig.started()), (2, None));
    rig.draft(false);
    rig.tick();
    assert_eq!((rig.queued(), rig.started()), (1, Some("package")));
    rig.end();
}

#[test]
fn the_end_of_a_hold_checks_the_mode_ceiling_before_the_prompt_it_held_starts() {
    let mut rig = Rig::running();
    rig.draft(true);
    rig.prompt("automatic work", PromptOrigin::Automatic);
    rig.tick();
    // A session opened again while the prompt waited: its mode is still to be checked.
    let state = &mut rig.core.agents.get_mut(PANE).unwrap().state;
    state.options = Options::from_response(&json!({"modes":{"currentModeId":"default",
        "availableModes":[{"id":"default","name":"Default","_meta":{"kind":"standard"}}]}}))
    .unwrap();
    state.mode_ceiling = Some(ModeCeiling::below_full_access());
    rig.pass(10_000);
    // The expiry alone, as in a tick whose poll found no read ready.
    crate::agents::draft::expire(&mut rig.core).unwrap();
    let agent = rig.core.agents.agent(PANE);
    assert!(!agent.state.mode_ceiling.as_ref().unwrap().pending());
    assert!(
        !agent.is_settled(rig.clock.now_ms()),
        "it is advanced again"
    );
    assert_eq!((rig.queued(), rig.started()), (1, None));
    assert!(!rig.shows_draft());
    rig.core.advance_pass(PANE).unwrap();
    assert_eq!((rig.queued(), rig.started()), (0, Some("automatic work")));
    rig.end();
}

#[test]
fn an_end_that_fails_is_tried_again_at_a_growing_pace() {
    let mut rig = Rig::new();
    rig.draft(true);
    rig.refuses_checkpoints(true);
    rig.pass(10_000);
    assert!(rig.try_tick().is_err(), "the first try");
    let (mut waits, mut waited) = (Vec::new(), 0);
    while waits.len() < 3 && waited < 10_000 {
        rig.pass(250);
        waited += 250;
        if rig.try_tick().is_err() {
            waits.push(waited);
            waited = 0;
        }
    }
    assert_eq!(waits, [500, 1_000, 2_000]);
    // The person ends the hold; the next one does not inherit the pace of this one.
    rig.refuses_checkpoints(false);
    rig.draft(false);
    rig.draft(true);
    rig.refuses_checkpoints(true);
    rig.pass(10_000);
    assert!(rig.try_tick().is_err(), "the first try of the next hold");
    rig.pass(250);
    assert!(rig.try_tick().is_ok());
    rig.pass(250);
    assert!(
        rig.try_tick().is_err(),
        "the second, as soon as after a first"
    );
    rig.refuses_checkpoints(false);
    rig.pass(4_000);
    rig.tick();
    assert_eq!(rig.queued_events(), [true, false, true, false]);
    rig.end();
}

#[test]
fn held_work_lets_the_agent_rest_until_the_hold_ends() {
    let mut rig = Rig::running();
    rig.draft(true);
    rig.prompt("automatic work", PromptOrigin::Automatic);
    for _ in 0..3 {
        rig.tick();
    }
    rig.core.watch.pretend_active();
    for _ in 0..2 {
        let mut next = Next::default();
        rig.core.agent_poll_due(PANE, &mut next, rig.clock.now_ms());
        assert_eq!(next.soonest(), Some(Duration::from_millis(10_000)));
        // A renewal moves the end of the hold; the next runs rest the agent until the new one.
        rig.pass(BEAT_MS);
        rig.draft(true);
        for _ in 0..3 {
            rig.tick();
        }
    }
    rig.end();
}

#[test]
fn a_restart_holds_a_stored_draft_for_one_more_period() {
    let mut rig = Rig::new();
    rig.draft(true);
    let Rig {
        core, directory, ..
    } = rig;
    drop(core);
    // The stored deadline is the first report's, which is long past on the engine's own clock.
    let core = Core::open(&directory).unwrap();
    let until = core.agents.agent(PANE).state.draft_until_ms;
    let now = core.now_ms();
    assert!(until > now && until <= now + 10_000, "{until} {now}");
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_clock_step_back_ends_a_draft_hold_instead_of_extending_it() {
    let mut rig = Rig::running();
    rig.pass(3_600_000);
    rig.holds_automatic_work();

    rig.pass(-3_600_000);
    let mut next = Next::default();
    crate::agents::draft::due(&rig.core, &mut next, rig.clock.now_ms());
    assert_eq!(next.soonest(), Some(Duration::ZERO));
    rig.lets_automatic_work_go();
}

#[test]
fn a_message_of_a_second_client_leaves_the_first_clients_hold() {
    let mut rig = Rig::running();
    let (second, _second_notifications) = test_panes::handshaken_connection(&mut rig.core);
    rig.draft(true);
    rig.call_from(
        &second,
        method::PANE_PROMPT,
        json!({"text":"from the phone"}),
    );
    assert!(rig.shows_draft());

    // The message of the first client ends its own.
    rig.call(method::PANE_PROMPT, json!({"text":"from the computer"}));
    assert!(!rig.shows_draft());
    rig.end();
}

#[test]
fn a_second_client_ending_its_draft_does_not_end_the_first_clients_hold() {
    let mut rig = Rig::running();
    let (second, _second_notifications) = test_panes::handshaken_connection(&mut rig.core);
    rig.holds_automatic_work();

    // A second client clearing its own composer leaves the first client's hold intact.
    rig.call_from(&second, method::PANE_DRAFT, json!({"active": false}));
    rig.tick();
    assert!(rig.shows_draft());
    assert_eq!((rig.queued(), rig.started()), (1, None));

    // Once the first client ends its draft, the hold ends and the automatic prompt starts.
    rig.draft(false);
    rig.lets_automatic_work_go();
}
