//! `pane.view.say`: typed whole and once, and only while what the engine was told says the harness
//! waits at its prompt, checked before the paste and again before the Enter.

use super::prompt::{ask_about, id_of, kind_of, last_item, show_screen};
use super::say_stand_in::*;
use super::*;
use soyeht_protocol::ErrorKind;
use std::sync::{Mutex, atomic::Ordering, mpsc};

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
    turn_ends(&mut rig, &hook);
    assert!(idle(&mut rig));
    // A prompt sent at the computer, a tool that ran, a key of the person: a draft, an arrow
    // that moves in a menu, a click.
    hook_says(&mut rig, &hook, json!({}));
    refused(&mut rig, "prompt-sent");
    turn_ends(&mut rig, &hook);
    hook_says(&mut rig, &hook, json!({"tool": "Bash", "summary": "ls"}));
    refused(&mut rig, "tool-ran");
    for (bytes, key) in [
        (&b"draft"[..], "draft"),
        (b"\x1b[B", "arrow"),
        (b"\x1b[<0;4;2M", "click"),
    ] {
        turn_ends(&mut rig, &hook);
        input(&mut rig, bytes, key);
        refused(&mut rig, key);
    }
    // A turn that goes on after its end, at its first tool.
    turn_ends(&mut rig, &hook);
    hook_says(&mut rig, &hook, json!({"event": "working"}));
    refused(&mut rig, "tool-starts");
    // What the terminal says by itself, a pointer that only moves and its wheel change nothing.
    turn_ends(&mut rig, &hook);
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
    // The dialog is off the screen.
    show_screen(&mut rig, AT_PROMPT);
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
    let tool_starts: Event = |rig, hook| hook_says(rig, hook, json!({"event": "working"}));
    let turn_of_its_own: Event = |rig, hook| {
        hook_says(rig, hook, json!({}));
        turn_ends(rig, hook);
    };
    for (event, refused) in [
        (asks, "stale_reference"),
        (prompt_sent, "harness_busy"),
        (tool_starts, "harness_busy"),
        (turn_of_its_own, "harness_busy"),
    ] {
        for moment in [
            "before the paste",
            "after the paste",
            "during the second look",
        ] {
            let (mut rig, hook, terminal) = started();
            let at = cursor(&mut rig);
            let params = say_params(&rig, &at, "yes", "m-1");
            let offload = begin_paste(&mut rig, params);
            if moment == "before the paste" {
                event(&mut rig, &hook);
            }
            let mut apply = work(&mut rig, offload);
            if moment == "after the paste" {
                event(&mut rig, &hook);
            }
            if moment == "during the second look" {
                let look = entering(apply(&mut rig));
                let look = work(&mut rig, look);
                event(&mut rig, &hook);
                apply = Box::new(look);
            }
            let outcome = apply(&mut rig);
            let result = finish(&mut rig, outcome).unwrap();
            assert_eq!(
                result,
                json!({"acceptedBytes": pasted("yes").len(), "complete": false,
                    "refused": refused}),
                "{moment}"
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
    let apply = pasting_yes(&mut rig);
    // Its bytes wait behind the message's turn.
    let key = json!({"paneId": rig.pane, "bytes": STANDARD.encode(b"\x1b[B"),
        "idempotencyKey": "arrow"});
    let arrow = begin(&mut rig, "pane.input", key);
    let result = answered(apply(&mut rig));
    assert_eq!(result["refused"], "harness_busy", "{result}");
    let apply = work(&mut rig, arrow);
    apply(&mut rig);
    assert_eq!(terminal.typed(), pasted("yes") + "\u{1b}[B");

    // With nothing in between, the Enter follows the paste.
    let (mut rig, _, terminal) = started();
    let at = cursor(&mut rig);
    let enter = between_the_writes(&mut rig, &at, "yes");
    assert_eq!(terminal.typed(), pasted("yes"));
    let apply = work(&mut rig, enter);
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
    // The end of a turn says both: how a restarted engine learns it again.
    turn_ends(&mut rig, &hook);
    assert_eq!(gates(&mut rig), (true, true, true));
    say(&mut rig, "1", "m-3").unwrap();
    clears(&mut rig, &hook);
    assert_eq!(gates(&mut rig), (true, true, true));

    // A harness with no dialog the engine knows, or with one not every release of it tells.
    let pane = rig.pane.clone();
    for harness in ["registry.cursor", "registry.gemini"] {
        let session = rig.core.terminal_harnesses.get_mut(&pane).unwrap();
        session.harness = soyeht_pane_state::HarnessIdentity::known(harness, None).unwrap();
        let bind = json!({"harness": harness, "sessionId": SESSION});
        rig.call_as(&hook, "pane.view.bind", bind).unwrap();
        assert!(!gates(&mut rig).0, "{harness}");
        assert_eq!(
            kind_of(say(&mut rig, "1", harness)),
            ErrorKind::TerminalOnly
        );
    }

    // A harness a person started may have been wired to tell its session and no dialog.
    rig.core.terminal_harnesses.remove(&pane);
    starts(&mut rig, &hook, Some("startup"));
    assert!(!gates(&mut rig).0);
    assert_eq!(kind_of(say(&mut rig, "1", "m-5")), ErrorKind::TerminalOnly);
    assert_eq!(terminal.typed(), entered("1"));
}

#[test]
fn becoming_started_while_busy_tells_the_clients() {
    let mut rig = Rig::read_once();
    let _terminal = Terminal::link(&mut rig);
    let hook = rig.pane_connection();
    assert_eq!(rig.read(None).unwrap()["started"], false);
    rig.changes();

    hook_says(&mut rig, &hook, json!({"event": "working"}));
    assert_eq!(rig.changes().len(), 1);
    let page = rig.read(None).unwrap();
    assert_eq!(
        (&page["started"], &page["idle"]),
        (&json!(true), &json!(false))
    );

    // Another busy hook when already started emits no extra change.
    hook_says(&mut rig, &hook, json!({"event": "working"}));
    assert!(rig.changes().is_empty());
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
fn a_tool_that_starts_ends_no_question() {
    let (mut rig, hook, _) = started();
    ask_about(&mut rig, &hook, "Bash");
    let asked = last_item(&mut rig);
    hook_says(&mut rig, &hook, json!({"event": "working"}));
    assert_eq!(last_item(&mut rig), asked);
    assert_eq!(
        kind_of(say(&mut rig, "yes", "m-1")),
        ErrorKind::StaleReference
    );
}

#[test]
fn a_terminal_with_no_room_for_the_enter_gets_it_once_and_never_later() {
    let (mut rig, _, terminal) = started();
    let at = cursor(&mut rig);
    let enter = between_the_writes(&mut rig, &at, "yes");
    // The terminal fills while the message is between its two writes.
    terminal.left.store(0, Ordering::SeqCst);
    let apply = work(&mut rig, enter);
    assert_eq!(
        answered(apply(&mut rig)),
        json!({"acceptedBytes": pasted("yes").len(), "complete": false})
    );
    assert_eq!(terminal.typed(), pasted("yes"));
    let operations = terminal.operations.lock().unwrap().clone();
    let entered = operations.iter().filter(|key| key.contains(".enter"));
    assert_eq!(entered.count(), 1, "{operations:?}");
    assert!(operations.last().unwrap().ends_with(".enter"));
}

#[test]
fn a_failure_that_wrote_nothing_leaves_the_prompt_as_it_was() {
    // The supervisor refuses the paste.
    let (mut rig, _, terminal) = started();
    terminal.takes.store(0, Ordering::SeqCst);
    say(&mut rig, "hi", "m-1").unwrap_err();
    assert!(idle(&mut rig));
    terminal.takes.store(usize::MAX, Ordering::SeqCst);
    say(&mut rig, "hi", "m-2").unwrap();
    assert_eq!(terminal.typed(), entered("hi"));

    // The work is late before it took the input, and then writes nothing.
    let (mut rig, _, terminal) = started();
    let at = cursor(&mut rig);
    let params = say_params(&rig, &at, "hi", "m-1");
    let (_, work, expire) = begin_paste(&mut rig, params).into_parts();
    assert!(expire(&mut rig.core).is_err());
    assert!(idle(&mut rig));
    let _ = work();
    assert_eq!(terminal.typed(), "");

    // The answer to the paste is lost: nobody knows what was typed.
    let (mut rig, _, terminal) = started();
    terminal.lost.store(true, Ordering::SeqCst);
    say(&mut rig, "hi", "m-1").unwrap_err();
    Terminal::link(&mut rig);
    assert!(!idle(&mut rig));

    // It takes a part of the paste and then refuses.
    let (mut rig, _, terminal) = started();
    terminal.room.store(5, Ordering::SeqCst);
    terminal.takes.store(1, Ordering::SeqCst);
    say(&mut rig, "hi", "m-1").unwrap_err();
    assert!(!idle(&mut rig));

    // Something came meanwhile: the failure restores nothing.
    let (mut rig, hook, terminal) = started();
    terminal.takes.store(0, Ordering::SeqCst);
    let at = cursor(&mut rig);
    let params = say_params(&rig, &at, "hi", "m-1");
    let apply = begin_paste(&mut rig, params);
    hook_says(&mut rig, &hook, json!({"event": "working"}));
    apply.run_inline(&mut rig.core).map(drop).unwrap_err();
    assert!(!idle(&mut rig));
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
    // The marker that was cut is finished and the paste it opens is ended.
    assert_eq!(terminal.typed(), pasted(""));
    turn_ends(&mut rig, &hook);
    say(&mut rig, "hi", "m-4").unwrap();
}

#[test]
fn a_paste_cut_anywhere_gets_what_its_markers_still_miss_and_nothing_else() {
    let whole = pasted("hi");
    let end = whole.len() - "\u{1b}[201~".len();
    for (taken, typed) in [
        (0, String::new()),
        (3, pasted("")),
        (6, pasted("")),
        (7, whole[..7].to_owned() + "\u{1b}[201~"),
        (end, whole.clone()),
        (end + 2, whole.clone()),
    ] {
        let (mut rig, _, terminal) = started();
        terminal.room.store(taken, Ordering::SeqCst);
        terminal.takes.store(1, Ordering::SeqCst);
        say(&mut rig, "hi", "m-1").unwrap_err();
        assert_eq!(terminal.typed(), typed, "{taken}");
    }
}

/// Hooks whose pause after the paste lasts until the test ends it.
struct HeldAfterPaste(Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>);

impl crate::hooks::Hooks for HeldAfterPaste {
    fn view_say_after_paste(&self) -> Box<dyn FnOnce() + Send> {
        let held = self.0.lock().unwrap().take();
        Box::new(move || {
            if let Some((reached, release)) = held {
                reached.send(()).unwrap();
                release.recv().unwrap();
            }
        })
    }
}

#[test]
fn a_step_late_after_it_took_the_input_leaves_the_prompt_unknown() {
    let (mut rig, _, terminal) = started();
    let at = cursor(&mut rig);
    let params = say_params(&rig, &at, "hi", "m-1");
    let (reached, there) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let held = HeldAfterPaste(Mutex::new(Some((reached, released))));
    // The pauses of the write are taken as the screen's look is applied.
    let asked = begin(&mut rig, "pane.view.say", params);
    let look = self::work(&mut rig, asked);
    let kept = std::mem::replace(&mut rig.core.hooks, Arc::new(held));
    let (_, work, expire) = entering(look(&mut rig)).into_parts();
    rig.core.hooks = kept;
    let work = std::thread::spawn(work);
    there.recv().unwrap();
    assert!(expire(&mut rig.core).is_err());
    assert!(!idle(&mut rig));
    release.send(()).unwrap();
    drop(work.join().unwrap());
    assert_eq!(terminal.typed(), pasted("hi"));
    // The terminal has it now, and its screen shows it in the input line.
    assert_eq!(kind_of(say(&mut rig, "hi", "m-2")), ErrorKind::InputLeft);
}

#[test]
fn a_message_whose_outcome_is_unknown_is_never_typed_again_however_late() {
    let (mut rig, _, terminal) = started();
    // The Enter is lost: the paste arrived, and nobody knows whether the Enter did.
    let at = cursor(&mut rig);
    let enter = between_the_writes(&mut rig, &at, "hi");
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

#[test]
fn a_paste_the_terminal_does_not_let_the_engine_close_is_logged() {
    let directory = soyeht_platform::testing::scratch_dir("next-say-log");
    let file = directory.join("engine.log");
    soyeht_platform::log::to_file(&file).unwrap();
    let (mut rig, _, terminal) = started();
    terminal.keeps_paste.store(true, Ordering::SeqCst);
    terminal.takes.store(1, Ordering::SeqCst);
    say(&mut rig, "a message", "m-1").unwrap_err();
    let logged = std::fs::read_to_string(&file).unwrap();
    let left_open = logged.matches("engine.view_say_paste_left_open").count();
    assert_eq!(left_open, 1, "{logged}");
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_start_told_again_does_not_give_the_prompt_back_during_a_turn() {
    let (mut rig, hook, _) = started();
    // A prompt is sent, and the second try of the start's bind lands after it.
    hook_says(&mut rig, &hook, json!({}));
    starts(&mut rig, &hook, Some("startup"));
    assert!(!idle(&mut rig));
    clears(&mut rig, &hook);
    assert!(idle(&mut rig));
}

#[test]
fn a_second_try_of_a_start_says_nothing_however_late_it_lands() {
    let (mut rig, hook, _) = started();
    let start = |rig: &mut Rig, session: &str, attempt: &str| {
        let params = json!({"harness": CLAUDE, "sessionId": session, "source": "startup",
            "attemptId": attempt});
        rig.call_as(&hook, "pane.view.bind", params).unwrap();
    };
    let other = "0b7e3f1a-9c4d-4e2b-8a51-6f0d2c9b7e34";
    start(&mut rig, SESSION, "first");
    start(&mut rig, other, "second");
    hook_says(&mut rig, &hook, json!({}));
    let epoch = cursor(&mut rig).0;
    // The first start again, of a session the pane has left: the same view, the same turn.
    start(&mut rig, SESSION, "first");
    assert!(!idle(&mut rig));
    assert_eq!(cursor(&mut rig).0, epoch);
    // Another run of the hook is another start, at the prompt.
    start(&mut rig, other, "third");
    assert!(idle(&mut rig));
}

#[test]
fn a_first_try_that_was_lost_leaves_the_second_to_be_taken_and_a_restart_forgets_both() {
    let mut rig = Rig::read_once();
    let _terminal = Terminal::link(&mut rig);
    let hook = rig.pane_connection();
    let told = json!({"harness": CLAUDE, "sessionId": SESSION, "source": "startup",
        "attemptId": "run"});
    // Only the second try of the run arrives.
    rig.call_as(&hook, "pane.view.bind", told.clone()).unwrap();
    assert!(idle(&mut rig));
    hook_says(&mut rig, &hook, json!({}));
    rig.call_as(&hook, "pane.view.bind", told.clone()).unwrap();
    assert!(!idle(&mut rig));
    // What the engine was told is in its memory: after a restart the run is a new start.
    *rig.core.rendered_views_mut() = Default::default();
    rig.call_as(&hook, "pane.view.bind", told).unwrap();
    assert!(idle(&mut rig));
}
