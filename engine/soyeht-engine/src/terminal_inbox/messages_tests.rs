//! Tests for the terminal message wire surface: snapshot, `pane.message` events, paste,
//! dismiss, status, R24 notes, 60 s escalation and terminal-sender chain termination.

use super::*;
use crate::{
    dispatch::Outcome,
    outbox,
    ports::StorePort,
    supervisor_link::tests::Manual,
    terminal_foreground::tests::program,
    terminal_harness::TerminalHarnessSession,
    test_panes::{
        Answering, Featured, as_agent, core_with_workspace, insert_agent_pane, insert_terminal_pane,
    },
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use soyeht_protocol::{ErrorKind, PromptOrigin, TerminalHarness, limits, method};
use soyeht_ptyd::wire::{
    FEATURE_FOREGROUND, FEATURE_GUARDED_INPUT, Foreground, Program, Request, Response,
};
use soyeht_store::terminal_messages::{self, StateChange, TerminalMessageState as StoreState};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicI64, AtomicUsize, Ordering},
};

const WORKSPACE: &str = "workspace-1";

fn harness_program() -> Program {
    program(71, "/nowhere/bin/claude", &["claude"])
}

struct WireRig {
    core: Core,
    directory: std::path::PathBuf,
    clock: Arc<Manual>,
    human: String,
    human_rx: outbox::Receiver,
    sender: String,
    /// What runs in front of each terminal.
    front: Arc<Mutex<Program>>,
    _other_rx: Vec<outbox::Receiver>,
}

impl WireRig {
    fn new() -> Self {
        let (mut core, directory) = core_with_workspace(WORKSPACE);
        let clock = Arc::new(Manual(AtomicI64::new(1_000_000)));
        core.clock = clock.clone();
        core.background = crate::offload::Background::inline();
        let (tx, human_rx) = outbox::channel();
        let human = core.connect(true, true, tx).unwrap();
        let hello = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
            "client":"test","clientVersion":"1","protocolVersion":1}});
        let welcome = match core.dispatch(&human, hello).unwrap() {
            Outcome::Reply(v) => v,
            _ => panic!("hello did not reply"),
        };
        assert!(
            welcome["capabilities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c == "terminal-messages"),
            "{welcome}"
        );
        core.clients.get_mut(&human).unwrap().events = true;
        let mut rig = Self {
            core,
            directory,
            clock,
            human,
            human_rx,
            sender: String::new(),
            front: Arc::new(Mutex::new(harness_program())),
            _other_rx: Vec::new(),
        };
        rig.sender = rig.agent("sender");
        rig.terminal("Reviews", true);
        rig
    }

    fn agent(&mut self, id: &str) -> String {
        insert_agent_pane(&mut self.core, &self.directory, id, WORKSPACE);
        self.connect_agent(id)
    }

    /// A connection of the agent that runs in the pane `id`.
    fn connect_agent(&mut self, id: &str) -> String {
        let (tx, rx) = outbox::channel();
        self._other_rx.push(rx);
        as_agent(&mut self.core, id, tx)
    }

    fn terminal(&mut self, name: &str, harness: bool) -> String {
        let id = insert_terminal_pane(&mut self.core, &self.directory, name, false);
        let stored = &mut self.core.panes.get_mut(&id).unwrap().stored;
        stored.pane.workspace_id = WORKSPACE.into();
        stored.instance_id = Some(format!("{name}-inst"));
        stored.supervisor_id = Some("sup-1".into());
        stored.pane.terminal_harness = harness.then(|| TerminalHarness {
            id: "registry.test".into(),
            name: "Test Harness".into(),
            version: None,
        });
        let saved = stored.clone();
        StorePort::mutate(&mut self.core.store, "test", &id, "seed-pane", |change| {
            change.insert_pane(&saved)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
        id
    }

    fn link_fake_terminal(&mut self, limit: usize) -> (Arc<Mutex<Vec<u8>>>, Arc<AtomicUsize>) {
        let written: Arc<Mutex<Vec<u8>>> = Arc::default();
        let cap = Arc::new(AtomicUsize::new(limit));
        let w = written.clone();
        let c = cap.clone();
        let front = self.front.clone();
        let port = Answering(move |req| {
            let bytes = match req {
                Request::GuardedInput {
                    bytes,
                    expected_pid,
                    ..
                } => {
                    assert_eq!(expected_pid, front.lock().unwrap().pid);
                    bytes
                }
                Request::Foreground { instance_ids } => {
                    let programs = vec![front.lock().unwrap().clone()];
                    let of = |instance_id| Foreground {
                        instance_id,
                        programs: programs.clone(),
                        truncated: false,
                    };
                    return Ok(Response::Foregrounds(
                        instance_ids.into_iter().map(of).collect(),
                    ));
                }
                _ => return Ok(Response::Ok),
            };
            let raw = STANDARD.decode(bytes).unwrap();
            let left = c.load(Ordering::SeqCst);
            let take = raw.len().min(left);
            c.fetch_sub(take, Ordering::SeqCst);
            w.lock().unwrap().extend_from_slice(&raw[..take]);
            Ok(Response::Accepted { bytes: take })
        });
        let features = [FEATURE_FOREGROUND, FEATURE_GUARDED_INPUT];
        self.core.link_supervisor(Box::new(Featured(
            Box::new(port),
            features.map(str::to_owned).to_vec(),
        )));
        (written, cap)
    }

    fn call(&mut self, conn: &str, method: &str, params: Value) -> Result<Value> {
        let req = json!({"jsonrpc":"2.0","id":2,"method":method,"params":params});
        match self.core.dispatch_inline(conn, req)? {
            Outcome::Reply(v) => Ok(v),
            _ => panic!("{method} did not reply"),
        }
    }

    /// The person has the message `id` of the reviewer pasted.
    fn paste(&mut self, id: &str, key: &str) -> Result<Value> {
        let human = self.human.clone();
        let params = json!({"paneId":"Reviews-pane","messageId":id,"idempotencyKey":key});
        self.call(&human, method::PANE_MESSAGE_PASTE, params)
    }

    fn dismiss(&mut self, params: Value) -> Result<Value> {
        let human = self.human.clone();
        self.call(&human, method::PANE_MESSAGE_DISMISS, params)
    }

    /// The sender was told once, in a note that says each of `words` and not the message.
    fn one_note(&self, words: &[&str], secret: &str) {
        let queue = &self.core.agents.get("sender").unwrap().state.queue;
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].origin, PromptOrigin::Automatic);
        let text = &queue[0].text;
        assert!(words.iter().all(|word| text.contains(word)), "{text}");
        assert!(!text.contains(secret), "{text}");
    }

    fn send(&mut self, from: &str, pane_id: &str, text: &str) -> Value {
        let params = json!({
            "targetPaneId": pane_id,
            "text": text,
            "idempotencyKey": uuid::Uuid::new_v4().to_string(),
        });
        self.core
            .agent_peer_method(from, method::AGENT_MESSAGE, &params)
            .unwrap()
    }

    /// The label of the message `text` that `from` sends the reviewer.
    fn sent(&mut self, from: &str, text: &str) -> String {
        let answer = self.send(from, "Reviews-pane", text);
        answer["messageId"].as_str().unwrap().to_owned()
    }

    fn snapshot_pane(&mut self, pane_id: &str) -> Value {
        let human = self.human.clone();
        let req = json!({"jsonrpc":"2.0","id":9,"method":"state.snapshot","params":{}});
        let parts = match self.core.dispatch(&human, req).unwrap() {
            Outcome::Snapshot { parts, .. } => parts,
            _ => panic!("snapshot did not return parts"),
        };
        for frame in parts {
            let soyeht_protocol::frame::Frame::Json(bytes) = frame else {
                continue;
            };
            let msg: Value = serde_json::from_slice(&bytes).unwrap();
            if msg["params"]["section"] == "panes" {
                for pane in msg["params"]["data"].as_array().unwrap() {
                    if pane["paneId"] == pane_id {
                        return pane.clone();
                    }
                }
            }
        }
        panic!("pane {pane_id} not in snapshot");
    }

    fn message_events(&mut self) -> Vec<Value> {
        crate::test_panes::notifications(&mut self.human_rx)
            .into_iter()
            .filter(|(name, _)| name == "pane.message")
            .map(|(_, params)| params)
            .collect()
    }

    fn advance(&self, ms: i64) {
        self.clock.0.fetch_add(ms, Ordering::SeqCst);
    }

    fn finish(self) {
        crate::test_paths::remove_after(self.core, self.directory);
    }
}

#[test]
fn snapshot_and_events_follow_a_message_through_its_life() {
    let mut rig = WireRig::new();
    let (_written, _) = rig.link_fake_terminal(usize::MAX);
    assert!(
        rig.snapshot_pane("Reviews-pane")
            .get("terminalMessages")
            .is_none()
    );

    let long = "a".repeat(limits::TERMINAL_MESSAGE_PREVIEW_CHARS + 20);
    let sender = rig.sender.clone();
    let first = rig.send(&sender, "Reviews-pane", &long);
    let second = rig.send(&sender, "Reviews-pane", "second");
    let id1 = first["messageId"].as_str().unwrap().to_owned();
    let id2 = second["messageId"].as_str().unwrap().to_owned();

    let events = rig.message_events();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["paneId"], "Reviews-pane");
    assert_eq!(events[0]["message"]["messageId"], id1);
    assert_eq!(events[0]["message"]["state"], "queued");
    assert_eq!(events[0]["message"]["reason"], "by_hand");
    assert_eq!(
        events[0]["message"]["preview"]
            .as_str()
            .unwrap()
            .chars()
            .count(),
        limits::TERMINAL_MESSAGE_PREVIEW_CHARS
    );

    // Paste first: open messages come before pasted in snapshot.
    rig.paste(&id1, "p-1").unwrap();
    let states: Vec<String> = rig
        .message_events()
        .into_iter()
        .filter(|e| e["message"]["messageId"] == id1.as_str())
        .map(|e| e["message"]["state"].as_str().unwrap().to_owned())
        .collect();
    // The read before the paste names what is in front, which may change why a message waits.
    assert_eq!(states, ["queued", "typing", "pasted"]);

    let snap = rig.snapshot_pane("Reviews-pane");
    let items = snap["terminalMessages"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["messageId"], id2);
    assert_eq!(items[0]["state"], "queued");
    assert_eq!(items[1]["messageId"], id1);
    assert_eq!(items[1]["state"], "pasted");

    // Dismiss both: final events are emitted and snapshot no longer carries terminalMessages.
    rig.dismiss(json!({"paneId":"Reviews-pane","sourcePaneId":"sender","idempotencyKey":"d-all"}))
        .unwrap();
    let ended = rig.message_events();
    assert_eq!(ended.len(), 2);
    assert!(ended.iter().all(|e| e["message"]["state"] == "dismissed"));
    assert!(
        rig.snapshot_pane("Reviews-pane")
            .get("terminalMessages")
            .is_none()
    );

    // `pane.updated` never carries `terminalMessages`.
    let updated = model::pane_updated(&rig.core.panes["Reviews-pane"].stored.pane)
        .unwrap()
        .1;
    assert!(updated["pane"].get("terminalMessages").is_none());
    rig.finish();
}

#[test]
fn paste_writes_bracketed_without_enter_refuses_question_and_forbids_agent() {
    let mut rig = WireRig::new();
    let (written, cap) = rig.link_fake_terminal(usize::MAX);
    let sender = rig.sender.clone();
    let sent = rig.send(&sender, "Reviews-pane", "check this");
    let id = sent["messageId"].as_str().unwrap().to_owned();

    // Agent role is forbidden.
    let err = rig
        .call(
            &sender,
            method::PANE_MESSAGE_PASTE,
            json!({"paneId":"Reviews-pane","messageId":id,"idempotencyKey":"a-1"}),
        )
        .unwrap_err();
    assert_eq!(errors::kind(&err), ErrorKind::ForbiddenRole);

    // The harness ended a moment ago: the shell in front of the terminal gets nothing.
    *rig.front.lock().unwrap() = program(70, "/bin/zsh", &["-zsh"]);
    let saved = rig
        .core
        .panes
        .get_mut("Reviews-pane")
        .unwrap()
        .stored
        .pane
        .terminal_harness
        .clone();
    let err = rig.paste(&id, "t-1").unwrap_err();
    assert_eq!(errors::kind(&err), ErrorKind::TerminalOnly);
    assert!(written.lock().unwrap().is_empty());
    *rig.front.lock().unwrap() = harness_program();
    rig.core
        .panes
        .get_mut("Reviews-pane")
        .unwrap()
        .stored
        .pane
        .terminal_harness = saved;

    // Whole paste writes bracketed text with no Enter and repeats idempotently.
    let res = rig.paste(&id, "p-1").unwrap();
    let label = id.strip_prefix("m:").unwrap();
    let sent = terminal_messages::by_message_id(&rig.core.store, label);
    let text = super::typed_text(&rig.core, &sent.unwrap().unwrap());
    assert!(
        text.starts_with(&format!("[sender → Reviews · {id}]\n")) && text.ends_with("check this")
    );
    let expected = format!("\u{1b}[200~{text}\u{1b}[201~");
    assert_eq!(
        String::from_utf8(written.lock().unwrap().clone()).unwrap(),
        expected
    );
    assert_eq!(res["state"], "pasted");
    assert_eq!(res["complete"], true);
    assert_eq!(res["acceptedBytes"], expected.len());
    let again = rig.paste(&id, "p-1").unwrap();
    assert_eq!(again, res);
    assert_eq!(written.lock().unwrap().len(), expected.len());

    // Asked again by a client that did not hear the answer: it is told, and nothing is written.
    let told = rig.paste(&id, "p-2").unwrap();
    assert_eq!(told, res);
    assert_eq!(written.lock().unwrap().len(), expected.len());

    // Partial paste -> needs_you.
    let sent2 = rig.send(&sender, "Reviews-pane", "partial body");
    let id2 = sent2["messageId"].as_str().unwrap().to_owned();
    cap.store(10, Ordering::SeqCst);
    let partial = rig.paste(&id2, "p-3").unwrap();
    assert_eq!(partial["state"], "needs_you");
    assert_eq!(partial["complete"], false);
    assert_eq!(partial["acceptedBytes"], 10);

    // Question held -> harness_busy.
    let sent3 = rig.send(&sender, "Reviews-pane", "blocked by question");
    let id3 = sent3["messageId"].as_str().unwrap().to_owned();
    let session = TerminalHarnessSession::for_test("Reviews-key", 1, "sess-1");
    rig.core
        .panes
        .get_mut("Reviews-pane")
        .unwrap()
        .stored
        .pane
        .terminal_harness
        .as_mut()
        .unwrap()
        .id = session.harness.id().unwrap().to_owned();
    rig.core
        .terminal_harnesses
        .insert("Reviews-pane".into(), session);
    let binding = crate::pane_binding::binding_of(
        &rig.core.engine_key,
        &rig.core.panes["Reviews-pane"].stored,
    );
    let (tx, rx) = outbox::channel();
    rig._other_rx.push(rx);
    let hook = rig.core.connect(true, false, tx).unwrap();
    rig.call(
        &hook,
        method::HELLO,
        json!({"client":"hook","clientVersion":"1","protocolVersion":1,"binding":binding}),
    )
    .unwrap();
    rig.call(
        &hook,
        method::PANE_VIEW_ASK,
        json!({"harness":crate::agents::hooks::CLAUDE_HARNESS_ID,"event":"asked","tool":"Bash","summary":"ls"}),
    )
    .unwrap();
    let busy = rig.paste(&id3, "p-4").unwrap_err();
    assert_eq!(errors::kind(&busy), ErrorKind::HarnessBusy);
    rig.finish();
}

#[test]
fn dismiss_one_and_all_of_one_sender_and_refuses_typing() {
    let mut rig = WireRig::new();
    let sender = rig.sender.clone();
    let other = rig.agent("other");

    let m1 = rig.send(&sender, "Reviews-pane", "one");
    let m2 = rig.send(&sender, "Reviews-pane", "two");
    let m3 = rig.send(&other, "Reviews-pane", "from other");
    let id1 = m1["messageId"].as_str().unwrap().to_owned();
    let id2 = m2["messageId"].as_str().unwrap().to_owned();
    let id3 = m3["messageId"].as_str().unwrap().to_owned();

    // Dismiss one by messageId.
    let res = rig
        .dismiss(json!({"paneId":"Reviews-pane","messageId":id1,"idempotencyKey":"d-1"}))
        .unwrap();
    assert_eq!(res["messageIds"], json!([id1]));
    let next = terminal_messages::oldest_queued(&rig.core.store, "Reviews-pane")
        .unwrap()
        .unwrap();
    assert_eq!(format!("m:{}", next.accepted.message_id), id2);

    // Dismiss all of sender by sourcePaneId: leaves other's message queued.
    let res = rig
        .dismiss(json!({"paneId":"Reviews-pane","sourcePaneId":"sender","idempotencyKey":"d-2"}))
        .unwrap();
    assert_eq!(res["messageIds"], json!([id2]));
    let next = terminal_messages::oldest_queued(&rig.core.store, "Reviews-pane")
        .unwrap()
        .unwrap();
    assert_eq!(format!("m:{}", next.accepted.message_id), id3);

    // A message being typed is stale_reference.
    let p3 = m3["promptId"].as_str().unwrap().to_owned();
    let now = rig.core.now_ms();
    crate::ports::StorePort::mutate(&mut rig.core.store, "test", "t1", "x", |tx| {
        terminal_messages::set_state_in(
            tx,
            &p3,
            &StateChange {
                from: StoreState::Queued,
                to: StoreState::Typing,
                at_ms: now,
                reason: None,
                input_key: Some("op-1"),
            },
        )?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
    let err = rig
        .dismiss(json!({"paneId":"Reviews-pane","messageId":id3,"idempotencyKey":"d-3"}))
        .unwrap_err();
    assert_eq!(errors::kind(&err), ErrorKind::StaleReference);
    rig.finish();
}

#[test]
fn status_is_visible_to_sender_and_person_and_not_found_for_other_pane() {
    let mut rig = WireRig::new();
    let sender = rig.sender.clone();
    let other = rig.agent("other");
    let human = rig.human.clone();

    let sent = rig.send(&sender, "Reviews-pane", "status check");
    let id = sent["messageId"].as_str().unwrap().to_owned();
    let bare = id.strip_prefix("m:").unwrap();

    let from_sender = rig
        .call(
            &sender,
            method::AGENT_MESSAGE_STATUS,
            json!({"messageId": bare}),
        )
        .unwrap();
    assert_eq!(from_sender["messageId"], id);
    assert_eq!(from_sender["state"], "queued");
    assert_eq!(from_sender["delivery"], "held");
    assert_eq!(from_sender["reason"], "by_hand");
    assert_eq!(from_sender["confirmable"], false);

    let from_human = rig
        .call(
            &human,
            method::AGENT_MESSAGE_STATUS,
            json!({"messageId": id}),
        )
        .unwrap();
    assert_eq!(from_human["messageId"], id);

    let from_other = rig
        .call(
            &other,
            method::AGENT_MESSAGE_STATUS,
            json!({"messageId": id}),
        )
        .unwrap_err();
    assert_eq!(errors::kind(&from_other), ErrorKind::NotFound);
    rig.finish();
}

#[test]
fn one_note_is_sent_at_first_problem_and_no_second_one() {
    let mut rig = WireRig::new();
    let (_written, cap) = rig.link_fake_terminal(8);
    let sender = rig.sender.clone();
    let secret = "secret-body-never-in-note";
    let id = rig.sent(&sender, secret);

    // Partial paste -> needs_you -> sends one automatic note to sender.
    rig.paste(&id, "p-1").unwrap();
    rig.one_note(&[&id, "Reviews"], secret);

    // Dismissing the needs_you message must NOT send a second note.
    cap.store(usize::MAX, Ordering::SeqCst);
    rig.dismiss(json!({"paneId":"Reviews-pane","messageId":id,"idempotencyKey":"d-1"}))
        .unwrap();
    rig.one_note(&["may not have been delivered"], secret);
    rig.finish();
}

#[test]
fn escalation_fires_once_at_sixty_seconds_on_the_test_clock() {
    let mut rig = WireRig::new();
    let sender = rig.sender.clone();
    let secret = "never-in-escalation";
    let id = rig.sent(&sender, secret);

    let escalate_ms = limits::TERMINAL_ESCALATE_SEC as i64 * 1_000;
    rig.advance(escalate_ms - 1_000);
    advance(&mut rig.core).unwrap();
    assert!(
        rig.core
            .agents
            .get("sender")
            .unwrap()
            .state
            .queue
            .is_empty()
    );

    rig.advance(1_000);
    advance(&mut rig.core).unwrap();
    rig.one_note(&[&id, "Reviews", "by_hand"], secret);

    // Advancing further sends no second escalation.
    rig.advance(escalate_ms);
    advance(&mut rig.core).unwrap();
    assert_eq!(rig.core.agents.get("sender").unwrap().state.queue.len(), 1);
    rig.finish();
}

#[test]
fn a_note_to_a_terminal_sender_uses_soyeht_header_and_ends_the_chain() {
    let mut rig = WireRig::new();
    let term_sender = rig.terminal("Builder", true);
    let conn = rig.connect_agent(&term_sender);

    let id = rig.sent(&conn, "original-secret");

    // Dismissing on Reviews stores a note in Builder's inbox with source = None.
    rig.dismiss(json!({"paneId":"Reviews-pane","messageId":id,"idempotencyKey":"d-1"}))
        .unwrap();
    let note = terminal_messages::oldest_queued(&rig.core.store, &term_sender)
        .unwrap()
        .unwrap();
    assert!(note.accepted.source.is_none());
    assert!(note.accepted.idempotency_key.is_none());
    assert!(note.accepted.text.contains(&id), "{}", note.accepted.text);
    assert!(!note.accepted.text.contains("original-secret"));
    // Counts for no bound.
    let open = terminal_messages::open_of(&rig.core.store, &term_sender, "anyone", 0).unwrap();
    assert_eq!(open.total, 0);

    let note_label = peer::message_label(&note.accepted.message_id);
    let typed = super::typed_text(&rig.core, &note);
    let header = format!("[Soyeht \u{2192} Builder \u{b7} {note_label}]");
    assert!(typed.starts_with(&header), "{typed}");

    // Dismissing all of Soyeht's writes no further note anywhere (chain ends).
    let shown = rig.snapshot_pane(&term_sender)["terminalMessages"][0].clone();
    let from = &shown["source"]["paneId"];
    let ended = rig
        .dismiss(json!({"paneId":term_sender,"sourcePaneId":from,"idempotencyKey":"d-2"}))
        .unwrap();
    assert_eq!(ended["messageIds"], json!([note_label]));
    assert!(
        terminal_messages::oldest_queued(&rig.core.store, &term_sender)
            .unwrap()
            .is_none()
    );
    assert!(
        terminal_messages::oldest_queued(&rig.core.store, "Reviews-pane")
            .unwrap()
            .is_none()
    );
    rig.finish();
}

#[test]
fn a_message_that_waited_its_time_ends_with_its_strip_and_a_note() {
    for restarted in [false, true] {
        let mut rig = WireRig::new();
        let sender = rig.sender.clone();
        let id = rig.sent(&sender, "too late");
        if restarted {
            rig.core.tick_state_mut().terminal_messages = Notes::default();
            on_restart(&mut rig.core, &[]);
            advance(&mut rig.core).unwrap();
        }
        rig.advance(TTL_MS - 1);
        advance(&mut rig.core).unwrap();
        rig.message_events();
        assert!(!rig.snapshot_pane("Reviews-pane")["terminalMessages"].is_null());
        rig.advance(1);
        advance(&mut rig.core).unwrap();
        let events = rig.message_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["message"]["state"], "expired");
        assert!(rig.snapshot_pane("Reviews-pane")["terminalMessages"].is_null());
        let queue = &rig.core.agents.get("sender").unwrap().state.queue;
        let note = &queue.iter().last().unwrap().text;
        assert!(note.contains(&id) && note.contains("expired"), "{note}");
        rig.finish();
    }
}

#[test]
fn a_restart_does_not_tell_again_of_a_message_left_for_the_person() {
    let mut rig = WireRig::new();
    let (_written, _cap) = rig.link_fake_terminal(8);
    let sender = rig.sender.clone();
    let id = rig.sent(&sender, "half");
    rig.paste(&id, "p-1").unwrap();
    rig.one_note(&[&id], "half");

    rig.core.tick_state_mut().terminal_messages = Notes::default();
    on_restart(&mut rig.core, &[]);
    rig.dismiss(json!({"paneId":"Reviews-pane","messageId":id,"idempotencyKey":"d-1"}))
        .unwrap();
    rig.one_note(&[&id], "half");
    rig.finish();
}
