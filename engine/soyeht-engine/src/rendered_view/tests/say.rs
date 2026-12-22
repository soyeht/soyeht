//! `pane.view.say`: typed whole and once, and only while nothing the engine was told says a
//! question of the harness may be on the screen.

use super::prompt::{ask_about, id_of, kind_of, last_item};
use super::*;
use crate::test_panes::Answering;
use soyeht_protocol::ErrorKind;
use soyeht_ptyd::wire::{Request, Response};
use std::sync::{Mutex, atomic::AtomicUsize, atomic::Ordering};

const CLAUDE: &str = "registry.claude-acp";

/// A stand-in terminal: what it was typed, and the most bytes it takes of one write.
#[derive(Clone)]
struct Terminal {
    typed: Arc<Mutex<Vec<u8>>>,
    room: Arc<AtomicUsize>,
    lost: Arc<std::sync::atomic::AtomicBool>,
}

impl Terminal {
    fn link(rig: &mut Rig) -> Self {
        let terminal = Self {
            typed: Arc::default(),
            room: Arc::new(AtomicUsize::new(7)),
            lost: Arc::default(),
        };
        let held = terminal.clone();
        rig.core.link_supervisor(Box::new(Answering(move |request| {
            let Request::Input { bytes, .. } = request else {
                return Ok(Response::Ok);
            };
            if held.lost.load(Ordering::SeqCst) {
                return Err(soyeht_ptyd::Error::InvalidResponse);
            }
            let bytes = STANDARD.decode(bytes).unwrap();
            let taken = bytes.len().min(held.room.load(Ordering::SeqCst));
            held.typed
                .lock()
                .unwrap()
                .extend_from_slice(&bytes[..taken]);
            Ok(Response::Accepted { bytes: taken })
        })));
        terminal
    }

    fn typed(&self) -> String {
        String::from_utf8(self.typed.lock().unwrap().clone()).unwrap()
    }
}

/// The pane whose harness has told its session: the rig, the connection of its hook and its
/// terminal.
fn started() -> (Rig, String, Terminal) {
    let mut rig = Rig::read_once();
    let terminal = Terminal::link(&mut rig);
    let hook = rig.pane_connection();
    rig.bind(&hook, CLAUDE, SESSION).unwrap();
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

fn say_at(rig: &mut Rig, at: &(String, String), text: &str, key: &str) -> Result<Value> {
    rig.call(
        "pane.view.say",
        json!({"paneId": rig.pane, "epoch": at.0, "afterSeq": at.1, "text": text,
            "idempotencyKey": key}),
    )
}

/// What saying `text` after reading the view now is answered with.
fn say(rig: &mut Rig, text: &str, key: &str) -> Result<Value> {
    let at = cursor(rig);
    say_at(rig, &at, text, key)
}

fn hook_says(rig: &mut Rig, hook: &str, told: Value) {
    let mut params = json!({"harness": CLAUDE, "event": "settled"});
    for (name, value) in told.as_object().unwrap() {
        params[name] = value.clone();
    }
    rig.call_as(hook, "pane.view.ask", params).unwrap();
}

#[test]
fn a_message_is_typed_whole_as_one_paste_and_once_for_its_key() {
    let (mut rig, _, terminal) = started();
    let at = cursor(&mut rig);
    let text = "fix \u{1b}[201~the\r\ntest\u{3}\r";
    let sent = say_at(&mut rig, &at, text, "m-1").unwrap();
    let typed = "\u{1b}[200~fix [201~the\ntest\u{1b}[201~\r";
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
    // Answered from the phone: the dialog took the key. A cursor from before the question is
    // still one that never saw it.
    let item = id_of(&last_item(&mut rig));
    rig.call(
        "pane.view.answer",
        json!({"paneId": rig.pane, "itemId": item, "optionId": "1", "idempotencyKey": "a-1"}),
    )
    .unwrap();
    let late = say_at(&mut rig, &before, "yes", "m-3");
    assert_eq!(kind_of(late), ErrorKind::StaleReference);
    say(&mut rig, "go on", "m-4").unwrap();
    assert_eq!(terminal.typed(), "1\u{1b}[200~go on\u{1b}[201~\r");
}

#[test]
fn a_question_ended_by_input_alone_may_still_be_on_the_screen() {
    let (mut rig, hook, terminal) = started();
    ask_about(&mut rig, &hook, "Bash");
    // An arrow key at the computer moves the highlight of the dialog and leaves it there.
    rig.call(
        "pane.input",
        json!({"paneId": rig.pane, "bytes": STANDARD.encode(b"\x1b[B"),
            "idempotencyKey": "arrow"}),
    )
    .unwrap();
    assert_eq!(last_item(&mut rig)["tool"]["status"], "completed");
    assert_eq!(
        kind_of(say(&mut rig, "hello", "m-1")),
        ErrorKind::TerminalOnly
    );
    // The end of another call says nothing of this one.
    hook_says(&mut rig, &hook, json!({"tool": "Bash", "summary": "ls"}));
    assert_eq!(
        kind_of(say(&mut rig, "hello", "m-2")),
        ErrorKind::TerminalOnly
    );
    assert_eq!(terminal.typed(), "\u{1b}[B");
    // The end of its own call does, and so does the end of the turn.
    hook_says(
        &mut rig,
        &hook,
        json!({"tool": "Bash", "summary": "touch ./probe-file"}),
    );
    say(&mut rig, "hello", "m-3").unwrap();
    ask_about(&mut rig, &hook, "Write");
    hook_says(&mut rig, &hook, json!({}));
    say(&mut rig, "again", "m-4").unwrap();
    // Two calls that look the same are two dialogs: the end of one leaves the other.
    ask_about(&mut rig, &hook, "Bash");
    ask_about(&mut rig, &hook, "Bash");
    let ran = json!({"tool": "Bash", "summary": "touch ./probe-file"});
    hook_says(&mut rig, &hook, ran.clone());
    assert_eq!(
        kind_of(say(&mut rig, "more", "m-5")),
        ErrorKind::TerminalOnly
    );
    hook_says(&mut rig, &hook, ran);
    say(&mut rig, "more", "m-6").unwrap();
}

#[test]
fn only_a_started_harness_whose_dialogs_are_reported_is_typed_for() {
    let mut rig = Rig::read_once();
    let terminal = Terminal::link(&mut rig);
    let hook = rig.pane_connection();
    // Soyeht chose the session, so the view is live; the harness may still ask to be trusted.
    let page = rig.read(None).unwrap();
    assert_eq!(
        (&page["reportsQuestions"], &page["started"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(kind_of(say(&mut rig, "1", "m-1")), ErrorKind::TerminalOnly);
    // A turn that ends is a session that runs: how a restarted engine learns it again.
    hook_says(&mut rig, &hook, json!({}));
    assert_eq!(rig.read(None).unwrap()["started"], true);
    say(&mut rig, "1", "m-2").unwrap();

    // A harness with no dialog the engine knows, started or not.
    let pane = rig.pane.clone();
    let session = rig.core.terminal_harnesses.get_mut(&pane).unwrap();
    session.harness = soyeht_pane_state::HarnessIdentity::known("registry.cursor", None).unwrap();
    rig.bind(&hook, "registry.cursor", SESSION).unwrap();
    let page = rig.read(None).unwrap();
    assert_eq!(
        (&page["reportsQuestions"], &page["started"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(kind_of(say(&mut rig, "1", "m-3")), ErrorKind::TerminalOnly);

    // A harness a person started may have been wired to tell its session and no dialog.
    rig.core.terminal_harnesses.remove(&pane);
    rig.bind(&hook, CLAUDE, SESSION).unwrap();
    assert_eq!(rig.read(None).unwrap()["reportsQuestions"], false);
    assert_eq!(kind_of(say(&mut rig, "1", "m-4")), ErrorKind::TerminalOnly);
    assert_eq!(terminal.typed(), "\u{1b}[200~1\u{1b}[201~\r");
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
        ("x".repeat(chunk), "long"),
    ] {
        let refused = say(&mut rig, &text, key);
        assert_eq!(kind_of(refused), ErrorKind::InvalidParams, "{key}");
    }
    let at = cursor(&mut rig);
    let refused = rig.call_as(
        &hook,
        "pane.view.say",
        json!({"paneId": rig.pane, "epoch": at.0, "afterSeq": at.1, "text": "hi",
            "idempotencyKey": "own"}),
    );
    assert_eq!(kind_of(refused), ErrorKind::ForbiddenRole);
    assert_eq!(terminal.typed(), "");
}

#[test]
fn a_terminal_that_takes_nothing_is_given_up_on_and_an_unknown_outcome_is_never_typed_again() {
    let (mut rig, _, terminal) = started();
    terminal.room.store(0, Ordering::SeqCst);
    let none = say(&mut rig, "hi", "m-1").unwrap();
    assert_eq!(none, json!({"acceptedBytes": 0, "complete": false}));

    // The write is lost: nobody knows what arrived, and the same key types nothing.
    terminal.room.store(64, Ordering::SeqCst);
    terminal.lost.store(true, Ordering::SeqCst);
    assert!(say(&mut rig, "hi", "m-2").is_err());
    Terminal::link(&mut rig);
    let again = say(&mut rig, "hi", "m-2");
    assert_eq!(kind_of(again), ErrorKind::ResyncRequired);
    assert_eq!(terminal.typed(), "");
}
