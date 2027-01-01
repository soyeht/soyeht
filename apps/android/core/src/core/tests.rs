//! The core as the views call it, with no engine to answer.

use super::*;
use crate::overview::Link;
use soyeht_client::{HarnessList, streams::StreamOutput};
use soyeht_protocol::{
    ErrorKind,
    client_policy::{DEVICE_CONNECTION_LIMIT, DEVICE_REVOKED},
};
use std::path::PathBuf;

struct Silent;

impl Listener for Silent {
    fn changed(&self) {}
}

impl PairingListener for Silent {
    fn fingerprint(&self, _fingerprint: String) {}
    fn approval_code(&self, _code: ApprovalCode) {}
    fn waiting_for_approval(&self) {}
}

#[test]
fn a_new_core_is_connecting_and_has_nothing_to_show() {
    let core = Core::new(Arc::new(Silent));
    let overview = core.overview();
    assert!(matches!(overview.link, Link::Connecting));
    assert!(overview.workspaces.is_empty());
    assert!(core.terminal("pane".to_owned()).is_none());
    assert!(core.conversation("pane".to_owned()).is_none());
}

#[test]
fn a_device_name_is_the_maker_and_model_cut_to_what_the_engine_takes() {
    assert_eq!(
        device_name("Google".to_owned(), "Pixel 8".to_owned()),
        "Google Pixel 8"
    );
    assert_eq!(device_name(String::new(), "Pixel".to_owned()), "Pixel");
    let long = device_name("é".repeat(100), "é".repeat(100));
    assert!(long.len() <= limits::DEVICE_NAME_BYTES && long.len() > limits::DEVICE_NAME_BYTES - 2);
    assert!(long.is_char_boundary(long.len()));
}

/// Access for an engine that nothing listens for: the engine keeps trying to connect.
pub(super) const UNREACHABLE: &str = r#"{"engine_id":"6f1e2d3c-4b5a-4978-8a6b-5c4d3e2f1a0b",
    "device_id":"0c9b6a52-1b2f-4f6e-9d3a-7a1e5f4b8c10","address":"127.0.0.1:1","token":"t",
    "key":"BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=",
    "engine_key":"0EqyMnQrtKs6E2i9RhXk5tAiSrcaAWuvhSCjMsl3hzc="}"#;

fn until(what: &str, ready: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !ready() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn a_connection_that_ends_leaves_no_thread_and_no_listener_behind_and_shows_nothing() {
    let listener = Arc::new(Silent);
    let core = Core::new(Arc::clone(&listener) as Arc<dyn Listener>);
    // The test, the core, and nothing else.
    assert_eq!(Arc::strong_count(&listener), 2);
    for _ in 0..3 {
        core.connect(UNREACHABLE.to_owned()).unwrap();
        until("the core never said the engine was unreachable", || {
            matches!(core.overview().link, Link::Disconnected { .. })
        });
        assert!(core.overview().workspaces.is_empty());
        core.disconnect();
        // The event thread, which holds a clone of the listener, has ended and let go of the engine.
        until(
            "the event thread of the connection is still running",
            || Arc::strong_count(&listener) == 2,
        );
    }
    // A core that is dropped with a connection open lets go of everything too.
    core.connect(UNREACHABLE.to_owned()).unwrap();
    drop(core);
    until("a dropped core left its event thread running", || {
        Arc::strong_count(&listener) == 1
    });
}

#[test]
fn a_harness_list_asked_for_again_says_that_it_loads() {
    let core = Core::new(Arc::new(Silent));
    let (engine, _inbox) = Engine::start(PathBuf::from("no-engine.sock"));
    *lock(&core.engine) = Some(Arc::new(engine));
    {
        let state = &mut lock(&core.replica).state;
        state.apply(Event::Connected(Default::default()));
        state.apply(Event::HarnessesFailed);
        assert_eq!(state.harness_list(None), HarnessList::Failed);
    }
    core.load_harnesses(false);
    let listed = lock(&core.replica).state.harness_list(None);
    assert_eq!(listed, HarnessList::Loading);
}

#[test]
fn disconnecting_forgets_what_the_replica_held() {
    let core = Core::new(Arc::new(Silent));
    let created = Event::Notification {
        name: soyeht_protocol::EventName::WorkspaceCreated,
        params: serde_json::json!({"eventId":"1","at":"now","workspace":{
            "workspaceId":"w1","name":"api","path":"/work","layout":{}}}),
    };
    lock(&core.replica).state.apply(created);
    assert_eq!(core.overview().workspaces.len(), 1);
    core.disconnect();
    assert!(core.overview().workspaces.is_empty());
    assert!(matches!(core.overview().link, Link::Connecting));
}

fn problem(cause: ErrorKind) -> Event {
    let cause = serde_json::to_value(cause).unwrap();
    Event::Problem {
        cause: cause.as_str().unwrap().to_owned(),
        message: "The engine's own words".to_owned(),
    }
}

fn link(replica: &Replica) -> Link {
    overview::overview(&replica.state, replica.refused.as_deref()).link
}

#[test]
fn only_a_refused_access_shows_the_refusal_not_a_connection_limit() {
    let after = |cause: ErrorKind| {
        let mut replica = Replica::default();
        replica.take(Event::Disconnected(DEVICE_CONNECTION_LIMIT.to_owned()));
        replica.take(problem(cause));
        link(&replica)
    };
    assert!(matches!(
        after(ErrorKind::Unauthorized),
        Link::AccessRefused { reason } if reason == DEVICE_REVOKED
    ));
    assert!(matches!(
        after(ErrorKind::ConnectionLimitReached),
        Link::Disconnected { reason } if reason == DEVICE_CONNECTION_LIMIT
    ));
}

/// The history of a terminal nobody looks at waits, up to what may wait (ADR 0224).
#[test]
fn the_history_of_a_hidden_terminal_is_drawn_when_more_of_it_waits_than_may() {
    let mut replica = Replica::default();
    let pane = serde_json::json!({
        "paneId": "t", "workspaceId": "w", "name": "t", "cwd": "/work", "mode": "terminal",
        "state": "idle", "source": "none", "confidence": 0.0, "phrase": "", "generation": 1,
        "cols": 80, "rows": 24, "record": false
    });
    replica.take(Event::Connected(soyeht_client::Snapshot {
        panes: vec![serde_json::from_value(pane).unwrap()],
        ..soyeht_client::Snapshot::default()
    }));
    let pane_id = || "t".to_owned();
    let size = Some((24, 120));
    replica.take(Event::Terminal(StreamOutput::WrittenAt {
        pane_id: pane_id(),
        size,
    }));
    let drawn = |replica: &Replica| {
        let screen = replica.state.screen("t").unwrap();
        screen.contents().contains("line")
    };
    let bytes = b"line\r\n".repeat(limits::TAIL_BYTES / 10);
    for expected in [false, false, true] {
        replica.take(Event::Terminal(StreamOutput::Bytes {
            pane_id: pane_id(),
            bytes: bytes.clone(),
        }));
        assert_eq!(drawn(&replica), expected);
    }
}

#[test]
fn a_device_that_is_accepted_again_is_no_longer_refused() {
    let mut replica = Replica::default();
    replica.take(problem(ErrorKind::Unauthorized));
    assert!(matches!(link(&replica), Link::AccessRefused { .. }));
    replica.take(Event::Connected(soyeht_client::Snapshot::default()));
    assert!(matches!(link(&replica), Link::Connected));
    replica.take(Event::Disconnected("lost".to_owned()));
    assert!(matches!(link(&replica), Link::Disconnected { .. }));
}

fn pair_attempt(core: &Core, attempt: u64, link: &str) -> Result<String, CoreError> {
    core.pair(
        attempt,
        link.to_owned(),
        "Phone".to_owned(),
        Arc::new(Silent),
    )
}

#[test]
fn a_cancelled_pairing_is_told_as_cancelled() {
    let core = Core::new(Arc::new(Silent));
    core.cancel_pairing(0);
    // Nothing waits: the next pairing starts afresh and a bad link is still a bad link.
    assert!(matches!(
        pair_attempt(&core, 1, "not a link"),
        Err(CoreError::Failed { .. })
    ));
    assert_eq!(
        CoreError::from(Error::Pairing(PairingFailure::Cancelled)).to_string(),
        "Pairing was cancelled."
    );
    assert!(matches!(
        CoreError::from(Error::Pairing(PairingFailure::Cancelled)),
        CoreError::Cancelled
    ));
}

#[test]
fn a_new_pairing_stops_the_one_it_replaces() {
    let core = Core::new(Arc::new(Silent));
    let first = Arc::new(Cancel::default());
    *lock(&core.pairing) = PairingSlot {
        latest: 1,
        cancel: Arc::clone(&first),
    };
    assert!(pair_attempt(&core, 2, "not a link").is_err());
    let link = pairing_link::uri(
        "6f1e2d3c-4b5a-4978-8a6b-5c4d3e2f1a0b",
        "127.0.0.1:1",
        &"A".repeat(limits::PAIRING_CODE_CHARS),
        "0EqyMnQrtKs6E2i9RhXk5tAiSrcaAWuvhSCjMsl3hzc",
    );
    let outcome = device::pair(&link, "Phone", None, &mut |_| {}, &first);
    assert!(matches!(
        outcome,
        Err(Error::Pairing(PairingFailure::Cancelled))
    ));
}

#[test]
fn a_stale_or_cancelled_attempt_never_starts_or_stops_a_newer_pairing() {
    let core = Core::new(Arc::new(Silent));
    core.cancel_pairing(1);
    assert!(matches!(
        pair_attempt(&core, 1, "not a link"),
        Err(CoreError::Cancelled)
    ));
    let newer = Arc::new(Cancel::default());
    *lock(&core.pairing) = PairingSlot {
        latest: 2,
        cancel: Arc::clone(&newer),
    };
    assert!(matches!(
        pair_attempt(&core, 1, "not a link"),
        Err(CoreError::Cancelled)
    ));
    core.cancel_pairing(1);
    assert_eq!(lock(&core.pairing).latest, 2);
    assert!(Arc::ptr_eq(&lock(&core.pairing).cancel, &newer));
}

#[test]
fn a_text_that_is_not_a_pairing_link_is_refused_in_words() {
    let core = Core::new(Arc::new(Silent));
    let refused = pair_attempt(&core, 1, "https://example.com");
    assert!(matches!(
        refused,
        Err(CoreError::Failed { reason }) if reason.contains("pairing link")
    ));
}

#[test]
fn saved_access_that_is_not_access_asks_to_pair_again() {
    let core = Core::new(Arc::new(Silent));
    assert!(matches!(
        core.connect("not json".to_owned()),
        Err(CoreError::PairAgain { .. })
    ));
}

fn connected_pane(core: &Core, pane_id: &str, mode: &str) {
    let pane = serde_json::json!({
        "paneId": pane_id, "workspaceId": "w", "name": "Pane", "cwd": "/work",
        "mode": mode, "state": "idle", "source": "none", "confidence": 0.0,
        "phrase": "", "generation": 1, "cols": 80, "rows": 24, "record": false
    });
    lock(&core.replica).take(Event::Connected(soyeht_client::Snapshot {
        panes: vec![serde_json::from_value(pane).unwrap()],
        ..soyeht_client::Snapshot::default()
    }));
}

fn failed_prompt(pane_id: &str, text: &str, error: &Error) -> Event {
    Command::Prompt {
        pane_id: pane_id.to_owned(),
        text: text.to_owned(),
        attachments: Vec::new(),
        typed: Some(text.to_owned()),
    }
    .failure(error)
    .unwrap()
}

#[test]
fn a_refused_prompt_comes_back_once_with_its_text() {
    let core = Core::new(Arc::new(Silent));
    connected_pane(&core, "a", "agent");
    lock(&core.replica).take(failed_prompt("a", "hello", &Error::Invalid("refused")));
    assert_eq!(
        core.take_returned_prompts(),
        vec![ReturnedPrompt {
            pane_id: "a".to_owned(),
            text: "hello".to_owned(),
        }]
    );
    assert!(core.take_returned_prompts().is_empty());
}

#[test]
fn a_prompt_failing_on_disconnect_comes_back_after_the_state_was_emptied() {
    let core = Core::new(Arc::new(Silent));
    connected_pane(&core, "a", "agent");
    lock(&core.replica).take(failed_prompt("a", "first", &Error::Disconnected));
    lock(&core.replica).take(Event::Disconnected("lost".to_owned()));
    assert!(core.overview().workspaces.is_empty());
    assert_eq!(
        core.take_returned_prompts(),
        vec![ReturnedPrompt {
            pane_id: "a".to_owned(),
            text: "first".to_owned(),
        }]
    );
    assert!(core.take_returned_prompts().is_empty());

    // A prompt whose failure arrives after Disconnected already emptied state comes back too.
    lock(&core.replica).take(failed_prompt("a", "second", &Error::Disconnected));
    assert_eq!(
        core.take_returned_prompts(),
        vec![ReturnedPrompt {
            pane_id: "a".to_owned(),
            text: "second".to_owned(),
        }]
    );
    assert!(core.take_returned_prompts().is_empty());
}

#[test]
fn send_prompt_answers_false_with_no_connection() {
    let core = Core::new(Arc::new(Silent));
    assert!(!core.send_prompt("a".to_owned(), "hello".to_owned()));
    assert!(!core.send_prompt("a".to_owned(), "  \n".to_owned()));
}

fn permission_requested(request_id: &str) -> Event {
    let allow = serde_json::to_value(soyeht_protocol::PermissionOptionKind::AllowOnce).unwrap();
    let params = serde_json::json!({
        "eventId": "1", "at": "2026-10-01T00:00:00Z", "paneId": "a", "generation": 1,
        "requestId": request_id, "promptId": "p1", "title": "Run", "detail": "ls",
        "domain": "tool", "expiresAt": "2026-10-01T00:05:00Z",
        "options": [{"optionId": "allow", "name": "Allow", "kind": allow}]
    });
    let _: soyeht_protocol::PanePermissionRequestedEvent =
        serde_json::from_value(params.clone()).unwrap();
    Event::Notification {
        name: soyeht_protocol::EventName::PanePermissionRequested,
        params,
    }
}

/// The connection of a computer with one agent pane, "a", in `state`.
pub(super) fn one_agent(state: &str) -> Event {
    let workspace = serde_json::json!({
        "workspaceId": "w", "name": "w", "path": "/work", "layout": {}
    });
    Event::Connected(soyeht_client::Snapshot {
        workspaces: vec![serde_json::from_value(workspace).unwrap()],
        panes: vec![crate::conversation::tests::agent_pane("a", state)],
        ..soyeht_client::Snapshot::default()
    })
}

pub(super) fn ask_permission(core: &Core, request_id: &str) {
    let mut replica = lock(&core.replica);
    replica.take(one_agent("waiting_for_you"));
    replica.take(permission_requested(request_id));
    drop(replica);
    assert_eq!(
        core.conversation("a".to_owned())
            .and_then(|conv| conv.question)
            .map(|q| q.request_id),
        Some(request_id.to_owned())
    );
}

#[test]
fn a_question_can_be_answered_again_after_a_failure_or_a_new_snapshot() {
    let core = Core::new(Arc::new(Silent));
    let waiting = |core: &Core| !lock(&core.replica).answered.is_empty();
    // Nothing takes the answer: the question is as it was.
    core.answer_permission("a".to_owned(), "req".to_owned(), "allow".to_owned());
    assert!(!waiting(&core));
    for reset in [
        problem(ErrorKind::NotFound),
        Event::Disconnected("lost".to_owned()),
        Event::Connected(soyeht_client::Snapshot::default()),
    ] {
        ask_permission(&core, "req");
        lock(&core.replica).answered.insert("req".to_owned());
        lock(&core.replica).take(Event::Harnesses(Vec::new(), None));
        assert!(waiting(&core));
        lock(&core.replica).take(reset);
        assert!(!waiting(&core));
    }
    // Once a question is no longer asked about, its id is not kept.
    ask_permission(&core, "req");
    lock(&core.replica).answered.insert("req".to_owned());
    lock(&core.replica).take(permission_requested("req2"));
    assert!(!waiting(&core));
}

fn enter_key() -> KeyPress {
    KeyPress {
        key: crate::terminal::TerminalKey::Enter,
        control: false,
        alt: false,
        shift: false,
    }
}

/// Every way something is typed into the terminal `t`.
const TERMINAL_INPUTS: [fn(&Core); 3] = [
    |core| core.type_text("t".to_owned(), "ls".to_owned()),
    |core| core.press_key("t".to_owned(), enter_key()),
    |core| core.paste("t".to_owned(), "ls".to_owned()),
];

/// The terminal pane `t`, connected, which printed `lines` numbered lines and then `more`.
fn terminal_with(lines: usize, more: &str) -> Arc<Core> {
    let core = Core::new(Arc::new(Silent));
    connected_pane(&core, "t", "terminal");
    let output: String = (0..lines).map(|line| format!("line {line}\r\n")).collect();
    let mut replica = lock(&core.replica);
    let screen = replica.state.screen_mut("t").unwrap();
    screen.feed(format!("{output}{more}").as_bytes());
    drop(replica);
    core
}

#[test]
fn terminal_input_while_disconnected_is_refused_with_the_clients_words() {
    for action in TERMINAL_INPUTS {
        let core = Core::new(Arc::new(Silent));
        assert!(core.overview().problem.is_none());
        action(&core);
        assert!(core.overview().problem.is_some());
    }
}

#[test]
fn terminal_input_returns_a_scrolled_back_view_to_the_live_bottom() {
    let core = terminal_with(100, "");
    for action in TERMINAL_INPUTS {
        {
            let mut replica = lock(&core.replica);
            let screen = replica.state.screen_mut("t").unwrap();
            assert!(screen.scroll_by(10.0) && screen.scrolled_back());
        }
        action(&core);
        assert!(
            !lock(&core.replica)
                .state
                .screen("t")
                .unwrap()
                .scrolled_back()
        );
    }
}

fn frame_text(frame: &TerminalFrame) -> Vec<String> {
    frame
        .lines
        .iter()
        .map(|runs| runs.iter().map(|run| run.text.as_str()).collect())
        .collect()
}

/// The lines the terminal took, and whether it shows history then.
fn scroll(core: &Core, lines: f32, allow_program: bool) -> (f32, bool) {
    let scroll = core.scroll_terminal("t".to_owned(), lines, 1, 2, false, allow_program);
    (scroll.consumed, scroll.scrolled_back)
}

#[test]
fn scrolling_shows_history_keeps_place_on_output_and_returns_to_the_end() {
    let core = terminal_with(60, "");

    let live = core.terminal("t".to_owned()).unwrap();
    assert!(!live.scrolled_back);
    assert!(!live.takes_wheel);
    assert!(live.cursor.is_some());

    // Dragging up at the live bottom of a plain shell takes nothing.
    assert_eq!(scroll(&core, -2.0, true), (0.0, false));

    // Fractional scroll accumulates until a whole line moves, and counts as taken.
    assert_eq!(scroll(&core, 0.4, true), (0.4, false));
    assert_eq!(scroll(&core, 5.6, true), (5.6, true));
    let scrolled = core.terminal("t".to_owned()).unwrap();
    assert!(scrolled.scrolled_back);
    assert!(scrolled.cursor.is_none());
    let shown = frame_text(&scrolled);
    assert_ne!(shown, frame_text(&live));

    // New output arriving while scrolled back does not move what is read.
    lock(&core.replica).take(Event::Terminal(StreamOutput::Bytes {
        pane_id: "t".to_owned(),
        bytes: b"after 1\r\nafter 2\r\nafter 3\r\n".to_vec(),
    }));
    let after_output = core.terminal("t".to_owned()).unwrap();
    assert!(after_output.scrolled_back);
    assert_eq!(frame_text(&after_output), shown);

    // Scrolling back past the live bottom takes only the lines left in history (6 + 3 new lines).
    assert_eq!(scroll(&core, -5.0, true), (-5.0, true));
    assert_eq!(scroll(&core, -5.0, true), (-4.0, false));

    // Jumping back to the live end clears scrolled_back and shows the new output.
    assert!(scroll(&core, 5.0, true).1);
    assert_eq!(
        core.scroll_terminal("t".to_owned(), 0.0, 0, 0, true, true),
        TerminalScroll {
            consumed: 0.0,
            scrolled_back: false,
        }
    );
    let back = core.terminal("t".to_owned()).unwrap();
    assert!(!back.scrolled_back);
    assert!(back.cursor.is_some());
    assert!(
        frame_text(&back)
            .iter()
            .any(|line| line.contains("after 3"))
    );
}

#[test]
fn scrolling_a_mouse_program_or_alternate_screen_does_not_enter_history() {
    for sequence in ["\x1b[?1000h\x1b[?1006hhello", "\x1b[?1049hhello"] {
        let core = terminal_with(40, sequence);
        assert!(core.terminal("t".to_owned()).unwrap().takes_wheel);
        // A drag takes all lines (sent or kept as a fraction); a fling takes nothing.
        assert_eq!(scroll(&core, 0.4, true), (0.4, false));
        assert_eq!(scroll(&core, 3.0, true), (3.0, false));
        assert_eq!(scroll(&core, 3.0, false), (0.0, false));
        let frame = core.terminal("t".to_owned()).unwrap();
        assert!(!frame.scrolled_back, "{sequence:?}");
        assert!(core.overview().problem.is_none(), "{sequence:?}");
    }
}

#[test]
fn scrolling_while_disconnected_sends_nothing_and_does_not_fail() {
    let core = Core::new(Arc::new(Silent));
    assert_eq!(scroll(&core, 5.0, true), (0.0, false));
    assert_eq!(
        core.scroll_terminal("t".to_owned(), 0.0, 0, 0, true, true),
        TerminalScroll {
            consumed: 0.0,
            scrolled_back: false,
        }
    );
    assert!(core.overview().problem.is_none());
}

fn harness_info(id: &str, name: &str) -> soyeht_protocol::HarnessInfo {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": name, "available": true, "installed": true,
        "setupState": "ready", "capabilities": [], "options": [], "authMethods": []
    }))
    .unwrap()
}

/// What ends everything on its way: the connection lost, and made again.
fn resets() -> [Event; 2] {
    [
        Event::Disconnected("lost".to_owned()),
        Event::Connected(soyeht_client::Snapshot::default()),
    ]
}

fn agent_core() -> Arc<Core> {
    agent_core_with(Arc::new(Silent)).0
}

pub(super) fn agent_core_with(listener: Arc<dyn Listener>) -> (Arc<Core>, impl std::any::Any) {
    let core = Core::new(listener);
    let (engine, inbox) = Engine::start(PathBuf::from("no-engine.sock"));
    *lock(&core.engine) = Some(Arc::new(engine));
    let mut replica = lock(&core.replica);
    replica.take(one_agent("idle"));
    replica.take(Event::Harnesses(
        vec![
            harness_info("registry.a", "Alpha"),
            harness_info("registry.b", "Beta"),
        ],
        None,
    ));
    drop(replica);
    (core, inbox)
}

fn switch_event(name: EventName, to: &str) -> Event {
    Event::Notification {
        name,
        params: serde_json::json!({
            "eventId": "1", "at": "2026-10-01T00:00:00Z", "paneId": "a",
            "fromHarness": "registry.a", "toHarness": to,
            "newSessionId": "s2", "markerSeq": "2", "reason": "no", "restored": true
        }),
    }
}

pub(super) fn config_event(name: EventName, config_id: &str) -> Event {
    Event::Notification {
        name,
        params: serde_json::json!({
            "eventId": "1", "at": "2026-10-01T00:00:00Z", "paneId": "a",
            "operationId": "o", "configId": config_id, "value": "m2", "reason": "no"
        }),
    }
}

#[test]
fn a_harness_switch_is_busy_from_the_press_and_ends_on_reply_or_reset() {
    let pending = Pending::Switch {
        to: "registry.b".to_owned(),
    };
    for end in [
        switch_event(EventName::PaneHarnessSwitchStarted, "registry.b"),
        switch_event(EventName::PaneHarnessSwitchDone, "registry.b"),
        switch_event(EventName::PaneHarnessSwitchFailed, "registry.b"),
        Event::SwitchRefused {
            pane_id: "a".to_owned(),
            cause: "busy".to_owned(),
            reason: "busy".to_owned(),
        },
    ]
    .into_iter()
    .chain(resets())
    {
        let core = agent_core();
        core.switch_harness("a".to_owned(), "registry.b".to_owned());
        let during = core.composer("a".to_owned()).unwrap();
        assert!(during.harness.busy && !during.harness.can_switch && during.configuring);
        assert!(
            composer::switch_command(
                &lock(&core.replica).state,
                "a",
                "registry.b",
                Some(&pending),
            )
            .is_none()
        );
        core.choose_option("a".to_owned(), "model".to_owned(), "m2".to_owned());
        assert_eq!(lock(&core.replica).pending.get("a"), Some(&pending));
        let started = matches!(
            end,
            Event::Notification {
                name: EventName::PaneHarnessSwitchStarted,
                ..
            }
        );
        lock(&core.replica).take(end);
        assert!(!lock(&core.replica).pending.contains_key("a"));
        if started {
            let switching = core.composer("a".to_owned()).unwrap();
            assert!(
                switching.configuring && switching.harness.busy && !switching.harness.can_switch
            );
            core.choose_option("a".to_owned(), "model".to_owned(), "m2".to_owned());
            assert!(!lock(&core.replica).pending.contains_key("a"));
        }
    }
}

#[test]
fn a_config_change_marks_configuring_blocks_switch_and_ends_on_reply_or_reset() {
    let pending = Pending::Config {
        config_id: "model".to_owned(),
    };
    for end in [
        config_event(EventName::PaneConfigChanged, "model"),
        config_event(EventName::PaneConfigFailed, "model"),
        problem(ErrorKind::InternalError),
    ]
    .into_iter()
    .chain(resets())
    {
        let core = agent_core();
        core.choose_option("a".to_owned(), "model".to_owned(), "m2".to_owned());
        let during = core.composer("a".to_owned()).unwrap();
        assert!(during.configuring && !during.harness.can_switch);
        core.switch_harness("a".to_owned(), "registry.b".to_owned());
        assert_eq!(lock(&core.replica).pending.get("a"), Some(&pending));
        lock(&core.replica).take(end);
        assert!(!lock(&core.replica).pending.contains_key("a"));
    }
}

#[test]
fn pending_switch_and_config_ignore_each_others_notifications() {
    let core = agent_core();
    core.switch_harness("a".to_owned(), "registry.b".to_owned());
    for unrelated in [
        config_event(EventName::PaneConfigChanged, "model"),
        config_event(EventName::PaneConfigFailed, "model"),
        switch_event(EventName::PaneHarnessSwitchStarted, "registry.c"),
        switch_event(EventName::PaneHarnessSwitchDone, "registry.c"),
        switch_event(EventName::PaneHarnessSwitchFailed, "registry.c"),
    ] {
        lock(&core.replica).take(unrelated);
        let controls = core.composer("a".to_owned()).unwrap();
        assert!(controls.harness.busy && !controls.harness.can_switch && controls.configuring);
    }

    let core = agent_core();
    let expected = Pending::Config {
        config_id: "model".to_owned(),
    };
    core.choose_option("a".to_owned(), "model".to_owned(), "m2".to_owned());
    for unrelated in [
        switch_event(EventName::PaneHarnessSwitchStarted, "registry.b"),
        switch_event(EventName::PaneHarnessSwitchDone, "registry.b"),
        switch_event(EventName::PaneHarnessSwitchFailed, "registry.b"),
        config_event(EventName::PaneConfigChanged, "effort"),
        config_event(EventName::PaneConfigFailed, "effort"),
    ] {
        lock(&core.replica).take(unrelated);
        assert_eq!(lock(&core.replica).pending.get("a"), Some(&expected));
        let controls = core.composer("a".to_owned()).unwrap();
        assert!(controls.configuring && !controls.harness.can_switch);
    }

    let closed = Event::Notification {
        name: EventName::PaneClosed,
        params: serde_json::json!({"eventId": "1", "at": "2026-10-01T00:00:00Z", "paneId": "a"}),
    };
    lock(&core.replica).take(closed);
    assert!(!lock(&core.replica).pending.contains_key("a"));
}

#[test]
fn rescanning_harnesses_shows_loading_at_once_and_ignores_a_second_press() {
    // A second press while loading is not sent: one reply answers the one read in flight.
    let core = agent_core();
    assert!(core.harness_choices("a".to_owned()).unwrap().loaded);
    // The read of the menu itself was still on its way: its answer does not end the new one.
    core.load_harnesses(false);
    core.load_harnesses(true);
    lock(&core.replica).take(Event::Harnesses(Vec::new(), None));
    assert!(!core.harness_choices("a".to_owned()).unwrap().loaded);
    core.load_harnesses(true);
    lock(&core.replica).take(Event::Harnesses(
        vec![
            harness_info("registry.a", "Alpha"),
            harness_info("registry.c", "Gamma"),
        ],
        None,
    ));
    let after = core.harness_choices("a".to_owned()).unwrap();
    assert!(after.loaded);
    assert_eq!(after.sections[0].items[0].id, "registry.c");

    for end in [Event::HarnessesFailed].into_iter().chain(resets()) {
        let core = agent_core();
        core.load_harnesses(true);
        assert!(!core.harness_choices("a".to_owned()).unwrap().loaded);
        lock(&core.replica).take(end);
        assert!(!lock(&core.replica).rescanning_harnesses);
    }
}
