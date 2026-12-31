//! After the engine restarts, nothing it was told is left: the screen of a harness it had started
//! says when that harness waits at its prompt (contract 28, section 5).

use super::prompt::{kind_of, show_screen};
use super::say_stand_in::{
    AT_PROMPT, Terminal, hook_says, input, say, started, turn_ends, with_line,
};
use super::*;
use crate::{offload::Background, rendered_view::found_running};
use soyeht_protocol::{ErrorKind, PaneState};

const DIALOG: &str =
    include_str!("../../../../soyeht-transcript/tests/fixtures/claude/screens/command.txt");
const WORKING: &str =
    include_str!("../../../../soyeht-transcript/tests/fixtures/claude/prompts/working.txt");

/// What the engine holds of the pane's view after it starts again, its process still running: the
/// watch of its new link is up and nothing is read yet.
fn restart(rig: &mut Rig) {
    *rig.core.rendered_views_mut() = Default::default();
    rig.core.watch = Default::default();
    rig.core.watch.pretend_active();
    found_running(&mut rig.core, &rig.pane);
}

/// A tick of the engine: what the supervisor announced is read, then the screens are looked at.
fn tick(rig: &mut Rig) {
    rig.core.drain_panes().unwrap();
    advance(&mut rig.core).unwrap();
}

/// A tick that sees the screen, and one after it stood long enough to be looked at.
fn quiet(rig: &mut Rig) {
    for _ in 0..2 {
        tick(rig);
        rig.advance(look::LOOK_AFTER_MS);
    }
    tick(rig);
}

fn gates(rig: &mut Rig) -> (bool, bool) {
    let page = rig.read(None).unwrap();
    (page["started"] == true, page["idle"] == true)
}

#[test]
fn a_harness_at_its_prompt_takes_the_first_message_after_a_restart() {
    let (mut rig, _, terminal) = started();
    restart(&mut rig);
    assert_eq!(gates(&mut rig), (false, false));
    quiet(&mut rig);
    assert_eq!(gates(&mut rig), (true, true));
    assert_eq!(say(&mut rig, "yes", "m-1").unwrap()["complete"], true);
    assert_eq!(terminal.typed(), "\u{1b}[200~yes\u{1b}[201~\r");
}

#[test]
fn a_dialog_a_draft_or_a_turn_on_the_screen_after_a_restart_is_not_typed_into() {
    for (name, screen) in [
        ("a dialog", DIALOG.to_owned()),
        ("a turn", WORKING.to_owned()),
        ("a message left in the line", with_line("yes")),
        ("nothing", String::new()),
    ] {
        let (mut rig, _, terminal) = started();
        show_screen(&mut rig, &screen);
        restart(&mut rig);
        rig.read(None).unwrap();
        quiet(&mut rig);
        assert_eq!(gates(&mut rig), (false, false), "{name}");
        let refused = say(&mut rig, "next", "m-1");
        assert_eq!(kind_of(refused), ErrorKind::TerminalOnly, "{name}");
        assert_eq!(terminal.typed(), "", "{name}");
        // Once the screen is the prompt at rest, it is read again.
        show_screen(&mut rig, AT_PROMPT);
        quiet(&mut rig);
        assert_eq!(gates(&mut rig), (true, true), "{name}");
    }
}

#[test]
fn a_turn_that_ends_after_a_restart_is_told_by_its_hook() {
    let (mut rig, hook, terminal) = started();
    show_screen(&mut rig, WORKING);
    restart(&mut rig);
    rig.read(None).unwrap();
    quiet(&mut rig);
    let refused = say(&mut rig, "next", "m-1");
    assert_eq!(kind_of(refused), ErrorKind::TerminalOnly);
    show_screen(&mut rig, AT_PROMPT);
    turn_ends(&mut rig, &hook);
    assert_eq!(gates(&mut rig), (true, true));
    say(&mut rig, "next", "m-2").unwrap();
    assert!(terminal.typed().ends_with('\r'));
}

#[test]
fn only_a_harness_found_running_whose_view_is_read_and_whose_screen_stands_is_looked_at() {
    // A pane made since the engine started is told of by its hooks.
    let (mut rig, _, _) = started();
    *rig.core.rendered_views_mut() = Default::default();
    rig.read(None).unwrap();
    quiet(&mut rig);
    assert_eq!(gates(&mut rig), (false, false));

    // Nobody reads the view: nothing is looked at, and no tick is asked for it.
    let (mut rig, _, _) = started();
    restart(&mut rig);
    quiet(&mut rig);
    let mut next = crate::tick_due::Next::default();
    crate::rendered_view::dues(&rig.core, &mut next, rig.core.now_ms());
    assert_eq!(next.soonest(), None);

    // A screen that writes is not one at rest, however often the tick runs.
    rig.read(None).unwrap();
    for _ in 0..5 {
        rig.advance(look::LOOK_AFTER_MS);
        show_screen(&mut rig, AT_PROMPT);
        advance(&mut rig.core).unwrap();
    }
    assert_eq!(gates(&mut rig), (false, false));
    quiet(&mut rig);
    assert_eq!(gates(&mut rig), (true, true));
}

/// The supervisor holds output that draws `screen` and announces it.
fn draws(rig: &mut Rig, terminal: &Terminal, screen: &str) {
    let screen = screen.replace('\n', "\r\n");
    let output = format!("\u{1b}[2J\u{1b}[H{screen}").into_bytes();
    let more = output.len() as u64;
    *terminal.unread.lock().unwrap() = output;
    notice(rig, more);
}

/// The supervisor announces `more` bytes of output of the pane's process past what was read.
fn notice(rig: &mut Rig, more: u64) {
    let running = &rig.core.panes[&rig.pane];
    let end = running.screen.next_offset() - running.stored.sequence_base + more;
    let instance = running.stored.instance_id.clone().unwrap();
    rig.core.watch.pretend_notice(&instance, end);
}

#[test]
fn a_recorded_prompt_says_nothing_until_output_is_read() {
    let (mut rig, _, terminal) = started();
    restart(&mut rig);
    rig.read(None).unwrap();
    for _ in 0..4 {
        advance(&mut rig.core).unwrap();
        rig.advance(look::LOOK_AFTER_MS);
    }
    assert!(!rig.core.screen_is_read(&rig.pane));
    assert_eq!(gates(&mut rig), (false, false));
    assert_eq!(
        kind_of(say(&mut rig, "yes", "m-1")),
        ErrorKind::TerminalOnly
    );
    assert_eq!(terminal.typed(), "");
    // What was not read yet shows a dialog: the recorded prompt was an old screen.
    draws(&mut rig, &terminal, DIALOG);
    quiet(&mut rig);
    assert!(rig.core.screen_is_read(&rig.pane));
    assert_eq!(gates(&mut rig), (false, false));
    assert_eq!(
        kind_of(say(&mut rig, "yes", "m-2")),
        ErrorKind::TerminalOnly
    );
    assert_eq!(terminal.typed(), "");
}

#[test]
fn a_screen_is_read_only_after_a_read_on_a_watched_link_with_nothing_on_its_way() {
    let (mut rig, _, _) = started();
    restart(&mut rig);
    tick(&mut rig);
    assert!(rig.core.screen_is_read(&rig.pane));
    notice(&mut rig, 0);
    assert!(!rig.core.screen_is_read(&rig.pane), "announced, not read");
    rig.core.background = Background::default();
    rig.core.drain_panes().unwrap();
    assert!(!rig.core.screen_is_read(&rig.pane), "a read under way");
    while !rig.core.drain_idle(&rig.pane) {
        rig.core.apply_background();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(rig.core.screen_is_read(&rig.pane));
    rig.core.watch.stop();
    assert!(
        !rig.core.screen_is_read(&rig.pane),
        "no watch, nothing says"
    );
}

/// A look at the screen at rest that has not come back, off this thread, and its job.
fn looking(rig: &mut Rig) -> String {
    rig.read(None).unwrap();
    tick(rig);
    rig.core.background = Background::default();
    rig.advance(look::LOOK_AFTER_MS);
    advance(&mut rig.core).unwrap();
    let job = format!("view.start:{}", rig.pane);
    assert!(rig.core.background.is_active(&job));
    job
}

/// The look comes back.
fn comes_back(rig: &mut Rig, job: &str) {
    while rig.core.background.is_active(job) {
        rig.core.apply_background();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    rig.core.background = Background::inline();
}

#[test]
fn a_look_that_comes_back_before_output_is_read_is_taken_again() {
    let (mut rig, _, terminal) = started();
    restart(&mut rig);
    let job = looking(&mut rig);
    // The sweep marked the pane while the screen was replayed; the read brings nothing new.
    notice(&mut rig, 0);
    comes_back(&mut rig, &job);
    assert_eq!(gates(&mut rig), (false, false));
    quiet(&mut rig);
    assert_eq!(gates(&mut rig), (true, true));
    assert_eq!(terminal.typed(), "");
}

#[test]
fn a_key_typed_or_a_hook_heard_while_the_screen_is_looked_at_takes_the_look_back() {
    let (mut rig, _, _) = started();
    restart(&mut rig);
    let job = looking(&mut rig);
    input(&mut rig, b"x", "typed");
    comes_back(&mut rig, &job);
    assert_eq!(
        gates(&mut rig),
        (false, false),
        "the echo is not on the screen yet"
    );

    let (mut rig, hook, _) = started();
    restart(&mut rig);
    let job = looking(&mut rig);
    hook_says(&mut rig, &hook, json!({"tool": "Bash"}));
    comes_back(&mut rig, &job);
    assert_eq!(gates(&mut rig), (true, false), "the hook is what is known");

    let (mut rig, _, terminal) = started();
    restart(&mut rig);
    let job = looking(&mut rig);
    draws(&mut rig, &terminal, WORKING);
    rig.core.drain_panes().unwrap();
    comes_back(&mut rig, &job);
    quiet(&mut rig);
    assert_eq!(gates(&mut rig), (false, false), "it wrote since");
}

/// Ticks for `milliseconds`, a quarter of a second at a time: when the screen was looked at, in
/// milliseconds after the first tick.
fn looks_at(rig: &mut Rig, milliseconds: i64) -> Vec<i64> {
    let mut times = Vec::new();
    tick(rig);
    for step in 1..=milliseconds / 250 {
        let before = rig.looks.looks.load(Ordering::Relaxed);
        rig.advance(250);
        tick(rig);
        if rig.looks.looks.load(Ordering::Relaxed) != before {
            times.push(step * 250);
        }
    }
    times
}

#[test]
fn a_screen_too_slow_to_replay_is_looked_at_less_often_and_then_left() {
    let (mut rig, _, _) = started();
    restart(&mut rig);
    rig.read(None).unwrap();
    // No time: every replay of more than one slice gives up.
    *rig.looks.limit.lock().unwrap() = Some(Duration::ZERO);
    assert_eq!(looks_at(&mut rig, 20_000), [750, 2_250, 5_250]);
    assert_eq!(gates(&mut rig), (false, false));
    // New output is another screen, looked at once the pane rested from the last.
    *rig.looks.limit.lock().unwrap() = None;
    show_screen(&mut rig, AT_PROMPT);
    assert_eq!(looks_at(&mut rig, 20_000), [750]);
    assert_eq!(gates(&mut rig), (true, true));
}

#[test]
fn a_screen_too_large_is_looked_at_once_until_it_changes_size() {
    let (mut rig, _, _) = started();
    let size = |rig: &mut Rig, rows: u32, cols: u32| {
        let pane = &mut rig.core.panes.get_mut(&rig.pane).unwrap().stored.pane;
        (pane.rows, pane.cols) = (rows, cols);
    };
    size(&mut rig, 300, 400);
    restart(&mut rig);
    rig.read(None).unwrap();
    assert_eq!(looks_at(&mut rig, 20_000), [750]);
    assert_eq!(gates(&mut rig), (false, false));
    size(&mut rig, 40, 120);
    assert_eq!(looks_at(&mut rig, 5_000), [750]);
    assert_eq!(gates(&mut rig), (true, true));
}

#[test]
fn a_harness_gone_or_not_started_by_soyeht_is_not_looked_at_after_a_restart() {
    for (name, gone) in [
        ("ended while the engine was down", 0),
        ("no stored session", 1),
        ("closed", 2),
    ] {
        let (mut rig, _, terminal) = started();
        match gone {
            0 => {
                let stored = &mut rig.core.panes.get_mut(&rig.pane).unwrap().stored;
                stored.pane.state = PaneState::Dead;
            }
            1 => {
                rig.core.terminal_harnesses.remove(&rig.pane);
            }
            _ => rig.core.panes.get_mut(&rig.pane).unwrap().stored.closed = true,
        }
        restart(&mut rig);
        quiet(&mut rig);
        assert!(rig.core.rendered_views().unheard.is_empty(), "{name}");
        assert_eq!(terminal.typed(), "", "{name}");
    }
}

#[test]
fn an_unstartable_restart_look_retries_once_workers_are_available() {
    let (mut rig, _, _) = started();
    restart(&mut rig);
    rig.read(None).unwrap();
    tick(&mut rig);
    rig.core.background = Background::unstartable();
    rig.advance(look::LOOK_AFTER_MS);
    assert!(advance(&mut rig.core).is_err());
    assert_eq!(gates(&mut rig), (false, false));

    rig.core.background = Background::inline();
    rig.advance(look::LOOK_AFTER_MS);
    advance(&mut rig.core).unwrap();
    assert_eq!(gates(&mut rig), (true, true));
}
