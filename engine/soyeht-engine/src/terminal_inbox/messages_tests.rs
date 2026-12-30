//! Tests for the terminal message wire surface: snapshot, `pane.message` events, paste,
//! dismiss, status, R24 notes, 60 s escalation and terminal-sender chain termination.

use super::*;
use crate::{
    dispatch::Outcome,
    outbox,
    ports::StorePort,
    rendered_view::{self, inbox},
    supervisor_link::tests::Manual,
    terminal_foreground::{
        Front, set_shell_for_test,
        tests::{drained, program},
    },
    terminal_harness::TerminalHarnessSession,
    terminal_status,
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
    /// What runs in front of each terminal, and what it printed.
    front: Arc<Mutex<Program>>,
    printed: Arc<Mutex<Vec<u8>>>,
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
        let Outcome::Reply(welcome) = core.dispatch(&human, hello).unwrap() else {
            panic!("hello did not reply");
        };
        let caps = welcome["capabilities"].as_array().unwrap();
        assert!(caps.iter().any(|c| c == "terminal-messages"), "{welcome}");
        core.clients.get_mut(&human).unwrap().events = true;
        let mut rig = Self {
            core,
            directory,
            clock,
            human,
            human_rx,
            sender: String::new(),
            front: Arc::new(Mutex::new(harness_program())),
            printed: Arc::default(),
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
        let harness_id = soyeht_protocol::readiness::HARNESSES[0].id;
        let harness_name = crate::agents::naming::builtin_label(harness_id).unwrap_or(harness_id);
        stored.pane.terminal_harness = harness.then(|| TerminalHarness {
            id: harness_id.into(),
            name: harness_name.into(),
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
        let printed = self.printed.clone();
        let clock = self.clock.clone();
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
                    if !w.lock().unwrap().is_empty() {
                        clock.0.fetch_add(3_000, Ordering::SeqCst);
                    }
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
                Request::Drain { from_seq, .. } => {
                    return Ok(drained(&printed.lock().unwrap(), from_seq));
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
        let features = [FEATURE_FOREGROUND, FEATURE_GUARDED_INPUT].map(str::to_owned);
        self.core
            .link_supervisor(Box::new(Featured(Box::new(port), features.to_vec())));
        (written, cap)
    }

    fn print(&mut self, bytes: &[u8]) {
        self.printed.lock().unwrap().extend_from_slice(bytes);
        self.core.drain_terminal("Reviews-pane").unwrap();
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

    fn set_typing(&mut self, pid: &str) {
        let now = self.core.now_ms();
        let step = StateChange {
            from: StoreState::Queued,
            to: StoreState::Typing,
            at_ms: now,
            reason: None,
            input_key: Some("op-1"),
        };
        StorePort::mutate(&mut self.core.store, "test", pid, "x", |tx| {
            terminal_messages::set_state_in(tx, pid, &step)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
    }

    fn pane(&self) -> &Pane {
        &self.core.panes["Reviews-pane"].stored.pane
    }

    fn pane_mut(&mut self) -> &mut Pane {
        &mut self.core.panes.get_mut("Reviews-pane").unwrap().stored.pane
    }

    fn status(&mut self, actor: &str, id: &str) -> Result<Value> {
        let params = json!({"messageId": id});
        self.call(actor, method::AGENT_MESSAGE_STATUS, params)
    }

    fn heads(&self, pane: &str) -> Vec<terminal_messages::TerminalMessage> {
        terminal_messages::queue_heads(&self.core.store, pane).unwrap()
    }

    fn finish(self) {
        crate::test_paths::remove_after(self.core, self.directory);
    }
}

#[test]
fn snapshot_and_events_follow_a_message_through_its_life() {
    let mut rig = WireRig::new();
    let (_written, _) = rig.link_fake_terminal(usize::MAX);
    assert!(rig.snapshot_pane("Reviews-pane")["terminalMessages"].is_null());

    let long = "a".repeat(limits::TERMINAL_MESSAGE_PREVIEW_CHARS + 20);
    let sender = rig.sender.clone();
    let id1 = rig.sent(&sender, &long);
    let id2 = rig.sent(&sender, "second");

    let events = rig.message_events();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["paneId"], "Reviews-pane");
    assert_eq!(events[0]["message"]["messageId"], id1);
    assert_eq!(events[0]["message"]["state"], "queued");
    assert_eq!(events[0]["message"]["reason"], "by_hand");
    let preview = events[0]["message"]["preview"].as_str().unwrap();
    let count = preview.chars().count();
    assert_eq!(count, limits::TERMINAL_MESSAGE_PREVIEW_CHARS);

    // Paste first: open messages come before pasted in snapshot.
    rig.paste(&id1, "p-1").unwrap();
    let states: Vec<String> = rig
        .message_events()
        .into_iter()
        .filter(|e| e["message"]["messageId"] == id1.as_str())
        .map(|e| e["message"]["state"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(states, ["typing", "pasted"]);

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
    assert!(rig.snapshot_pane("Reviews-pane")["terminalMessages"].is_null());

    // `pane.updated` never carries `terminalMessages`.
    let updated = model::pane_updated(rig.pane()).unwrap().1;
    assert!(updated["pane"].get("terminalMessages").is_none());
    rig.finish();
}

#[test]
fn paste_writes_bracketed_without_enter_refuses_question_and_forbids_agent() {
    let mut rig = WireRig::new();
    let (written, cap) = rig.link_fake_terminal(usize::MAX);
    let sender = rig.sender.clone();
    let id = rig.sent(&sender, "check this");

    // Agent role is forbidden.
    let params = json!({"paneId":"Reviews-pane","messageId":id,"idempotencyKey":"a-1"});
    let err = rig
        .call(&sender, method::PANE_MESSAGE_PASTE, params)
        .unwrap_err();
    assert_eq!(errors::kind(&err), ErrorKind::ForbiddenRole);

    // The harness ended a moment ago: the shell in front of the terminal gets nothing.
    *rig.front.lock().unwrap() = program(70, "/bin/zsh", &["-zsh"]);
    let saved = rig.pane().terminal_harness.clone();
    let err = rig.paste(&id, "t-1").unwrap_err();
    assert_eq!(errors::kind(&err), ErrorKind::TerminalOnly);
    assert!(written.lock().unwrap().is_empty());
    *rig.front.lock().unwrap() = harness_program();
    rig.pane_mut().terminal_harness = saved;

    // Whole paste writes bracketed text with no Enter and repeats idempotently.
    let res = rig.paste(&id, "p-1").unwrap();
    let label = id.strip_prefix("m:").unwrap();
    let sent = terminal_messages::by_message_id(&rig.core.store, label);
    let text = super::typed_text(&rig.core, &sent.unwrap().unwrap());
    assert!(
        text.starts_with(&format!("[sender → Reviews · {id}]\n")) && text.ends_with("check this")
    );
    let expected = format!("\u{1b}[200~{text}\u{1b}[201~");
    let wrote = String::from_utf8(written.lock().unwrap().clone()).unwrap();
    assert_eq!(wrote, expected);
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
    let id2 = rig.sent(&sender, "partial body");
    cap.store(10, Ordering::SeqCst);
    let partial = rig.paste(&id2, "p-3").unwrap();
    assert_eq!(partial["state"], "needs_you");
    assert_eq!(partial["complete"], false);
    assert_eq!(partial["acceptedBytes"], 10);

    // Question held -> harness_busy.
    let id3 = rig.sent(&sender, "blocked by question");
    let session = TerminalHarnessSession::for_test("Reviews-key", 1, "sess-1");
    let hid = session.harness.id().unwrap().to_owned();
    rig.pane_mut().terminal_harness.as_mut().unwrap().id = hid;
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

    let (id1, id2, m3) = (
        rig.sent(&sender, "one"),
        rig.sent(&sender, "two"),
        rig.send(&other, "Reviews-pane", "from other"),
    );
    let id3 = m3["messageId"].as_str().unwrap().to_owned();
    let head = |rig: &WireRig| format!("m:{}", rig.heads("Reviews-pane")[0].accepted.message_id);

    // Dismiss one by messageId.
    let res = rig
        .dismiss(json!({"paneId":"Reviews-pane","messageId":id1,"idempotencyKey":"d-1"}))
        .unwrap();
    assert_eq!(res["messageIds"], json!([id1]));
    assert_eq!(head(&rig), id2);

    // Dismiss all of sender by sourcePaneId: leaves other's message queued.
    let res = rig
        .dismiss(json!({"paneId":"Reviews-pane","sourcePaneId":"sender","idempotencyKey":"d-2"}))
        .unwrap();
    assert_eq!(res["messageIds"], json!([id2]));
    assert_eq!(head(&rig), id3);

    // A message being typed is stale_reference.
    rig.set_typing(m3["promptId"].as_str().unwrap());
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

    let id = rig.sent(&sender, "status check");
    let bare = id.strip_prefix("m:").unwrap();

    let from_sender = rig.status(&sender, bare).unwrap();
    assert_eq!(from_sender["messageId"], id);
    assert_eq!(from_sender["state"], "queued");
    assert_eq!(from_sender["delivery"], "held");
    assert_eq!(from_sender["reason"], "by_hand");
    assert_eq!(from_sender["confirmable"], false);

    assert_eq!(rig.status(&human, &id).unwrap()["messageId"], id);
    let from_other = rig.status(&other, &id).unwrap_err();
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
    let queue = &rig.core.agents.get("sender").unwrap().state.queue;
    assert!(queue.is_empty());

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
    let note = rig.heads(&term_sender).remove(0);
    assert!(note.accepted.source.is_none());
    assert!(note.accepted.idempotency_key.is_none());
    assert!(note.accepted.text.contains(&id), "{}", note.accepted.text);
    assert!(!note.accepted.text.contains("original-secret"));
    // Counts for no bound.
    let open = terminal_messages::open_of(&rig.core.store, &term_sender, "anyone", 0, "").unwrap();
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
    assert!(rig.heads(&term_sender).is_empty());
    assert!(rig.heads("Reviews-pane").is_empty());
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
            on_restart(&mut rig.core);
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
    on_restart(&mut rig.core);
    rig.dismiss(json!({"paneId":"Reviews-pane","messageId":id,"idempotencyKey":"d-1"}))
        .unwrap();
    rig.one_note(&[&id], "half");
    rig.finish();
}

fn set_harness(rig: &mut WireRig, slot: usize, front: Program) {
    let id = soyeht_protocol::readiness::HARNESSES[slot].id;
    let name = crate::agents::naming::builtin_label(id).unwrap_or(id);
    rig.pane_mut().terminal_harness = Some(TerminalHarness {
        id: id.into(),
        name: name.into(),
        version: None,
    });
    *rig.front.lock().unwrap() = front;
}

fn set_reporting_second(rig: &mut WireRig, state: &str) {
    let second = program(72, "/nowhere/bin/codex", &["codex"]);
    set_harness(rig, 1, second);
    set_shell_for_test(&mut rig.core, "Reviews-pane", "/bin/zsh", Some((5, 9)));
    let instance = rig.core.panes["Reviews-pane"].stored.instance_id.clone();
    let front = Front {
        pid: 72,
        reports_as: Some("codex"),
        asks_first: false,
        through_shell: false,
    };
    let read = rig.core.terminal_status_mut().number_read();
    terminal_status::take_front(
        &mut rig.core,
        "Reviews-pane",
        &instance.unwrap(),
        read,
        Some(front),
    )
    .unwrap();
    let report = format!("state={state}:app=codex");
    terminal_status::tests::tell(&mut rig.core, "Reviews-pane", &[&report]);
}

#[test]
fn harness_swap_does_not_block_new_harness_messages() {
    let mut rig = WireRig::new();
    let (written, _) = rig.link_fake_terminal(usize::MAX);
    let sender = rig.sender.clone();
    let id1 = rig.sent(&sender, "for first");

    set_reporting_second(&mut rig, "working");
    assert_eq!(super::held(&rig.core, rig.pane()), None);

    let sent2 = rig.send(&sender, "Reviews-pane", "for second");
    let id2 = sent2["messageId"].as_str().unwrap().to_owned();
    assert_eq!(sent2["reason"], "busy", "{sent2}");
    assert_eq!(rig.status(&sender, &id1).unwrap()["reason"], "not_running");
    assert_eq!(rig.status(&sender, &id2).unwrap()["reason"], "busy");

    let items = rig.snapshot_pane("Reviews-pane")["terminalMessages"].clone();
    assert_eq!(items[0]["reason"], "not_running", "{items}");
    assert_eq!(items[1]["reason"], "busy", "{items}");

    rig.message_events();
    super::reason_changed(&rig.core, "Reviews-pane");
    let events = rig.message_events();
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[0]["message"]["messageId"], id1);
    assert_eq!(events[0]["message"]["reason"], "not_running");
    assert_eq!(events[1]["message"]["messageId"], id2);
    assert_eq!(events[1]["message"]["reason"], "busy");

    rig.print("\u{203a} \r\n".as_bytes());
    rig.advance(2_000);
    terminal_status::tests::tell(&mut rig.core, "Reviews-pane", &["state=idle:app=codex"]);
    let typed = String::from_utf8(written.lock().unwrap().clone()).unwrap();
    assert!(
        typed.contains("for second") && !typed.contains("for first"),
        "{typed}"
    );
    let s1 = rig.status(&sender, &id1).unwrap();
    assert_eq!(s1["state"], "queued");
    assert_eq!(s1["reason"], "not_running");
    assert_ne!(rig.status(&sender, &id2).unwrap()["state"], "queued");
    rig.finish();
}

#[test]
fn foreign_queued_message_does_not_spin_the_tick() {
    let mut rig = WireRig::new();
    let (_written, _) = rig.link_fake_terminal(usize::MAX);
    let sender = rig.sender.clone();
    rig.sent(&sender, "for first");

    set_reporting_second(&mut rig, "idle");
    assert_eq!(super::held(&rig.core, rig.pane()), None);
    rig.advance(3_000);
    for _ in 0..2 {
        rendered_view::advance(&mut rig.core).unwrap();
        let mut next = crate::tick_due::Next::default();
        rendered_view::dues(&rig.core, &mut next, rig.core.now_ms());
        assert_eq!(next.soonest(), None);
    }
    rig.finish();
}

#[test]
fn paste_refuses_when_front_harness_differs_from_recipient() {
    let mut rig = WireRig::new();
    let (written, _) = rig.link_fake_terminal(usize::MAX);
    let sender = rig.sender.clone();
    let id = rig.sent(&sender, "only for first");

    let second = program(72, "/nowhere/bin/opencode", &["opencode"]);
    set_harness(&mut rig, 3, second.clone());
    let err = rig.paste(&id, "p-1").unwrap_err();
    assert_eq!(errors::kind(&err), ErrorKind::TerminalOnly);
    // Stale pane record, but fresh foreground scan already shows the second harness.
    set_harness(&mut rig, 0, second);
    let err = rig.paste(&id, "p-2").unwrap_err();
    assert_eq!(errors::kind(&err), ErrorKind::TerminalOnly);
    assert!(written.lock().unwrap().is_empty());
    let bare = id.strip_prefix("m:").unwrap();
    let row = terminal_messages::by_message_id(&rig.core.store, bare).unwrap();
    assert_eq!(row.unwrap().state, StoreState::Queued);
    rig.finish();
}

#[test]
fn paste_in_flight_blocks_second_paste_and_automatic_typing_until_finished() {
    let mut rig = WireRig::new();
    let (_written, _) = rig.link_fake_terminal(usize::MAX);
    let (sender, human) = (rig.sender.clone(), rig.human.clone());
    let (id1, id2) = (rig.sent(&sender, "first"), rig.sent(&sender, "second"));

    let req = json!({"jsonrpc":"2.0","id":2,"method":method::PANE_MESSAGE_PASTE,
        "params":{"paneId":"Reviews-pane","messageId":id1,"idempotencyKey":"p-1"}});
    let Outcome::Offload(scan) = rig.core.dispatch(&human, req).unwrap() else {
        panic!("expected foreground scan offload");
    };
    let Outcome::Offload(write) = scan.into_parts().1()(&mut rig.core).unwrap() else {
        panic!("expected write offload");
    };

    assert!(inbox::is_in_flight(&rig.core, "Reviews-pane"));
    let busy = rig.paste(&id2, "p-2").unwrap_err();
    assert_eq!(errors::kind(&busy), ErrorKind::HarnessBusy);
    assert!(write.into_parts().2(&mut rig.core).is_err());
    assert!(!inbox::is_in_flight(&rig.core, "Reviews-pane"));
    assert_eq!(rig.paste(&id2, "p-2-after").unwrap()["state"], "pasted");
    rig.finish();
}

#[test]
fn restart_closes_typing_message_of_dead_pane_with_one_closed_note() {
    let mut rig = WireRig::new();
    let sender = rig.sender.clone();
    let sent = rig.send(&sender, "Reviews-pane", "secret-body");
    let id = sent["messageId"].as_str().unwrap().to_owned();
    let pid = sent["promptId"].as_str().unwrap().to_owned();
    rig.set_typing(&pid);
    rig.pane_mut().state = soyeht_protocol::PaneState::Dead;
    rig.message_events();
    rig.core.tick_state_mut().terminal_messages = Notes::default();

    inbox::reconcile_on_restart(&mut rig.core);

    let row = terminal_messages::by_id(&rig.core.store, &pid).unwrap();
    assert_eq!(row.unwrap().state, StoreState::Closed);
    rig.one_note(&[&id, "Reviews", "the pane closed"], "secret-body");
    let events = rig.message_events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["message"]["state"], "closed");
    rig.finish();
}
