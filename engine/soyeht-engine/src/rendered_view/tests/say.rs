//! `pane.view.say`: typed whole and once, and only while what the engine was told says the harness
//! waits at its prompt, checked before the paste and again before the Enter.

use super::prompt::{ask_about, id_of, kind_of, last_item};
use super::*;
use crate::offload::Offload;
use crate::terminal_foreground::sample;
use crate::test_panes::{Answering, Featured};
use soyeht_protocol::ErrorKind;
use soyeht_ptyd::wire::{FEATURE_FOREGROUND, Foreground, Program, Request, Response};
use std::sync::{Mutex, atomic::AtomicUsize, atomic::Ordering};

const CLAUDE: &str = "registry.claude-acp";

/// A stand-in terminal: what it was typed, the most bytes it takes of one write, and the most it
/// takes in all.
#[derive(Clone)]
pub(super) struct Terminal {
    typed: Arc<Mutex<Vec<u8>>>,
    operations: Arc<Mutex<Vec<String>>>,
    room: Arc<AtomicUsize>,
    left: Arc<AtomicUsize>,
    lost: Arc<std::sync::atomic::AtomicBool>,
    /// What it says runs in front; nothing when it could not be read.
    front: Arc<Mutex<Option<Program>>>,
}

impl Terminal {
    pub(super) fn link(rig: &mut Rig) -> Self {
        let terminal = Self {
            typed: Arc::default(),
            operations: Arc::default(),
            room: Arc::new(AtomicUsize::new(7)),
            left: Arc::new(AtomicUsize::new(usize::MAX)),
            lost: Arc::default(),
            front: Arc::default(),
        };
        let held = terminal.clone();
        let supervisor = Answering(move |request| {
            let (bytes, operation_key) = match request {
                Request::Input {
                    bytes,
                    operation_key,
                    ..
                } => (bytes, operation_key),
                Request::Foreground { instance_ids } => {
                    let front = held.front.lock().unwrap().clone();
                    let answer = |program: Program| Foreground {
                        instance_id: instance_ids[0].clone(),
                        programs: vec![program],
                        truncated: false,
                    };
                    let answers = front.map(answer).into_iter().collect();
                    return Ok(Response::Foregrounds(answers));
                }
                _ => return Ok(Response::Ok),
            };
            if held.lost.load(Ordering::SeqCst) {
                return Err(soyeht_ptyd::Error::InvalidResponse);
            }
            let bytes = STANDARD.decode(bytes).unwrap();
            let room = held.room.load(Ordering::SeqCst);
            let taken = bytes.len().min(room).min(held.left.load(Ordering::SeqCst));
            held.left.fetch_sub(taken, Ordering::SeqCst);
            held.typed
                .lock()
                .unwrap()
                .extend_from_slice(&bytes[..taken]);
            held.operations.lock().unwrap().push(operation_key);
            Ok(Response::Accepted { bytes: taken })
        });
        let features = vec![FEATURE_FOREGROUND.into()];
        rig.core
            .link_supervisor(Box::new(Featured(Box::new(supervisor), features)));
        terminal
    }

    /// The terminal runs `program` in front from now on, or cannot be read.
    pub(super) fn in_front(&self, program: Option<&str>) {
        let program = program.map(|exe| sample(41, None, exe, &[exe]));
        *self.front.lock().unwrap() = program;
    }

    pub(super) fn typed(&self) -> String {
        String::from_utf8(self.typed.lock().unwrap().clone()).unwrap()
    }
}

pub(super) fn pasted(message: &str) -> String {
    format!("\u{1b}[200~{message}\u{1b}[201~")
}

pub(super) fn entered(message: &str) -> String {
    pasted(message) + "\r"
}

pub(super) fn starts(rig: &mut Rig, hook: &str, source: Option<&str>) {
    let mut params = json!({"harness": CLAUDE, "sessionId": SESSION});
    if let Some(source) = source {
        params["source"] = json!(source);
    }
    rig.call_as(hook, "pane.view.bind", params).unwrap();
}

/// The pane whose harness waits at its prompt since it started: the rig, the connection of its
/// hook and its terminal.
pub(super) fn started() -> (Rig, String, Terminal) {
    let mut rig = Rig::read_once();
    let terminal = Terminal::link(&mut rig);
    let hook = rig.pane_connection();
    starts(&mut rig, &hook, Some("startup"));
    // The person is looking at the view, so a question is shown in it as it is asked.
    rig.read(None).unwrap();
    (rig, hook, terminal)
}

/// The cursor a client holds after a read: the view's epoch and newest `seq`.
fn cursor(rig: &mut Rig) -> (String, String) {
    let page = rig.read(None).unwrap();
    let text = |name: &str| page[name].as_str().unwrap().to_owned();
    (text("epoch"), text("lastSeq"))
}

fn say_params(rig: &Rig, at: &(String, String), text: &str, key: &str) -> Value {
    json!({"paneId": rig.pane, "epoch": at.0, "afterSeq": at.1, "text": text,
        "idempotencyKey": key})
}

fn say_at(rig: &mut Rig, at: &(String, String), text: &str, key: &str) -> Result<Value> {
    let params = say_params(rig, at, text, key);
    rig.call("pane.view.say", params)
}

/// What saying `text` after reading the view now is answered with.
fn say(rig: &mut Rig, text: &str, key: &str) -> Result<Value> {
    let at = cursor(rig);
    say_at(rig, &at, text, key)
}

pub(super) fn hook_says(rig: &mut Rig, hook: &str, told: Value) {
    let mut params = json!({"harness": CLAUDE, "event": "settled"});
    for (name, value) in told.as_object().unwrap() {
        params[name] = value.clone();
    }
    rig.call_as(hook, "pane.view.ask", params).unwrap();
}

pub(super) fn turn_ends(rig: &mut Rig, hook: &str) {
    hook_says(rig, hook, json!({"turnEnded": true}));
}

/// The Enter of the person sends what is in the input line, and the turn runs to its end.
pub(super) fn turn_runs(rig: &mut Rig, hook: &str) {
    let pane = rig.pane.clone();
    crate::rendered_view::input_sent(&mut rig.core, &pane, &STANDARD.encode("\r"));
    prompt_sent(rig, hook);
    turn_ends(rig, hook);
}

pub(super) fn prompt_sent(rig: &mut Rig, hook: &str) {
    hook_says(rig, hook, json!({"promptSent": true}));
}

pub(super) fn input(rig: &mut Rig, bytes: &[u8], key: &str) {
    rig.call(
        "pane.input",
        json!({"paneId": rig.pane, "bytes": STANDARD.encode(bytes), "idempotencyKey": key}),
    )
    .unwrap();
}

fn idle(rig: &mut Rig) -> bool {
    rig.read(None).unwrap()["idle"].as_bool().unwrap()
}

/// The request `method` as far as its first wait off the lock.
pub(super) fn begin(rig: &mut Rig, method: &str, params: Value) -> Offload {
    let connection = rig.connection.clone();
    let request = json!({"jsonrpc":"2.0","id":2,"method":method,"params":params});
    match rig.core.dispatch(&connection, request).unwrap() {
        Outcome::Offload(offload) => offload,
        _ => panic!("{method} did not wait"),
    }
}

/// The work of `offload`, whose result is applied when the returned closure is called: what a
/// test does in between happens while the engine is off the lock.
pub(super) fn work(offload: Offload) -> impl FnOnce(&mut Rig) -> Outcome {
    let (_, work, _) = offload.into_parts();
    let apply = work();
    move |rig| apply(&mut rig.core).unwrap()
}

pub(super) fn answered(outcome: Outcome) -> Value {
    match outcome {
        Outcome::Reply(value) => value,
        _ => panic!("the message was not answered"),
    }
}

pub(super) fn entering(outcome: Outcome) -> Offload {
    match outcome {
        Outcome::Offload(offload) => offload,
        _ => panic!("the message was answered without its Enter"),
    }
}

#[test]
fn a_message_is_typed_whole_as_one_paste_and_once_for_its_key() {
    let (mut rig, _, terminal) = started();
    let at = cursor(&mut rig);
    let text = "fix \u{1b}[201~the\r\ntest\u{3}\r";
    let sent = say_at(&mut rig, &at, text, "m-1").unwrap();
    let typed = entered("fix [201~the\ntest");
    assert_eq!(terminal.typed(), typed);
    assert_eq!(
        sent,
        json!({"acceptedBytes": typed.len(), "complete": true})
    );
    // The same key is answered with what happened, whatever cursor comes with it, and types
    // nothing more; before and after the outcome is durable.
    assert_eq!(say(&mut rig, text, "m-1").unwrap(), sent);
    rig.core.flush_all_input_receipts().unwrap();
    assert_eq!(say_at(&mut rig, &at, text, "m-1").unwrap(), sent);
    assert_eq!(terminal.typed(), typed);
    let reused = say(&mut rig, "another", "m-1");
    assert_eq!(kind_of(reused), ErrorKind::IdempotencyConflict);
}

#[test]
fn only_the_end_of_a_turn_says_the_harness_is_back_at_its_prompt() {
    let (mut rig, hook, terminal) = started();
    assert!(idle(&mut rig));
    let refused = |rig: &mut Rig, key: &str| {
        assert!(!idle(rig), "{key}");
        assert_eq!(
            kind_of(say(rig, "hello", &format!("say-{key}"))),
            ErrorKind::HarnessBusy,
            "{key}"
        );
    };
    // A message sent leaves the harness working until its turn ends.
    say(&mut rig, "one", "m-1").unwrap();
    refused(&mut rig, "after-say");
    turn_runs(&mut rig, &hook);
    assert!(idle(&mut rig));
    // A prompt sent at the computer, a tool that ran, a key of the person: a draft, an arrow
    // that moves in a menu, a click.
    prompt_sent(&mut rig, &hook);
    refused(&mut rig, "prompt-sent");
    turn_ends(&mut rig, &hook);
    hook_says(&mut rig, &hook, json!({"tool": "Bash", "summary": "ls"}));
    refused(&mut rig, "tool-ran");
    for (bytes, key) in [
        (&b"draft"[..], "draft"),
        (b"\x1b[B", "arrow"),
        (b"\x1b[<0;4;2M", "click"),
    ] {
        turn_runs(&mut rig, &hook);
        input(&mut rig, bytes, key);
        refused(&mut rig, key);
    }
    // What the terminal says by itself, a pointer that only moves and its wheel change nothing.
    turn_runs(&mut rig, &hook);
    for (bytes, key) in [
        (&b"\x1b[I"[..], "focus"),
        (b"\x1b[<35;4;2M\x1b[<35;5;2M", "pointer"),
        (b"\x1b[<64;4;2M", "wheel"),
    ] {
        input(&mut rig, bytes, key);
        assert!(idle(&mut rig), "{key}");
    }
    // A change of `idle` is told to the clients.
    rig.changes();
    hook_says(&mut rig, &hook, json!({}));
    assert_eq!(rig.changes().len(), 1);
    assert_eq!(terminal.typed().matches('\r').count(), 1);
}

#[test]
fn a_draft_typed_while_the_harness_works_holds_messages_until_a_prompt_is_sent() {
    let (mut rig, hook, terminal) = started();
    prompt_sent(&mut rig, &hook);
    input(&mut rig, b"half a thought", "draft");
    let left = terminal.typed();
    // Neither a tool that ran nor the end of the turn says the draft is gone, however many.
    for turn in ["first", "second"] {
        hook_says(&mut rig, &hook, json!({"tool": "Bash", "summary": "ls"}));
        turn_ends(&mut rig, &hook);
        assert!(!idle(&mut rig), "{turn}");
        assert_eq!(kind_of(say(&mut rig, "hi", turn)), ErrorKind::HarnessBusy);
    }
    assert_eq!(terminal.typed(), left, "nothing was typed");
    input(&mut rig, b"\r", "enter");
    // The clients are told when a message can go, not at the turn ends that change nothing.
    rig.changes();
    prompt_sent(&mut rig, &hook);
    assert_eq!(rig.changes().len(), 0);
    turn_ends(&mut rig, &hook);
    assert_eq!(rig.changes().len(), 1);
    say(&mut rig, "hi", "after").unwrap();
    assert_eq!(terminal.typed(), left + "\r" + &entered("hi"));

    // The session cleared at its prompt has an empty line too.
    input(&mut rig, b"/clear", "clear");
    starts(&mut rig, &hook, Some("clear"));
    assert!(idle(&mut rig));
}

#[test]
fn a_prompt_that_was_sent_takes_only_what_was_typed_before_its_enter() {
    let (mut rig, hook, _) = started();
    let cases: [(&[&[u8]], bool); 6] = [
        (&[b"hello", b"\r"], true),
        (&[b"hello\r"], true),
        // Typed between the Enter and the hook of its prompt.
        (&[b"hello\r", b"dr"], false),
        // An Enter after it sends it too.
        (&[b"hello\r", b"dr", b"\r"], true),
        // A new line of the prompt, and a paste that ends with one, are no Enter.
        (&[b"\r", b"dr\x1b\r"], false),
        (&[b"\r", b"\x1b[200~dr\r\x1b[201~"], false),
    ];
    for (case, (inputs, taken)) in cases.into_iter().enumerate() {
        for (at, bytes) in inputs.iter().enumerate() {
            input(&mut rig, bytes, &format!("{case}-{at}"));
        }
        prompt_sent(&mut rig, &hook);
        turn_ends(&mut rig, &hook);
        assert_eq!(idle(&mut rig), taken, "case {case}");
        turn_runs(&mut rig, &hook);
        assert!(idle(&mut rig), "case {case}");
    }
    // A prompt written while the harness works waits in its queue, and a draft is begun after it:
    // the queued prompt runs a whole turn, and the draft is still in the line.
    prompt_sent(&mut rig, &hook);
    input(&mut rig, b"queued\r", "queued");
    input(&mut rig, b"next thought", "next");
    turn_ends(&mut rig, &hook);
    for _ in 0..2 {
        assert!(!idle(&mut rig));
        prompt_sent(&mut rig, &hook);
        turn_ends(&mut rig, &hook);
    }
    assert_eq!(kind_of(say(&mut rig, "hi", "m-1")), ErrorKind::HarnessBusy);
}

#[test]
fn only_what_can_leave_text_in_the_input_line_counts_as_a_draft() {
    let (mut rig, hook, _) = started();
    let after = |rig: &mut Rig, bytes: &[u8], key: &str| {
        input(rig, bytes, key);
        turn_ends(rig, &hook);
        idle(rig)
    };
    // What the terminal says by itself, and a pointer that only passes.
    turn_runs(&mut rig, &hook);
    for (bytes, key) in [
        (&b"\x1b[I"[..], "focus"),
        (b"\x1b[12;40R", "cursor"),
        (b"\x1b[?62;4c", "device"),
        (b"\x1b[<35;4;2M", "pointer"),
        (b"\x1b[<64;4;2M", "wheel"),
    ] {
        assert!(after(&mut rig, bytes, key), "{key}");
    }
    // The first key after a question answers it; one after that may be a draft.
    ask_about(&mut rig, &hook, "Bash");
    assert!(after(&mut rig, b"1", "answer"));
    ask_about(&mut rig, &hook, "Bash");
    input(&mut rig, b"1", "answer-again");
    assert!(!after(&mut rig, b"x", "draft"));
}

#[test]
fn a_question_that_appeared_after_the_read_refuses_the_message() {
    let (mut rig, hook, terminal) = started();
    let before = cursor(&mut rig);
    ask_about(&mut rig, &hook, "Bash");
    let refused = say_at(&mut rig, &before, "yes", "m-1");
    assert_eq!(kind_of(refused), ErrorKind::StaleReference);
    // A client that read the question and says anyway is refused too.
    assert_eq!(
        kind_of(say(&mut rig, "yes", "m-2")),
        ErrorKind::StaleReference
    );
    assert_eq!(terminal.typed(), "");
    // Answered from the phone: the dialog took the key, and the harness goes on working. A
    // cursor from before the question is still one that never saw it.
    let item = id_of(&last_item(&mut rig));
    rig.call(
        "pane.view.answer",
        json!({"paneId": rig.pane, "itemId": item, "optionId": "1", "idempotencyKey": "a-1"}),
    )
    .unwrap();
    assert_eq!(kind_of(say(&mut rig, "yes", "m-3")), ErrorKind::HarnessBusy);
    turn_ends(&mut rig, &hook);
    let late = say_at(&mut rig, &before, "yes", "m-4");
    assert_eq!(kind_of(late), ErrorKind::StaleReference);
    say(&mut rig, "go on", "m-5").unwrap();
    assert_eq!(terminal.typed(), "1".to_owned() + &entered("go on"));
}

#[test]
fn what_happens_between_the_check_the_paste_and_the_enter_holds_the_enter_back() {
    type Event = fn(&mut Rig, &str);
    let asks: Event = |rig, hook| {
        ask_about(rig, hook, "Bash");
    };
    let prompt_sent: Event = |rig, hook| hook_says(rig, hook, json!({}));
    let turn_of_its_own: Event = |rig, hook| {
        hook_says(rig, hook, json!({}));
        turn_ends(rig, hook);
    };
    for (event, refused) in [
        (asks, "stale_reference"),
        (prompt_sent, "harness_busy"),
        (turn_of_its_own, "harness_busy"),
    ] {
        for before_the_paste in [true, false] {
            let (mut rig, hook, terminal) = started();
            let at = cursor(&mut rig);
            let params = say_params(&rig, &at, "yes", "m-1");
            let offload = begin(&mut rig, "pane.view.say", params);
            if before_the_paste {
                event(&mut rig, &hook);
            }
            let apply = work(offload);
            if !before_the_paste {
                event(&mut rig, &hook);
            }
            let result = answered(apply(&mut rig));
            assert_eq!(
                result,
                json!({"acceptedBytes": pasted("yes").len(), "complete": false,
                    "refused": refused}),
                "{before_the_paste}"
            );
            assert_eq!(terminal.typed(), pasted("yes"), "no Enter");
            // A retry of the key is the same answer and types nothing more.
            assert_eq!(say_at(&mut rig, &at, "yes", "m-1").unwrap(), result);
            assert_eq!(terminal.typed(), pasted("yes"));
        }
    }
}

#[test]
fn a_key_at_the_computer_while_the_message_is_pasted_holds_the_enter_back() {
    let (mut rig, _, terminal) = started();
    let at = cursor(&mut rig);
    let params = say_params(&rig, &at, "yes", "m-1");
    let apply = work(begin(&mut rig, "pane.view.say", params));
    // Its bytes wait behind the message's turn.
    let key = json!({"paneId": rig.pane, "bytes": STANDARD.encode(b"\x1b[B"),
        "idempotencyKey": "arrow"});
    let arrow = begin(&mut rig, "pane.input", key);
    let result = answered(apply(&mut rig));
    assert_eq!(result["refused"], "harness_busy", "{result}");
    let apply = work(arrow);
    apply(&mut rig);
    assert_eq!(terminal.typed(), pasted("yes") + "\u{1b}[B");

    // With nothing in between, the Enter follows the paste.
    let (mut rig, _, terminal) = started();
    let at = cursor(&mut rig);
    let params = say_params(&rig, &at, "yes", "m-1");
    let apply = work(begin(&mut rig, "pane.view.say", params));
    let enter = entering(apply(&mut rig));
    assert_eq!(terminal.typed(), pasted("yes"));
    let apply = work(enter);
    assert_eq!(answered(apply(&mut rig))["complete"], true);
    assert_eq!(terminal.typed(), entered("yes"));
}

#[test]
fn only_a_harness_known_to_wait_at_its_prompt_is_typed_for() {
    let mut rig = Rig::read_once();
    let terminal = Terminal::link(&mut rig);
    let hook = rig.pane_connection();
    // Soyeht chose the session, so the view is live; the harness may still ask to be trusted.
    // The same holds after the engine restarts, which forgets what it was told.
    let gates = |rig: &mut Rig| {
        let page = rig.read(None).unwrap();
        (
            page["reportsQuestions"] == true,
            page["started"] == true,
            page["idle"] == true,
        )
    };
    assert_eq!(gates(&mut rig), (true, false, false));
    assert_eq!(kind_of(say(&mut rig, "1", "m-1")), ErrorKind::TerminalOnly);
    // A start that was not seen to reach the prompt, or one with no word of how it started.
    for source in [Some("resume"), Some("compact"), None] {
        starts(&mut rig, &hook, source);
        assert_eq!(gates(&mut rig), (true, false, false), "{source:?}");
    }
    assert_eq!(kind_of(say(&mut rig, "1", "m-2")), ErrorKind::TerminalOnly);
    // The end of a turn says both, once a prompt was sent: how a restarted engine learns it
    // again. A draft may have been typed before it knew the process.
    turn_ends(&mut rig, &hook);
    assert_eq!(gates(&mut rig), (true, true, false));
    turn_runs(&mut rig, &hook);
    assert_eq!(gates(&mut rig), (true, true, true));
    say(&mut rig, "1", "m-3").unwrap();
    starts(&mut rig, &hook, Some("clear"));
    assert_eq!(gates(&mut rig), (true, true, true));

    // A harness with no dialog the engine knows, started or not.
    let pane = rig.pane.clone();
    let session = rig.core.terminal_harnesses.get_mut(&pane).unwrap();
    session.harness = soyeht_pane_state::HarnessIdentity::known("registry.cursor", None).unwrap();
    rig.call_as(
        &hook,
        "pane.view.bind",
        json!({"harness": "registry.cursor", "sessionId": SESSION}),
    )
    .unwrap();
    assert!(!gates(&mut rig).0);
    assert_eq!(kind_of(say(&mut rig, "1", "m-4")), ErrorKind::TerminalOnly);

    // A harness a person started may have been wired to tell its session and no dialog.
    rig.core.terminal_harnesses.remove(&pane);
    starts(&mut rig, &hook, Some("startup"));
    assert!(!gates(&mut rig).0);
    assert_eq!(kind_of(say(&mut rig, "1", "m-5")), ErrorKind::TerminalOnly);
    assert_eq!(terminal.typed(), entered("1"));
}

#[test]
fn a_session_the_log_names_says_nothing_of_the_prompt() {
    let harness = soyeht_transcript::harness(CLAUDE).unwrap();
    let mut rig = Rig::read_once();
    let pane = rig.pane.clone();
    let other = "0190aaaa-bbbb-cccc-dddd-eeeeffff0002".to_owned();
    crate::rendered_view::bind::adopt(&mut rig.core, &pane, harness, other).unwrap();
    let page = rig.read(None).unwrap();
    assert_eq!(
        (&page["started"], &page["idle"]),
        (&json!(false), &json!(false))
    );

    // Another session found there after a start leaves the prompt unknown.
    let (mut rig, _, _) = started();
    let pane = rig.pane.clone();
    let other = "0190aaaa-bbbb-cccc-dddd-eeeeffff0002".to_owned();
    crate::rendered_view::bind::adopt(&mut rig.core, &pane, harness, other).unwrap();
    assert!(!idle(&mut rig));
}

#[test]
fn a_view_that_is_not_the_one_held_and_a_process_that_ended_are_refused() {
    let (mut rig, _, terminal) = started();
    let at = cursor(&mut rig);
    let stale = |rig: &mut Rig, at: &(String, String)| kind_of(say_at(rig, at, "hi", "m-1"));
    let other = ("another".to_owned(), at.1.clone());
    assert_eq!(stale(&mut rig, &other), ErrorKind::StaleReference);
    let ahead = (at.0.clone(), "999".to_owned());
    assert_eq!(stale(&mut rig, &ahead), ErrorKind::StaleReference);
    // Nobody read for a while: the engine let the view go and does not know what came since.
    rig.advance(RENDERED_VIEW_WATCH_SEC as i64 * 1000 + 1);
    advance(&mut rig.core).unwrap();
    assert_eq!(stale(&mut rig, &at), ErrorKind::StaleReference);
    // A record that went away leaves a view that is not live.
    std::fs::remove_file(rig.record()).unwrap();
    rig.advance(interval());
    let gone = cursor(&mut rig);
    assert_eq!(stale(&mut rig, &gone), ErrorKind::StaleReference);
    rig.append(&user_line("b"));
    rig.advance(interval() * 8);
    let back = cursor(&mut rig);
    let pane = rig.pane.clone();
    rig.core.panes.get_mut(&pane).unwrap().stored.pane.state = soyeht_protocol::PaneState::Dead;
    assert_eq!(stale(&mut rig, &back), ErrorKind::StaleReference);
    assert_eq!(terminal.typed(), "");
}

#[test]
fn a_message_of_nothing_or_over_one_input_and_a_caller_that_is_no_person_are_refused() {
    let (mut rig, hook, terminal) = started();
    let chunk = soyeht_protocol::client_policy::TERMINAL_INPUT_CHUNK_BYTES;
    for (text, key) in [
        (" \u{3}\n".to_owned(), "empty"),
        ("x".repeat(chunk - pasted("").len()), "long"),
    ] {
        let refused = say(&mut rig, &text, key);
        assert_eq!(kind_of(refused), ErrorKind::InvalidParams, "{key}");
    }
    let at = cursor(&mut rig);
    let params = say_params(&rig, &at, "hi", "own");
    let refused = rig.call_as(&hook, "pane.view.say", params);
    assert_eq!(kind_of(refused), ErrorKind::ForbiddenRole);
    assert_eq!(terminal.typed(), "");
}

#[test]
fn a_part_of_a_message_leaves_the_prompt_unknown_and_nothing_typed_leaves_it_as_it_was() {
    let (mut rig, hook, terminal) = started();
    terminal.room.store(0, Ordering::SeqCst);
    let none = say(&mut rig, "hi", "m-1").unwrap();
    assert_eq!(none, json!({"acceptedBytes": 0, "complete": false}));
    assert!(idle(&mut rig), "nothing reached the terminal");

    terminal.room.store(64, Ordering::SeqCst);
    terminal.left.store(5, Ordering::SeqCst);
    let part = say(&mut rig, "hi", "m-2").unwrap();
    assert_eq!(part, json!({"acceptedBytes": 5, "complete": false}));
    terminal.left.store(usize::MAX, Ordering::SeqCst);
    assert_eq!(kind_of(say(&mut rig, "hi", "m-3")), ErrorKind::HarnessBusy);
    assert_eq!(terminal.typed(), &pasted("hi")[..5]);
    // The part typed is in the input line until a prompt is sent.
    turn_ends(&mut rig, &hook);
    assert!(!idle(&mut rig));
    turn_runs(&mut rig, &hook);
    say(&mut rig, "hi", "m-4").unwrap();
}

#[test]
fn a_message_whose_outcome_is_unknown_is_never_typed_again_however_late() {
    let (mut rig, _, terminal) = started();
    // The Enter is lost: the paste arrived, and nobody knows whether the Enter did.
    let at = cursor(&mut rig);
    let params = say_params(&rig, &at, "hi", "m-1");
    let apply = work(begin(&mut rig, "pane.view.say", params));
    let enter = entering(apply(&mut rig));
    terminal.lost.store(true, Ordering::SeqCst);
    let (_, lost, _) = enter.into_parts();
    assert!(lost()(&mut rig.core).is_err());

    let relinked = Terminal::link(&mut rig);
    let again = say_at(&mut rig, &at, "hi", "m-1");
    assert_eq!(kind_of(again), ErrorKind::ResyncRequired);
    assert_eq!(kind_of(say(&mut rig, "hi", "m-2")), ErrorKind::HarnessBusy);

    // The supervisor still holds the operation; long after, the sweep has looked at it.
    let operation = terminal.operations.lock().unwrap()[0].clone();
    rig.core.watch_orphan_input(operation);
    let later = chrono::Utc::now().timestamp() + 3_600;
    rig.clock.0.store(later * 1_000, Ordering::SeqCst);
    rig.core.flush_input_receipts().unwrap();
    let again = say_at(&mut rig, &at, "hi", "m-1");
    assert_eq!(kind_of(again), ErrorKind::ResyncRequired);
    assert_eq!(relinked.typed(), "");
}
