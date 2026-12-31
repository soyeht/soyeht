//! Typing stored terminal messages (`agent.message` to a terminal harness) through the same
//! screen-checked machine as `pane.view.say` (contract 29, R11 to R22).

use super::prompt::{kind_of, show_screen};
use super::say_mail::{Mail, drain, stored, typed_now, with_header};
use super::say_stand_in::{
    AT_PROMPT, Terminal, WORKING, begin, entered, hook_says, input, pasted, say, started,
    turn_ends, with_line, work,
};
use super::*;
use crate::rendered_view::found_running;
use soyeht_protocol::ErrorKind;
use soyeht_store::terminal_messages::{self, StateChange, TerminalMessageState as State};

/// A started Claude terminal pane (`Reviews`), an agent sender (`Plans`), its hook connection,
/// and the stand-in terminal.
struct Scene {
    rig: Rig,
    hook: String,
    mail: Mail,
    terminal: Terminal,
}

impl Scene {
    fn new() -> Self {
        let scene = Self::just_started();
        scene.rig.advance(2_000);
        scene
    }

    fn just_started() -> Self {
        let (mut rig, hook, terminal) = started();
        let mail = Mail::new(&mut rig);
        Self {
            rig,
            hook,
            mail,
            terminal,
        }
    }

    fn send(&mut self, text: &str, key: &str) -> Value {
        self.mail.send(&mut self.rig, text, key).unwrap()
    }

    fn drain(&mut self) {
        drain(&mut self.rig, |rig| self.terminal.draw(rig));
    }

    fn stored(&self, label: &str) -> terminal_messages::TerminalMessage {
        stored(&self.rig, label)
    }

    /// Runs the tick `ms` later, and the work it starts.
    fn later(&mut self, ms: i64) {
        self.rig.advance(ms);
        advance(&mut self.rig.core).unwrap();
        self.drain();
    }

    /// The turn ends with `screen` shown.
    fn turn_ends_at(&mut self, screen: &str) {
        show_screen(&mut self.rig, screen);
        turn_ends(&mut self.rig, &self.hook);
        self.drain();
    }

    /// The message waits and no byte was typed.
    fn untouched(&self, label: &str) -> bool {
        self.terminal.typed().is_empty() && self.stored(label).state == State::Queued
    }

    fn prompt_sent(&mut self) {
        hook_says(&mut self.rig, &self.hook, json!({"promptSent": true}));
    }

    fn queued_during_turn(&mut self, text: &str, key: &str) -> String {
        self.send(text, key)["messageId"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn paste_message(&mut self, id: &str, key: &str) {
        let params = json!({"paneId": self.rig.pane, "messageId": id, "idempotencyKey": key});
        self.rig.call("pane.message.paste", params).unwrap();
    }
}

#[test]
fn a_message_is_typed_at_once_when_idle_with_the_header_and_confirmed_by_prompt_hook() {
    let mut scene = Scene::new();
    let id = &typed_now(&scene.send("hello", "k-1"));

    scene.drain();
    let expected = with_header(id, "hello");
    assert_eq!(scene.terminal.typed(), entered(&expected));
    assert_eq!(scene.stored(id).state, State::Typed);
    assert!(scene.stored(id).input_key.is_some());

    scene.prompt_sent();
    assert_eq!(scene.stored(id).state, State::Delivered);
}

#[test]
fn a_message_waits_during_a_turn_is_typed_at_its_end_and_unconfirmed_after_eight_seconds() {
    let mut scene = Scene::new();
    hook_says(&mut scene.rig, &scene.hook, json!({"event": "working"}));
    show_screen(&mut scene.rig, WORKING);

    let answer = scene.send("after turn", "k-1");
    assert_eq!(answer["delivery"], "waiting");
    assert_eq!(answer["reason"], "busy");
    let id = answer["messageId"].as_str().unwrap();
    scene.drain();
    assert!(scene.untouched(id));

    scene.turn_ends_at(AT_PROMPT);
    let expected = with_header(id, "after turn");
    assert_eq!(scene.terminal.typed(), entered(&expected));
    assert_eq!(scene.stored(id).state, State::Typed);

    // No prompt hook within 8 s: unconfirmed, and not typed again.
    scene.later(8_000);
    assert_eq!(scene.stored(id).state, State::Unconfirmed);
    assert_eq!(scene.terminal.typed(), entered(&expected));
}

#[test]
fn a_message_not_typed_at_a_turns_end_goes_once_the_prompt_is_drawn() {
    let mut scene = Scene::new();
    hook_says(&mut scene.rig, &scene.hook, json!({"event": "working"}));
    let answer = scene.send("late prompt", "k-1");
    let id = answer["messageId"].as_str().unwrap();
    // The hook comes before the harness draws its prompt again.
    scene.turn_ends_at("Finishing up");
    assert!(scene.untouched(id));

    show_screen(&mut scene.rig, AT_PROMPT);
    scene.later(2_000);
    assert_eq!(scene.stored(id).state, State::Typed);
}

#[test]
fn a_prompt_hook_that_overtakes_the_end_of_the_write_still_confirms() {
    let mut scene = Scene::new();
    let answer = scene.send("quick", "k-1");
    let id = answer["messageId"].as_str().unwrap();
    let expected = entered(&with_header(id, "quick"));
    for _ in 0..500 {
        scene.terminal.draw(&mut scene.rig);
        if scene.terminal.typed() == expected {
            break;
        }
        scene.rig.core.apply_background();
        std::thread::sleep(Duration::from_millis(2));
    }
    // The message is `typing` still, or `typed` when its write was applied just now.
    scene.prompt_sent();
    scene.drain();
    assert_eq!(scene.stored(id).state, State::Delivered);
}

#[test]
fn a_harness_just_known_may_hold_words_nobody_told_of() {
    let mut scene = Scene::just_started();
    let answer = scene.send("soon", "k-1");
    let id = answer["messageId"].as_str().unwrap();
    assert_eq!(answer["delivery"], "waiting");
    scene.drain();
    assert_eq!(scene.stored(id).state, State::Queued);
    scene.later(2_000);
    assert_eq!(scene.stored(id).state, State::Typed);
}

#[test]
fn two_messages_are_typed_in_order_one_per_turn() {
    let mut scene = Scene::new();
    let first = scene.send("first", "k-1");
    assert_eq!(first["delivery"], "typing_now");
    let first_id = first["messageId"].as_str().unwrap();
    scene.drain();
    let first_text = with_header(first_id, "first");
    assert_eq!(scene.terminal.typed(), entered(&first_text));

    let second = scene.send("second", "k-2");
    assert_eq!(second["delivery"], "waiting");
    assert_eq!(second["reason"], "behind");
    let second_id = second["messageId"].as_str().unwrap();
    scene.rig.advance(2_000);
    scene.drain();
    assert_eq!(scene.terminal.typed(), entered(&first_text));
    assert_eq!(scene.stored(second_id).state, State::Queued);

    scene.prompt_sent();
    assert_eq!(scene.stored(first_id).state, State::Delivered);
    assert_eq!(scene.stored(second_id).state, State::Queued);

    scene.turn_ends_at(AT_PROMPT);
    let second_text = with_header(second_id, "second");
    assert_eq!(
        scene.terminal.typed(),
        entered(&first_text) + &entered(&second_text)
    );
    assert_eq!(scene.stored(second_id).state, State::Typed);
}

#[test]
fn a_draft_holds_the_message_and_deleting_it_lets_it_go_with_no_new_turn() {
    let mut scene = Scene::new();
    input(&mut scene.rig, b"draft", "k-draft");
    show_screen(&mut scene.rig, &with_line("draft"));

    let answer = scene.send("queued behind draft", "k-1");
    assert_eq!(answer["delivery"], "waiting");
    let id = answer["messageId"].as_str().unwrap();

    // After 2 s quiet, the engine looks once and sees the draft: nothing is typed.
    scene.later(2_000);
    assert_eq!(scene.stored(id).state, State::Queued);
    assert_eq!(scene.terminal.typed(), "draft");

    // Person clears the draft; no turn hook runs.
    input(&mut scene.rig, b"\x15", "k-clear");
    show_screen(&mut scene.rig, AT_PROMPT);
    scene.later(1_000);
    assert_eq!(scene.stored(id).state, State::Queued);

    // 2 s after the last key, the screen shows the empty prompt and the message is typed.
    scene.later(1_000);
    let expected = with_header(id, "queued behind draft");
    assert_eq!(
        scene.terminal.typed(),
        format!("draft\x15{}", entered(&expected))
    );
    assert_eq!(scene.stored(id).state, State::Typed);
}

#[test]
fn what_was_typed_just_before_a_turn_ended_is_not_joined_by_a_message() {
    let mut scene = Scene::new();
    hook_says(&mut scene.rig, &scene.hook, json!({"event": "working"}));
    let id = scene.send("waits for the line", "k-1")["messageId"].clone();
    input(&mut scene.rig, b"draft", "k-draft");
    // The turn ends before the harness drew the draft: its line looks empty.
    scene.turn_ends_at(AT_PROMPT);
    assert_eq!(scene.terminal.typed(), "draft");

    show_screen(&mut scene.rig, &with_line("draft"));
    scene.later(2_000);
    assert_eq!(scene.terminal.typed(), "draft");
    assert_eq!(scene.stored(id.as_str().unwrap()).state, State::Queued);
}

#[test]
fn a_key_between_the_paste_and_the_enter_gives_needs_you_and_no_enter() {
    let mut scene = Scene::new();
    let answer = scene.send("interrupted", "k-1");
    let id = answer["messageId"].as_str().unwrap();

    // Advance background until the paste lands in the terminal, then start a key input before
    // the Enter (its write waits behind the paste's turn while `input_sent` marks the change).
    let mut key_offload = None;
    for _ in 0..500 {
        if key_offload.is_none() && scene.terminal.typed().contains("\u{1b}[201~") {
            scene.terminal.draw(&mut scene.rig);
            let key = json!({
                "paneId": scene.rig.pane,
                "bytes": STANDARD.encode(b"x"),
                "idempotencyKey": "k-mid",
            });
            key_offload = Some(begin(&mut scene.rig, "pane.input", key));
        }
        scene.rig.core.apply_background();
        if !scene.rig.core.background.has_work() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let key_offload = key_offload.expect("paste never reached the terminal");
    let apply = work(&mut scene.rig, key_offload);
    apply(&mut scene.rig);
    let expected = with_header(id, "interrupted");
    assert_eq!(scene.terminal.typed(), pasted(&expected) + "x");
    assert_eq!(scene.stored(id).state, State::NeedsYou);
}

#[test]
fn a_restart_in_typing_gives_needs_you_and_a_queued_message_types_when_found_at_prompt() {
    let mut scene = Scene::new();
    hook_says(&mut scene.rig, &scene.hook, json!({"event": "working"}));
    let in_typing = scene.send("was typing", "k-1");
    let in_typed = scene.send("was typed", "k-2");
    let in_queued = scene.send("still queued", "k-3");
    let typing_id = in_typing["messageId"].as_str().unwrap();
    let typed_id = in_typed["messageId"].as_str().unwrap();
    let queued_id = in_queued["messageId"].as_str().unwrap();

    // Put the first two rows in `typing` and `typed` to simulate a crash mid-flight.
    let now = scene.rig.core.now_ms();
    let p1 = in_typing["promptId"].as_str().unwrap().to_owned();
    let p2 = in_typed["promptId"].as_str().unwrap().to_owned();
    crate::ports::StorePort::mutate(&mut scene.rig.core.store, "test", "sim", "x", |change| {
        terminal_messages::set_state_in(
            change,
            &p1,
            &StateChange {
                from: State::Queued,
                to: State::Typing,
                at_ms: now,
                reason: None,
                input_key: Some("op-1"),
            },
        )?;
        terminal_messages::set_state_in(
            change,
            &p2,
            &StateChange {
                from: State::Queued,
                to: State::Typed,
                at_ms: now,
                reason: None,
                input_key: Some("op-2"),
            },
        )?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();

    // Simulate engine restart: reset in-memory view state, reconcile, and find running pane.
    *scene.rig.core.rendered_views_mut() = Default::default();
    scene.rig.core.watch = Default::default();
    scene.rig.core.watch.pretend_active();
    crate::rendered_view::inbox::reconcile_on_restart(&mut scene.rig.core);
    found_running(&mut scene.rig.core, &scene.rig.pane);

    assert_eq!(scene.stored(typing_id).state, State::NeedsYou);
    assert_eq!(scene.stored(typed_id).state, State::Unconfirmed);
    assert_eq!(scene.stored(queued_id).state, State::Queued);

    // Once the screen is read and stands still at the prompt, and no key can have come just before
    // the engine met the harness again, only the queued message is typed.
    show_screen(&mut scene.rig, AT_PROMPT);
    for _ in 0..8 {
        scene.rig.core.drain_panes().unwrap();
        advance(&mut scene.rig.core).unwrap();
        scene.drain();
        scene.rig.advance(look::LOOK_AFTER_MS);
    }
    let expected = with_header(queued_id, "still queued");
    assert_eq!(scene.terminal.typed(), entered(&expected));
    assert_eq!(scene.stored(queued_id).state, State::Typed);
    assert_eq!(scene.stored(typing_id).state, State::NeedsYou);

    // Closing the pane closes remaining non-final messages.
    let pane = scene.rig.pane.clone();
    forget_pane(&mut scene.rig.core, &pane);
    assert_eq!(scene.stored(queued_id).state, State::Closed);
    assert_eq!(scene.stored(typing_id).state, State::Closed);
    assert_eq!(scene.stored(typed_id).state, State::Unconfirmed);
}

const ONE_HOUR_MS: i64 = 3_600_000;

/// The clock goes back an hour, and the engine's tick that is due at once runs.
fn clock_steps_back(scene: &mut Scene) {
    scene.rig.advance(-ONE_HOUR_MS);
    let mut next = Next::default();
    dues(&scene.rig.core, &mut next, scene.rig.core.now_ms());
    assert_eq!(next.soonest(), Some(Duration::ZERO));
    advance(&mut scene.rig.core).unwrap();
    scene.drain();
}

#[test]
fn a_message_waiting_for_quiet_is_typed_after_the_clock_steps_back() {
    let mut scene = Scene::new();
    scene.rig.advance(ONE_HOUR_MS);
    input(&mut scene.rig, b"\x15", "k-clear");
    show_screen(&mut scene.rig, AT_PROMPT);

    let answer = scene.send("after rollback", "k-1");
    assert_eq!(answer["delivery"], "waiting");
    let id = answer["messageId"].as_str().unwrap();
    scene.drain();
    assert_eq!(scene.stored(id).state, State::Queued);

    clock_steps_back(&mut scene);
    let expected = with_header(id, "after rollback");
    assert_eq!(
        scene.terminal.typed(),
        format!("\x15{}", entered(&expected))
    );
    assert_eq!(scene.stored(id).state, State::Typed);
}

#[test]
fn a_typed_message_ends_as_unconfirmed_after_the_clock_steps_back() {
    let mut scene = Scene::new();
    scene.rig.advance(ONE_HOUR_MS);
    let id = &typed_now(&scene.send("confirm rollback", "k-1"));
    scene.drain();
    assert_eq!(scene.stored(id).state, State::Typed);

    clock_steps_back(&mut scene);
    assert_eq!(scene.stored(id).state, State::Unconfirmed);
}

#[test]
fn working_screen_look_does_not_delay_delivery_by_quiet_window() {
    let mut scene = Scene::new();
    hook_says(&mut scene.rig, &scene.hook, json!({"event": "working"}));
    let id = scene.queued_during_turn("after work", "k-1");
    scene.turn_ends_at(WORKING);
    assert!(scene.untouched(&id));

    show_screen(&mut scene.rig, AT_PROMPT);
    scene.later(look::LOOK_AFTER_MS);
    assert_eq!(scene.stored(&id).state, State::Typed);
}

fn scene_with_pasted_and_queued(room: usize) -> (Scene, String, String) {
    let mut scene = Scene::new();
    hook_says(&mut scene.rig, &scene.hook, json!({"event": "working"}));
    let m1 = scene.queued_during_turn("first", "k-1");
    let m2 = scene.queued_during_turn("second", "k-2");
    scene.terminal.left.store(room, Ordering::SeqCst);
    scene.paste_message(&m1, "p-1");
    scene.terminal.left.store(usize::MAX, Ordering::SeqCst);
    (scene, m1, m2)
}

#[test]
fn prompt_sent_confirms_pasted_message_during_pre_paste_look_of_next() {
    let (mut scene, m1, m2) = scene_with_pasted_and_queued(usize::MAX);
    assert_eq!(scene.stored(&m1).state, State::Pasted);
    scene.rig.advance(2_000);
    show_screen(&mut scene.rig, &with_line("first"));
    turn_ends(&mut scene.rig, &scene.hook);
    assert!(crate::rendered_view::inbox::is_in_flight(
        &scene.rig.core,
        &scene.rig.pane
    ));
    input(&mut scene.rig, b"\r", "k-enter");
    scene.prompt_sent();
    scene.drain();
    assert_eq!(scene.stored(&m1).state, State::Delivered);
    assert_eq!(scene.stored(&m2).state, State::Queued);
}

#[test]
fn pasted_message_marks_input_left_until_sent_or_cleared() {
    let (mut scene, m1, m2) = scene_with_pasted_and_queued(usize::MAX);
    scene.turn_ends_at(&with_line("first"));
    assert_eq!(
        kind_of(say(&mut scene.rig, "phone", "s-1")),
        ErrorKind::InputLeft
    );

    input(&mut scene.rig, b"\r", "k-enter");
    scene.prompt_sent();
    assert_eq!(scene.stored(&m1).state, State::Delivered);
    scene.rig.advance(2_000);
    scene.turn_ends_at(AT_PROMPT);
    assert_eq!(scene.stored(&m2).state, State::Typed);

    let (mut scene, m1, m2) = scene_with_pasted_and_queued(10);
    assert_eq!(scene.stored(&m1).state, State::NeedsYou);
    scene.turn_ends_at(&with_line("first"));
    assert_eq!(
        kind_of(say(&mut scene.rig, "phone", "s-2")),
        ErrorKind::InputLeft
    );

    input(&mut scene.rig, b"\x15", "k-clear");
    show_screen(&mut scene.rig, AT_PROMPT);
    scene.later(2_000);
    assert_eq!(scene.stored(&m2).state, State::Typed);
}

#[test]
fn pasted_message_before_first_hook_marks_input_left() {
    let mut scene = Scene::new();
    scene.rig.core.rendered_views_mut().screens.clear();
    let answer = scene.send("before hook", "k-1");
    assert_eq!(answer["delivery"], "waiting");
    let m1 = answer["messageId"].as_str().unwrap().to_owned();
    scene.paste_message(&m1, "p-1");
    assert_eq!(scene.stored(&m1).state, State::Pasted);
    scene.turn_ends_at(&with_line("before hook"));
    assert_eq!(
        kind_of(say(&mut scene.rig, "phone", "s-1")),
        ErrorKind::InputLeft
    );
}
