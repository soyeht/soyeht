//! Typing stored terminal messages into a harness started by hand in a shell
//! (contract 29, H2 to H5 and H10). On Windows no shell is seen to keep a paste, so nothing is typed
//! there by itself.

use super::prompt::show_screen;
use super::say_mail::{Mail, drain, draw_newest, stored, typed_now, with_header};
use super::say_stand_in::{AT_PROMPT, WORKING, entered, input, pasted, with_line};
use super::*;
use crate::{
    terminal_foreground::{self, tests::program},
    terminal_inbox, terminal_status,
    test_panes::{Answering, Featured, read_of},
};
use soyeht_protocol::{AgentMessageDelivery, AgentMessageReason, ErrorKind};
use soyeht_ptyd::{
    wire::{FEATURE_FOREGROUND, FEATURE_GUARDED_INPUT, Foreground, Program, Request, Response},
    wire_kind,
};
use soyeht_store::terminal_messages::TerminalMessageState as State;
use std::sync::atomic::AtomicBool;

fn claude_program(pid: u32) -> Vec<Program> {
    vec![program(pid, "/nowhere/bin/claude", &["claude"])]
}

/// The message `id` as a harness the person started gets it. It has no message tools, so a line under
/// the header says how to answer, except to the one whose commands may speak for another pane.
fn as_typed(rig: &Rig, id: &str, text: &str) -> String {
    let message = terminal_inbox::typed_text(&rig.core, &stored(rig, id));
    let harness = &rig.core.panes[&rig.pane].stored.pane.terminal_harness;
    if cfg!(windows) || harness.as_ref().unwrap().id == "registry.codex-acp" {
        assert_eq!(message, with_header(id, text));
        return message;
    }
    let answer = message.strip_prefix(&with_header(id, "")).unwrap();
    let answer = answer.strip_suffix(text).unwrap();
    let command = format!(" message {id} '...')\n");
    assert!(
        answer.starts_with("(reply: ") && answer.ends_with(&command),
        "{answer}"
    );
    message
}

fn zsh_program(pid: u32) -> Vec<Program> {
    vec![program(pid, "/bin/zsh", &["-zsh"])]
}

/// Stand-in supervisor for a hand-started terminal pane: serves `Foreground`, `Drain`, and
/// `GuardedInput` (refusing when the expected process is not in front).
#[derive(Clone)]
struct GuardedTerminal {
    instance_id: String,
    programs: Arc<Mutex<Vec<Program>>>,
    printed: Arc<Mutex<Vec<u8>>>,
    typed: Arc<Mutex<Vec<u8>>>,
    guarded_pids: Arc<Mutex<Vec<u32>>>,
    /// The rows of each size the terminal was given.
    sizes: Arc<Mutex<Vec<u16>>>,
    drawn: Arc<AtomicUsize>,
    refuse_next_guard: Arc<AtomicBool>,
    /// While set, the answer to an Enter that was written does not come.
    holds_enter: Arc<AtomicBool>,
    /// If set, replaces `programs` right after the first paste completes.
    swap_after_paste: Arc<Mutex<Option<Vec<Program>>>>,
}

impl GuardedTerminal {
    fn link(rig: &mut Rig, features: &[&str], initial: Vec<Program>) -> Self {
        let instance_id = rig.core.panes[&rig.pane]
            .stored
            .instance_id
            .clone()
            .unwrap();
        let terminal = Self {
            instance_id: instance_id.clone(),
            programs: Arc::new(Mutex::new(initial)),
            printed: Arc::default(),
            typed: Arc::default(),
            guarded_pids: Arc::default(),
            sizes: Arc::default(),
            drawn: Arc::default(),
            refuse_next_guard: Arc::default(),
            holds_enter: Arc::default(),
            swap_after_paste: Arc::default(),
        };
        let held = terminal.clone();
        let port = Answering(move |request| match request {
            Request::Foreground { instance_ids } => {
                let programs = held.programs.lock().unwrap().clone();
                Ok(Response::Foregrounds(
                    instance_ids
                        .into_iter()
                        .filter(|id| *id == held.instance_id)
                        .map(|id| Foreground {
                            instance_id: id,
                            programs: programs.clone(),
                            truncated: false,
                        })
                        .collect(),
                ))
            }
            Request::Drain { from_seq, .. } => {
                let bytes = std::mem::take(&mut *held.printed.lock().unwrap());
                Ok(read_of(from_seq, &bytes))
            }
            Request::GuardedInput {
                bytes,
                expected_pid,
                ..
            } => {
                let refused = held.refuse_next_guard.swap(false, Ordering::SeqCst);
                let in_front = held
                    .programs
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|p| p.pid == expected_pid);
                if refused || !in_front {
                    return Err(soyeht_ptyd::Error::Remote {
                        kind: wire_kind::FOREGROUND_CHANGED.into(),
                        message: "foreground changed".into(),
                    });
                }
                let decoded = STANDARD.decode(bytes).unwrap();
                let count = decoded.len();
                held.typed.lock().unwrap().extend_from_slice(&decoded);
                held.guarded_pids.lock().unwrap().push(expected_pid);
                while decoded == b"\r" && held.holds_enter.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                if decoded.ends_with(b"\x1b[201~")
                    && let Some(next) = held.swap_after_paste.lock().unwrap().take()
                {
                    *held.programs.lock().unwrap() = next;
                }
                Ok(Response::Accepted { bytes: count })
            }
            Request::Input { .. } => Ok(Response::Accepted { bytes: 0 }),
            Request::Resize { rows, .. } => {
                held.sizes.lock().unwrap().push(rows);
                Ok(Response::Ok)
            }
            _ => Ok(Response::Ok),
        });
        let features = features.iter().map(|f| (*f).to_owned()).collect();
        rig.core
            .link_supervisor(Box::new(Featured(Box::new(port), features)));
        terminal
    }

    fn set_programs(&self, programs: Vec<Program>) {
        *self.programs.lock().unwrap() = programs;
    }

    fn typed(&self) -> String {
        String::from_utf8(self.typed.lock().unwrap().clone()).unwrap()
    }

    fn draw(&self, rig: &mut Rig) {
        draw_newest(rig, &self.typed(), &self.drawn);
    }
}

struct HandScene {
    rig: Rig,
    mail: Mail,
    terminal: GuardedTerminal,
}

impl HandScene {
    fn new(pid: u32, features: &[&str], shell: (&str, Option<(u32, u32)>)) -> Self {
        let mut rig = Rig::read_once();
        // Hand-started: remove the Soyeht-started harness session.
        rig.core.terminal_harnesses.remove(&rig.pane);
        let terminal = GuardedTerminal::link(&mut rig, features, claude_program(pid));
        let mail = Mail::new(&mut rig);
        terminal_foreground::set_shell_for_test(&mut rig.core, &rig.pane, shell.0, shell.1);
        show_screen(&mut rig, AT_PROMPT);
        Self {
            rig,
            mail,
            terminal,
        }
    }

    fn ready(pid: u32) -> Self {
        let mut scene = Self::new(
            pid,
            &[FEATURE_FOREGROUND, FEATURE_GUARDED_INPUT],
            ("/bin/zsh", Some((5, 9))),
        );
        scene.scan_front();
        scene.report("state=idle:app=claude-code");
        scene
    }

    /// A message that is being typed, and one behind it.
    fn with_two_sent() -> (Self, String, String) {
        let mut scene = Self::ready(40);
        let first = typed_now(&scene.send("one", "k-1"));
        let second = scene.send("two", "k-2");
        let second = second["messageId"].as_str().unwrap().to_owned();
        (scene, first, second)
    }

    fn scan_front(&mut self) {
        self.rig.core.foreground_mut().note_output(&self.rig.pane);
        self.rig
            .core
            .clients
            .values_mut()
            .for_each(|c| c.events = true);
        self.rig.advance(2_000);
        self.rig.core.advance_foreground().unwrap();
        self.drain();
    }

    fn report(&mut self, body: &str) {
        let seq = format!("\x1b]7501;{body}\x1b\\");
        self.terminal
            .printed
            .lock()
            .unwrap()
            .extend_from_slice(seq.as_bytes());
        self.rig.core.drain_terminal(&self.rig.pane).unwrap();
        self.drain();
    }

    fn send(&mut self, text: &str, key: &str) -> Value {
        self.try_send(text, key).unwrap()
    }

    fn try_send(&mut self, text: &str, key: &str) -> crate::errors::Result<Value> {
        self.mail.send(&mut self.rig, text, key)
    }

    fn drain(&mut self) {
        drain(&mut self.rig, |rig| self.terminal.draw(rig));
    }

    /// No input came for a while: the tick looks at the screen again.
    fn quiet_look(&mut self) {
        self.rig.advance(2_000);
        advance(&mut self.rig.core).unwrap();
        self.drain();
    }
}

#[cfg(not(windows))]
#[test]
fn hand_started_types_when_idle_and_empty_and_working_report_makes_unconfirmed() {
    let mut scene = HandScene::ready(40);
    let id = &typed_now(&scene.send("hello", "k-1"));

    scene.drain();
    assert!(
        scene
            .terminal
            .guarded_pids
            .lock()
            .unwrap()
            .iter()
            .all(|&p| p == 40)
    );
    assert_eq!(stored(&scene.rig, id).state, State::Typed);

    // A working report of pid 40 makes it `unconfirmed` (never `delivered`).
    scene.report("state=working:app=claude-code");
    assert_eq!(stored(&scene.rig, id).state, State::Unconfirmed);

    // A second message waits for a new idle/done report told after the first Enter.
    let second = scene.send("second", "k-2");
    assert_eq!(second["delivery"], "waiting");
    assert_eq!(second["reason"], "busy");
    let second_id = second["messageId"].as_str().unwrap();
    scene.drain();
    assert_eq!(stored(&scene.rig, second_id).state, State::Queued);

    show_screen(&mut scene.rig, AT_PROMPT);
    scene.rig.advance(2_000);
    scene.report("state=done:app=claude-code");
    scene.drain();
    let first = entered(&as_typed(&scene.rig, id, "hello"));
    let both = first + &entered(&as_typed(&scene.rig, second_id, "second"));
    assert_eq!(scene.terminal.typed(), both);
    assert_eq!(stored(&scene.rig, second_id).state, State::Typed);
}

/// A turn may be over before the engine knows that its Enter was written, or in one read.
#[cfg(not(windows))]
#[test]
fn a_turn_that_ends_at_once_took_its_message_and_the_next_one_goes_in() {
    let (mut scene, first, second) = HandScene::with_two_sent();
    let terminal = scene.terminal.clone();
    terminal.holds_enter.store(true, Ordering::SeqCst);
    drain(&mut scene.rig, |rig| {
        terminal.draw(rig);
        if terminal.typed().ends_with('\r') && terminal.holds_enter.load(Ordering::SeqCst) {
            let turn = [
                "state=working:app=claude-code",
                "state=idle:app=claude-code",
            ];
            let pane = rig.pane.clone();
            terminal_status::tests::tell(&mut rig.core, &pane, &turn);
            terminal.holds_enter.store(false, Ordering::SeqCst);
        }
    });
    assert_eq!(stored(&scene.rig, &first).state, State::Unconfirmed);

    show_screen(&mut scene.rig, AT_PROMPT);
    scene.quiet_look();
    assert_eq!(stored(&scene.rig, &second).state, State::Typed);
}

/// The person's Paste does not go in behind a message that still waits for its Enter.
#[cfg(not(windows))]
#[test]
fn paste_waits_for_the_message_that_is_being_typed() {
    let (mut scene, first, second) = HandScene::with_two_sent();
    let terminal = scene.terminal.clone();
    let refused = std::cell::Cell::new(false);
    drain(&mut scene.rig, |rig| {
        if terminal.typed() == pasted(&as_typed(rig, &first, "one")) && !refused.replace(true) {
            let params = json!({"paneId": rig.pane, "messageId": second, "idempotencyKey": "p-1"});
            let error = rig.call("pane.message.paste", params).unwrap_err();
            assert_eq!(crate::errors::kind(&error), ErrorKind::HarnessBusy);
        }
        terminal.draw(rig);
    });
    assert!(refused.get());
    let expected = as_typed(&scene.rig, &first, "one");
    assert_eq!(scene.terminal.typed(), entered(&expected));
    assert_eq!(stored(&scene.rig, &second).state, State::Queued);
}

#[cfg(not(windows))]
#[test]
fn hand_started_does_not_type_while_working_or_blocked() {
    let mut working = HandScene::ready(40);
    working.report("state=working:app=claude-code");
    let first = working.send("wait", "k-1");
    assert_eq!(first["delivery"], "waiting");
    assert_eq!(first["reason"], "busy");
    let id = first["messageId"].as_str().unwrap();
    working.drain();
    assert_eq!(working.terminal.typed(), "");
    assert_eq!(stored(&working.rig, id).state, State::Queued);

    // Blocked report holds the message with `question`; clearing it lets the message type.
    let mut blocked = HandScene::ready(40);
    blocked.report("state=blocked:kind=permission:id=perm:app=claude-code");
    let second = blocked.send("also wait", "k-2");
    assert_eq!(second["delivery"], "waiting");
    assert_eq!(second["reason"], "question");
    let id2 = second["messageId"].as_str().unwrap();
    blocked.drain();
    assert_eq!(blocked.terminal.typed(), "");
    assert_eq!(stored(&blocked.rig, id2).state, State::Queued);

    blocked.report("state=clear:id=perm");
    blocked.drain();
    assert_eq!(stored(&blocked.rig, id2).state, State::Typed);
}

#[test]
fn hand_started_does_not_type_when_another_program_is_in_front_at_read_or_guarded_write() {
    // Case A: another program is in front at the foreground read before paste.
    let mut scene = HandScene::ready(40);
    scene.terminal.set_programs(zsh_program(7));
    let first = scene.send("nope", "k-1");
    let id1 = first["messageId"].as_str().unwrap();
    scene.drain();
    assert_eq!(scene.terminal.typed(), "");
    assert_eq!(stored(&scene.rig, id1).state, State::Queued);

    // Case B: guarded write itself is refused with `foreground_changed`: reverts to `queued`.
    let mut scene = HandScene::ready(40);
    scene
        .terminal
        .refuse_next_guard
        .store(true, Ordering::SeqCst);
    let second = scene.send("refused", "k-2");
    let id2 = second["messageId"].as_str().unwrap();
    scene.drain();
    assert_eq!(scene.terminal.typed(), "");
    assert_eq!(stored(&scene.rig, id2).state, State::Queued);
}

#[cfg(not(windows))]
#[test]
fn hand_started_draft_holds_the_message_until_cleared_and_quiet() {
    let mut scene = HandScene::ready(40);
    input(&mut scene.rig, b"draft", "k-draft");
    show_screen(&mut scene.rig, &with_line("draft"));

    let answer = scene.send("behind draft", "k-1");
    assert_eq!(answer["delivery"], "waiting");
    assert_eq!(answer["reason"], "draft");
    let id = answer["messageId"].as_str().unwrap();

    scene.quiet_look();
    assert_eq!(stored(&scene.rig, id).state, State::Queued);
    assert_eq!(scene.terminal.typed(), "");

    // Person clears the draft; after 2 s quiet look sees empty prompt and types.
    input(&mut scene.rig, b"\x15", "k-clear");
    show_screen(&mut scene.rig, AT_PROMPT);
    scene.quiet_look();
    assert_eq!(stored(&scene.rig, id).state, State::Typed);
}

#[cfg(not(windows))]
#[test]
fn hand_started_withholds_enter_when_front_changes_after_paste() {
    let mut scene = HandScene::ready(40);
    *scene.terminal.swap_after_paste.lock().unwrap() = Some(zsh_program(7));

    let answer = scene.send("no enter", "k-1");
    let id = answer["messageId"].as_str().unwrap();
    let expected = as_typed(&scene.rig, id, "no enter");
    scene.drain();

    assert_eq!(scene.terminal.typed(), pasted(&expected));
    assert_eq!(stored(&scene.rig, id).state, State::NeedsYou);
}

#[cfg(not(windows))]
#[test]
fn hand_started_needs_you_without_working_report_then_unconfirmed_on_first_working_report() {
    let mut scene = HandScene::ready(40);
    let answer = scene.send("confirm me", "k-1");
    let id = answer["messageId"].as_str().unwrap();
    scene.drain();
    assert_eq!(stored(&scene.rig, id).state, State::Typed);

    // No working report within 8 s -> needs_you, never typed again.
    scene.rig.advance(8_000);
    advance(&mut scene.rig.core).unwrap();
    scene.drain();
    assert_eq!(stored(&scene.rig, id).state, State::NeedsYou);
    let typed_once = scene.terminal.typed();

    // First working report after that, with no input between -> unconfirmed.
    scene.report("state=working:app=claude-code");
    assert_eq!(stored(&scene.rig, id).state, State::Unconfirmed);
    assert_eq!(scene.terminal.typed(), typed_once);
}

#[cfg(not(windows))]
#[test]
fn hand_started_messages_wait_when_harness_leaves_and_type_to_its_next_run() {
    let mut scene = HandScene::ready(40);
    scene.report("state=working:app=claude-code");
    let answer = scene.send("for next run", "k-1");
    let id = answer["messageId"].as_str().unwrap();
    scene.drain();
    assert_eq!(stored(&scene.rig, id).state, State::Queued);

    // Another harness is not the one it was sent to.
    let other = program(8, "/nowhere/bin/codex", &["codex"]);
    scene.terminal.set_programs(vec![other]);
    scene.scan_front();
    let status = json!({"messageId": id});
    let status = scene
        .rig
        .call_as(&scene.mail.sender, "agent.message.status", status);
    assert_eq!(status.unwrap()["reason"], "not_running");

    // Harness leaves front: shell runs instead. Message stays queued (not closed).
    scene.terminal.set_programs(zsh_program(7));
    scene.scan_front();
    advance(&mut scene.rig.core).unwrap();
    assert_eq!(stored(&scene.rig, id).state, State::Queued);
    let pane = scene.rig.core.panes[&scene.rig.pane].stored.pane.clone();
    assert_eq!(
        terminal_inbox::arrival(&scene.rig.core, &pane, false),
        (
            AgentMessageDelivery::Waiting,
            Some(AgentMessageReason::NotRunning)
        )
    );

    // A later run of the same harness (pid 41) starts and reports idle -> message types to pid 41.
    // The report comes before the read that finds the run.
    scene.terminal.set_programs(claude_program(41));
    show_screen(&mut scene.rig, AT_PROMPT);
    scene.report("state=idle:app=claude-code");
    scene.scan_front();
    let expected = as_typed(&scene.rig, id, "for next run");
    assert_eq!(scene.terminal.typed(), entered(&expected));
    assert_eq!(*scene.terminal.guarded_pids.lock().unwrap(), vec![41, 41]);
    assert_eq!(stored(&scene.rig, id).state, State::Typed);

    // Closing the pane closes remaining open messages.
    let pane_id = scene.rig.pane.clone();
    forget_pane(&mut scene.rig.core, &pane_id);
    assert_eq!(stored(&scene.rig, id).state, State::Closed);
}

#[test]
fn hand_started_unverified_shell_or_missing_guard_keeps_message_held() {
    // Shell outside H10 (dash) -> held with `unverified`.
    let mut dash = HandScene::new(
        40,
        &[FEATURE_FOREGROUND, FEATURE_GUARDED_INPUT],
        ("/bin/dash", None),
    );
    dash.scan_front();
    dash.report("state=idle:app=claude-code");
    let answer = dash.send("held by dash", "k-1");
    assert_eq!(answer["delivery"], "held");
    assert_eq!(answer["reason"], "unverified");
    dash.drain();
    assert_eq!(dash.terminal.typed(), "");

    // Older bash 3.2 -> held with `unverified`.
    let mut bash32 = HandScene::new(
        40,
        &[FEATURE_FOREGROUND, FEATURE_GUARDED_INPUT],
        ("/bin/bash", Some((3, 2))),
    );
    bash32.scan_front();
    bash32.report("state=idle:app=claude-code");
    let answer = bash32.send("held by bash 3.2", "k-2");
    assert_eq!(answer["delivery"], "held");
    assert_eq!(answer["reason"], "unverified");
    bash32.drain();
    assert_eq!(bash32.terminal.typed(), "");

    // Supervisor without guarded write -> held with `by_hand`.
    let mut unguarded = HandScene::new(40, &[FEATURE_FOREGROUND], ("/bin/zsh", Some((5, 9))));
    unguarded.scan_front();
    unguarded.report("state=idle:app=claude-code");
    let answer = unguarded.send("no guard", "k-3");
    assert_eq!(answer["delivery"], "held");
    assert_eq!(answer["reason"], "by_hand");
    unguarded.drain();
    assert_eq!(unguarded.terminal.typed(), "");
}

/// After a restart no version is known, and nobody may list the panes while the message waits.
#[cfg(unix)]
#[test]
fn the_shell_is_asked_its_version_while_a_message_waits() {
    use std::os::unix::fs::PermissionsExt;
    let mut scene = HandScene::ready(40);
    let folder = std::env::temp_dir().join(format!("sn-shell-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    let shell = folder.join("zsh");
    std::fs::write(&shell, "#!/bin/sh\necho 'zsh 5.9 (test)'\n").unwrap();
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
    let instance = scene.terminal.instance_id.clone();
    let pane = scene.rig.pane.clone();
    terminal_foreground::note_shell(&mut scene.rig.core, &pane, &instance, shell.to_str());

    let answer = scene.send("after a restart", "k-1");
    assert_eq!(answer["reason"], "unverified");
    let id = answer["messageId"].as_str().unwrap();
    scene.drain();
    assert_eq!(scene.terminal.typed(), "");
    // What the terminals run was read a moment ago, and the shell still has to be asked.
    let asked = scene
        .rig
        .core
        .after_foreground(|_| panic!("answered with no read"));
    assert!(matches!(asked, Ok(Outcome::Offload(_))));

    scene.scan_front();
    let expected = as_typed(&scene.rig, id, "after a restart");
    assert_eq!(scene.terminal.typed(), entered(&expected));
    std::fs::remove_dir_all(folder).unwrap();
}

/// The report of a question refuses Paste only with a dialog on the screen, and the first turn
/// after the paste ends the message.
#[cfg(not(windows))]
#[test]
fn paste_into_a_hand_started_harness_asks_the_screen_and_ends_at_the_next_turn() {
    let mut scene = HandScene::ready(40);
    scene.report("state=blocked:kind=permission:id=perm:app=claude-code");
    let sent = scene.send("by the person", "k-1");
    assert_eq!(sent["reason"], "question");
    let id = sent["messageId"].as_str().unwrap().to_owned();
    let pane = scene.rig.pane.clone();
    let paste = |rig: &mut Rig, key: &str| {
        let params = json!({"paneId": pane, "messageId": id, "idempotencyKey": key});
        rig.call("pane.message.paste", params)
    };
    show_screen(
        &mut scene.rig,
        "Run it?\n\u{276f} 1. Yes\n  2. No\n\nEsc to cancel\n",
    );
    let refused = paste(&mut scene.rig, "p-1").unwrap_err();
    assert_eq!(crate::errors::kind(&refused), ErrorKind::HarnessBusy);
    assert_eq!(scene.terminal.typed(), "");

    show_screen(&mut scene.rig, AT_PROMPT);
    paste(&mut scene.rig, "p-2").unwrap();
    let expected = as_typed(&scene.rig, &id, "by the person");
    assert_eq!(scene.terminal.typed(), pasted(&expected));
    assert_eq!(stored(&scene.rig, &id).state, State::Pasted);
    scene.drain();
    scene.report("state=clear:id=perm");
    scene.report("state=working:app=claude-code");
    assert_eq!(stored(&scene.rig, &id).state, State::Unconfirmed);

    // One pasted in the middle of a turn is still in the input line when that turn goes on.
    let sent = scene.send("into a turn", "k-2");
    let id = sent["messageId"].as_str().unwrap().to_owned();
    let params = json!({"paneId": scene.rig.pane, "messageId": id, "idempotencyKey": "p-3"});
    scene.rig.call("pane.message.paste", params).unwrap();
    scene.drain();
    scene.report("state=working:app=claude-code");
    assert_eq!(stored(&scene.rig, &id).state, State::Pasted);
    // That turn ends and the next one begins in one read.
    let turns = [
        "state=idle:app=claude-code",
        "state=working:app=claude-code",
    ];
    terminal_status::tests::tell(&mut scene.rig.core, &scene.rig.pane, &turns);
    assert_eq!(stored(&scene.rig, &id).state, State::Unconfirmed);
}

/// On Windows a harness whose hooks are one command line gets none: what it reports of itself says
/// when it waits, and no shell is behind it.
#[cfg(windows)]
#[test]
fn a_harness_soyeht_started_with_no_hooks_is_typed_into_by_its_reports() {
    let codex = "registry.codex-acp";
    let mut scene = HandScene::new(
        40,
        &[FEATURE_FOREGROUND, FEATURE_GUARDED_INPUT],
        ("cmd.exe", None),
    );
    let running = &mut scene.rig.core.panes.get_mut(&scene.rig.pane).unwrap();
    let harness = running.stored.pane.terminal_harness.as_mut().unwrap();
    harness.id = codex.into();
    let (key, generation) = (
        running.stored.instance_key.clone(),
        running.stored.pane.generation,
    );
    let mut session = TerminalHarnessSession::for_test(&key, generation, SESSION);
    session.harness = soyeht_pane_state::HarnessIdentity::known(codex, None).unwrap();
    let pane = scene.rig.pane.clone();
    scene.rig.core.terminal_harnesses.insert(pane, session);
    let front = program(40, r"C:\nowhere\codex.exe", &["codex"]);
    scene.terminal.set_programs(vec![front]);
    let prompt =
        include_str!("../../../../soyeht-transcript/tests/fixtures/codex/prompts/start.txt");
    show_screen(&mut scene.rig, prompt);
    scene.scan_front();

    // What one write does not hold is refused at once, and never waits for ever.
    let long = "x".repeat(terminal_inbox::HAND_STARTED_PASTE_BYTES);
    scene.try_send(&long, "long").unwrap_err();

    // Nothing is known of it until its first report.
    let held = scene.send("too early", "k-1");
    assert_eq!(held["delivery"], "held");
    scene.report("state=working:app=codex");
    assert_eq!(scene.terminal.typed(), "");

    let seq = b"\x1b]7501;state=idle:app=codex\x1b\\";
    scene.terminal.printed.lock().unwrap().extend(seq);
    let pane = scene.rig.pane.clone();
    scene.rig.core.drain_terminal(&pane).unwrap();
    let message = as_typed(&scene.rig, held["messageId"].as_str().unwrap(), "too early");
    let shown = message.replace('\n', "\n  ");
    let with_message = prompt.replace("Ask Codex to do anything", &shown);
    let terminal = scene.terminal.clone();
    let drawn = std::cell::Cell::new(false);
    drain(&mut scene.rig, |rig| {
        if terminal.typed() == pasted(&message) && !drawn.replace(true) {
            show_screen(rig, &with_message);
        }
    });
    assert_eq!(terminal.typed(), entered(&message));
}

/// Its input line is older than what a look replays, so it is asked for its whole screen, once.
#[cfg(not(windows))]
#[test]
fn a_program_that_draws_only_what_changed_is_asked_for_its_screen() {
    let id = "registry.opencode";
    let mut scene = HandScene::new(
        40,
        &[FEATURE_FOREGROUND, FEATURE_GUARDED_INPUT],
        ("/bin/zsh", Some((5, 9))),
    );
    let running = &mut scene.rig.core.panes.get_mut(&scene.rig.pane).unwrap();
    running.stored.pane.terminal_harness.as_mut().unwrap().id = id.into();
    let rows = running.stored.pane.rows as u16;
    let front = program(40, "/nowhere/bin/opencode", &["opencode"]);
    scene.terminal.set_programs(vec![front]);
    let screen = |line: &str| {
        // A line wider than the box goes on in the next row of it.
        let rows = line.split('\n').flat_map(|line| {
            let line: Vec<char> = line.chars().collect();
            let rows = line.chunks(60).map(String::from_iter);
            rows.collect::<Vec<String>>()
        });
        let line = rows.collect::<Vec<_>>().join("\n┃  ");
        let close = "▀".repeat(60);
        format!("┃\n┃  {line}\n┃\n┃  Build · a-model\n╹{close}\u{1b}[2;4H")
    };
    show_screen(&mut scene.rig, &screen(""));
    let spinner = "\u{1b}[20;1H⠋".repeat(40_000);
    show_screen(&mut scene.rig, &spinner);
    scene.scan_front();
    scene.report("state=idle:app=opencode");
    let id = typed_now(&scene.send("hello", "k-1"));
    let message = as_typed(&scene.rig, &id, "hello");
    let (terminal, drawn) = (scene.terminal.clone(), std::cell::Cell::new(0));
    for _ in 0..4 {
        scene.rig.advance(2_000);
        advance(&mut scene.rig.core).unwrap();
        drain(&mut scene.rig, |rig| {
            let (asked, typed) = (terminal.sizes.lock().unwrap().clone(), terminal.typed());
            if drawn.get() == 0 && asked.ends_with(&[rows - 1, rows]) {
                drawn.set(1);
                show_screen(rig, &screen(""));
            } else if drawn.get() == 1 && typed == pasted(&message) {
                drawn.set(2);
                show_screen(rig, &screen(&message));
            }
        });
    }
    assert_eq!(*terminal.sizes.lock().unwrap(), [rows - 1, rows]);
    assert_eq!(terminal.typed(), entered(&message));
}

/// What does not go to the terminal in one write could leave its end to the shell (H9).
#[test]
fn a_message_longer_than_one_write_to_a_hand_started_harness_is_refused() {
    let mut scene = HandScene::ready(77);
    let id = scene
        .try_send("x", "around")
        .map(|sent| sent["messageId"].as_str().unwrap().to_owned());
    let around = as_typed(&scene.rig, &id.unwrap(), "x").len() - 1;
    let most = terminal_inbox::HAND_STARTED_PASTE_BYTES - around - 12;
    let refused = scene.try_send(&"x".repeat(most + 1), "long").unwrap_err();
    assert!(refused.to_string().contains(&most.to_string()), "{refused}");
    scene.try_send(&"x".repeat(most), "fits").unwrap();
}

#[cfg(not(windows))]
#[test]
fn working_screen_does_not_fabricate_draft_and_quiet_look_delivers() {
    let mut scene = HandScene::ready(40);
    show_screen(&mut scene.rig, WORKING);
    let id = typed_now(&scene.send("wait", "k-1"));
    scene.drain();
    assert_eq!(stored(&scene.rig, &id).state, State::Queued);
    let (core, pane) = (&scene.rig.core, &scene.rig.pane);
    assert!(!terminal_status::input_since_report(core, pane));
    let arg = json!({"messageId": id});
    let call = scene
        .rig
        .call_as(&scene.mail.sender, "agent.message.status", arg);
    assert_ne!(call.unwrap()["reason"], "draft");
    show_screen(&mut scene.rig, AT_PROMPT);
    scene.quiet_look();
    assert_eq!(stored(&scene.rig, &id).state, State::Typed);
}

#[cfg(not(windows))]
#[test]
fn working_report_confirms_pasted_during_pre_paste_look_of_next() {
    let mut scene = HandScene::ready(40);
    scene.report("state=working:app=claude-code");
    let id = |v: Value| v["messageId"].as_str().unwrap().to_owned();
    let (m1, m2) = (id(scene.send("one", "k-1")), id(scene.send("two", "k-2")));
    let paste = json!({"paneId": scene.rig.pane, "messageId": m1, "idempotencyKey": "p-1"});
    scene.rig.call("pane.message.paste", paste).unwrap();
    scene.drain();
    scene.rig.advance(2_000);
    let before = scene.rig.looks.entered.load(Ordering::SeqCst);
    let pane = scene.rig.pane.clone();
    terminal_status::tests::tell(&mut scene.rig.core, &pane, &["state=idle:app=claude-code"]);
    for _ in 0..500 {
        scene.rig.core.apply_background();
        if scene.rig.looks.entered.load(Ordering::SeqCst) > before {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(scene.rig.looks.entered.load(Ordering::SeqCst) > before);
    let work = ["state=working:app=claude-code"];
    terminal_status::tests::tell(&mut scene.rig.core, &pane, &work);
    scene.drain();
    assert_eq!(stored(&scene.rig, &m1).state, State::Unconfirmed);
    assert_eq!(stored(&scene.rig, &m2).state, State::Queued);
}
