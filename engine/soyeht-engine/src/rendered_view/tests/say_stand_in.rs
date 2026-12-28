//! What the tests of `pane.view.say` share: a stand-in terminal that takes what the engine types
//! and draws it as the harness does, and the pane whose harness waits at its prompt.

use super::prompt::show_screen;
use super::*;
use crate::offload::Offload;
use crate::test_panes::Answering;
use soyeht_ptyd::wire::{Output, Request, Response};
use std::sync::{Mutex, atomic::AtomicUsize, atomic::Ordering};

pub(super) const CLAUDE: &str = "registry.claude-acp";

/// Claude Code's screen as it starts, its input prompt empty (`soyeht-transcript`'s captures).
pub(super) const AT_PROMPT: &str =
    include_str!("../../../../soyeht-transcript/tests/fixtures/claude/prompts/start.txt");

/// A stand-in terminal: what it was typed, the most bytes it takes of one write, and the most it
/// takes in all. A message pasted whole it draws into the input line of the prompt, when the test
/// runs the work that wrote it (`work`) and when the program draws at all.
#[derive(Clone)]
pub(super) struct Terminal {
    pub(super) typed: Arc<Mutex<Vec<u8>>>,
    pub(super) operations: Arc<Mutex<Vec<String>>>,
    pub(super) room: Arc<AtomicUsize>,
    pub(super) left: Arc<AtomicUsize>,
    pub(super) lost: Arc<std::sync::atomic::AtomicBool>,
    /// How many writes it takes before the supervisor refuses one.
    pub(super) takes: Arc<AtomicUsize>,
    /// The end of a paste is taken as any write is, so it may not be.
    pub(super) keeps_paste: Arc<std::sync::atomic::AtomicBool>,
    /// The pastes already drawn.
    drawn: Arc<AtomicUsize>,
    /// The program draws what is pasted into it.
    pub(super) echoes: Arc<std::sync::atomic::AtomicBool>,
    /// Output the supervisor holds that the engine has not read.
    pub(super) unread: Arc<Mutex<Vec<u8>>>,
}

impl Terminal {
    pub(super) fn link(rig: &mut Rig) -> Self {
        show_screen(rig, AT_PROMPT);
        let terminal = Self {
            typed: Arc::default(),
            operations: Arc::default(),
            room: Arc::new(AtomicUsize::new(7)),
            left: Arc::new(AtomicUsize::new(usize::MAX)),
            lost: Arc::default(),
            takes: Arc::new(AtomicUsize::new(usize::MAX)),
            keeps_paste: Arc::default(),
            drawn: Arc::default(),
            echoes: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            unread: Arc::default(),
        };
        rig.terminal = Some(terminal.clone());
        let held = terminal.clone();
        rig.core.link_supervisor(Box::new(Answering(move |request| {
            if let Request::Drain { from_seq, .. } = request {
                let bytes = std::mem::take(&mut *held.unread.lock().unwrap());
                let next_seq = from_seq + bytes.len() as u64;
                return Ok(Response::Output(Output {
                    from_seq,
                    next_seq,
                    end_seq: next_seq,
                    bytes: STANDARD.encode(bytes),
                    gap: None,
                    exited: false,
                }));
            }
            let Request::Input {
                bytes,
                operation_key,
                ..
            } = request
            else {
                return Ok(Response::Ok);
            };
            if held.lost.load(Ordering::SeqCst) {
                return Err(soyeht_ptyd::Error::InvalidResponse);
            }
            // The end of a paste is taken by a terminal that has room and a process again.
            let ends = operation_key.ends_with(".end") && !held.keeps_paste.load(Ordering::SeqCst);
            let one_less = |left: usize| left.checked_sub(1);
            if !ends
                && held
                    .takes
                    .fetch_update(Ordering::SeqCst, Ordering::SeqCst, one_less)
                    .is_err()
            {
                return Ok(Response::Error {
                    kind: soyeht_ptyd::wire_kind::PROCESS_EXITED.to_owned(),
                    message: "process has exited".to_owned(),
                });
            }
            let bytes = STANDARD.decode(bytes).unwrap();
            let (room, left) = if ends {
                (usize::MAX, usize::MAX)
            } else {
                (
                    held.room.load(Ordering::SeqCst),
                    held.left.load(Ordering::SeqCst),
                )
            };
            let taken = bytes.len().min(room).min(left);
            if !ends {
                held.left.fetch_sub(taken, Ordering::SeqCst);
            }
            held.typed
                .lock()
                .unwrap()
                .extend_from_slice(&bytes[..taken]);
            held.operations.lock().unwrap().push(operation_key);
            Ok(Response::Accepted { bytes: taken })
        })));
        terminal
    }

    pub(super) fn typed(&self) -> String {
        String::from_utf8(self.typed.lock().unwrap().clone()).unwrap()
    }

    /// Draws the newest message pasted since the last time, as the harness does.
    pub(super) fn draw(&self, rig: &mut Rig) {
        let typed = self.typed();
        let pastes = typed.matches("\u{1b}[201~").count();
        if pastes == self.drawn.swap(pastes, Ordering::SeqCst)
            || !self.echoes.load(Ordering::SeqCst)
        {
            return;
        }
        let message = typed.rsplit("\u{1b}[200~").next().unwrap();
        let message = message.split("\u{1b}[201~").next().unwrap();
        show_screen(rig, &with_line(message));
    }
}

/// Claude Code's screen with `message` in its input line: its first line, the others not drawn.
pub(super) fn with_line(message: &str) -> String {
    let line = message.lines().next().unwrap_or_default();
    assert_eq!(AT_PROMPT.matches("\n❯\n").count(), 1);
    AT_PROMPT.replace("\n❯\n", &format!("\n❯\u{a0}{line}\n"))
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

/// What `/clear` runs the start hook with: a new session, at its prompt.
pub(super) fn clears(rig: &mut Rig, hook: &str) {
    let session = "0b7e3f1a-9c4d-4e2b-8a51-6f0d2c9b7e34";
    let params = json!({"harness": CLAUDE, "sessionId": session, "source": "clear"});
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
pub(super) fn cursor(rig: &mut Rig) -> (String, String) {
    let page = rig.read(None).unwrap();
    let text = |name: &str| page[name].as_str().unwrap().to_owned();
    (text("epoch"), text("lastSeq"))
}

pub(super) fn say_params(rig: &Rig, at: &(String, String), text: &str, key: &str) -> Value {
    json!({"paneId": rig.pane, "epoch": at.0, "afterSeq": at.1, "text": text,
        "idempotencyKey": key})
}

pub(super) fn say_at(rig: &mut Rig, at: &(String, String), text: &str, key: &str) -> Result<Value> {
    let params = say_params(rig, at, text, key);
    let connection = rig.connection.clone();
    let request = json!({"jsonrpc":"2.0","id":2,"method":"pane.view.say","params":params});
    let outcome = rig.core.dispatch(&connection, request)?;
    finish(rig, outcome)
}

/// Runs what `outcome` still waits for, the terminal drawing what it is given, to its answer.
pub(super) fn finish(rig: &mut Rig, outcome: Outcome) -> Result<Value> {
    drive(rig, outcome, draw)
}

fn draw(rig: &mut Rig) {
    if let Some(terminal) = rig.terminal.clone() {
        terminal.draw(rig);
    }
}

/// What saying `text` after reading the view now is answered with.
pub(super) fn say(rig: &mut Rig, text: &str, key: &str) -> Result<Value> {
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

pub(super) fn input(rig: &mut Rig, bytes: &[u8], key: &str) {
    rig.call(
        "pane.input",
        json!({"paneId": rig.pane, "bytes": STANDARD.encode(bytes), "idempotencyKey": key}),
    )
    .unwrap();
}

pub(super) fn idle(rig: &mut Rig) -> bool {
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
/// test does in between happens while the engine is off the lock. The terminal has drawn what the
/// work gave it by then.
pub(super) fn work(rig: &mut Rig, offload: Offload) -> Box<dyn FnOnce(&mut Rig) -> Outcome> {
    let (_, work, _) = offload.into_parts();
    let apply = work();
    draw(rig);
    Box::new(move |rig| apply(&mut rig.core).unwrap())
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

/// The message of `params` as far as the write of its paste: the screen was looked at.
pub(super) fn begin_paste(rig: &mut Rig, params: Value) -> Offload {
    let asked = begin(rig, "pane.view.say", params);
    let look = work(rig, asked);
    entering(look(rig))
}

/// The message `text` begun and its paste made: what the caller does next happens before the
/// second check.
pub(super) fn pasting(
    rig: &mut Rig,
    at: &(String, String),
    text: &str,
) -> Box<dyn FnOnce(&mut Rig) -> Outcome> {
    let params = say_params(rig, at, text, "m-1");
    let offload = begin_paste(rig, params);
    work(rig, offload)
}

/// "yes" as [`pasting`], at the view as it is.
pub(super) fn pasting_yes(rig: &mut Rig) -> Box<dyn FnOnce(&mut Rig) -> Outcome> {
    let at = cursor(rig);
    pasting(rig, &at, "yes")
}

/// Runs `outcome` to its answer: "yes", typed whole.
pub(super) fn typed_yes(rig: &mut Rig, outcome: Outcome, terminal: &Terminal) {
    assert_eq!(finish(rig, outcome).unwrap()["complete"], true);
    assert_eq!(terminal.typed(), entered("yes"));
}

/// The message `text` with its paste in the terminal and its Enter still to be written.
pub(super) fn between_the_writes(rig: &mut Rig, at: &(String, String), text: &str) -> Offload {
    let pasted = pasting(rig, at, text);
    let look = entering(pasted(rig));
    let look = work(rig, look);
    entering(look(rig))
}
