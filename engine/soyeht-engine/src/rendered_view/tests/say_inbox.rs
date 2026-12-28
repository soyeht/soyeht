//! Typing stored terminal messages (`agent.message` to a terminal harness) through the same
//! screen-checked machine as `pane.view.say` (contract 29, R11 to R22).

use super::prompt::show_screen;
use super::say_stand_in::{
    AT_PROMPT, CLAUDE, Terminal, begin, entered, hook_says, input, pasted, started, turn_ends,
    with_line, work,
};
use super::*;
use crate::{offload::Background, rendered_view::found_running, test_panes::insert_terminal_pane};
use soyeht_protocol::{Actor, Role, TerminalHarness, method};
use soyeht_store::terminal_messages::{self, StateChange, TerminalMessageState as State};

const WORKING: &str =
    include_str!("../../../../soyeht-transcript/tests/fixtures/claude/prompts/working.txt");

/// A started Claude terminal pane (`Reviews`), an agent sender (`Plans`), its hook connection,
/// and the stand-in terminal.
struct Scene {
    rig: Rig,
    hook: String,
    sender: String,
    terminal: Terminal,
    _sender_outbox: outbox::Receiver,
}

impl Scene {
    fn new() -> Self {
        let mut scene = Self::just_started();
        scene.rig.advance(2_000);
        scene
    }

    fn just_started() -> Self {
        let (mut rig, hook, terminal) = started();
        let workspace = rig.core.panes[&rig.pane].stored.pane.workspace_id.clone();
        {
            let pane = &mut rig.core.panes.get_mut(&rig.pane).unwrap().stored.pane;
            pane.name = "Reviews".into();
            pane.terminal_harness = Some(TerminalHarness {
                id: CLAUDE.into(),
                name: "Claude".into(),
                version: None,
            });
        }
        let dir = rig.core.directory.clone();
        let plans = insert_terminal_pane(&mut rig.core, &dir, "Plans", false);
        rig.core
            .panes
            .get_mut(&plans)
            .unwrap()
            .stored
            .pane
            .workspace_id = workspace;
        let (tx, rx) = outbox::channel();
        let sender = rig.core.connect(true, false, tx).unwrap();
        let client = rig.core.clients.get_mut(&sender).unwrap();
        client.scope = format!("agent:{plans}");
        client.actor = Some(Actor {
            role: Role::Agent,
            client: "test".into(),
            device_id: None,
            pane_id: Some(plans),
        });
        rig.core.background = Background::default();
        Self {
            rig,
            hook,
            sender,
            terminal,
            _sender_outbox: rx,
        }
    }

    fn send(&mut self, text: &str, key: &str) -> Value {
        let params = json!({
            "targetPaneId": self.rig.pane,
            "text": text,
            "idempotencyKey": key,
        });
        self.rig
            .core
            .agent_peer_method(&self.sender, method::AGENT_MESSAGE, &params)
            .unwrap()
    }

    /// Runs background steps until idle, letting the stand-in terminal draw each paste.
    fn drain(&mut self) {
        for _ in 0..500 {
            self.terminal.draw(&mut self.rig);
            self.rig.core.apply_background();
            if !self.rig.core.background.has_work() {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("background work did not finish");
    }

    fn stored(&self, label: &str) -> terminal_messages::TerminalMessage {
        let id = label.strip_prefix("m:").unwrap_or(label);
        terminal_messages::received(&self.rig.core.store, &self.rig.pane, id)
            .unwrap()
            .unwrap()
    }

    fn prompt_sent(&mut self) {
        hook_says(&mut self.rig, &self.hook, json!({"promptSent": true}));
    }
}

#[test]
fn a_message_is_typed_at_once_when_idle_with_the_header_and_confirmed_by_prompt_hook() {
    let mut scene = Scene::new();
    let answer = scene.send("hello", "k-1");
    assert_eq!(answer["delivery"], "typing_now");
    assert!(answer.get("reason").is_none());
    let id = answer["messageId"].as_str().unwrap();

    scene.drain();
    let expected = format!("[Plans → Reviews · {id}]\nhello");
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
    assert_eq!(scene.terminal.typed(), "");
    assert_eq!(scene.stored(id).state, State::Queued);

    show_screen(&mut scene.rig, AT_PROMPT);
    turn_ends(&mut scene.rig, &scene.hook);
    scene.drain();
    let expected = format!("[Plans → Reviews · {id}]\nafter turn");
    assert_eq!(scene.terminal.typed(), entered(&expected));
    assert_eq!(scene.stored(id).state, State::Typed);

    // No prompt hook within 8 s: unconfirmed, and not typed again.
    scene.rig.advance(8_000);
    advance(&mut scene.rig.core).unwrap();
    scene.drain();
    assert_eq!(scene.stored(id).state, State::Unconfirmed);
    assert_eq!(scene.terminal.typed(), entered(&expected));
}

#[test]
fn a_message_not_typed_at_a_turns_end_goes_once_the_prompt_is_drawn() {
    let mut scene = Scene::new();
    hook_says(&mut scene.rig, &scene.hook, json!({"event": "working"}));
    show_screen(&mut scene.rig, "Finishing up");
    let answer = scene.send("late prompt", "k-1");
    let id = answer["messageId"].as_str().unwrap();
    // The hook comes before the harness draws its prompt again.
    turn_ends(&mut scene.rig, &scene.hook);
    scene.drain();
    assert_eq!(scene.terminal.typed(), "");
    assert_eq!(scene.stored(id).state, State::Queued);

    show_screen(&mut scene.rig, AT_PROMPT);
    scene.rig.advance(2_000);
    advance(&mut scene.rig.core).unwrap();
    scene.drain();
    assert_eq!(scene.stored(id).state, State::Typed);
}

#[test]
fn a_prompt_hook_that_overtakes_the_end_of_the_write_still_confirms() {
    let mut scene = Scene::new();
    let answer = scene.send("quick", "k-1");
    let id = answer["messageId"].as_str().unwrap();
    let expected = entered(&format!("[Plans → Reviews · {id}]\nquick"));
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
    scene.rig.advance(2_000);
    advance(&mut scene.rig.core).unwrap();
    scene.drain();
    assert_eq!(scene.stored(id).state, State::Typed);
}

#[test]
fn two_messages_are_typed_in_order_one_per_turn() {
    let mut scene = Scene::new();
    let first = scene.send("first", "k-1");
    assert_eq!(first["delivery"], "typing_now");
    let first_id = first["messageId"].as_str().unwrap();
    scene.drain();
    let first_text = format!("[Plans → Reviews · {first_id}]\nfirst");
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

    show_screen(&mut scene.rig, AT_PROMPT);
    turn_ends(&mut scene.rig, &scene.hook);
    scene.drain();
    let second_text = format!("[Plans → Reviews · {second_id}]\nsecond");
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
    scene.rig.advance(2_000);
    advance(&mut scene.rig.core).unwrap();
    scene.drain();
    assert_eq!(scene.stored(id).state, State::Queued);
    assert_eq!(scene.terminal.typed(), "draft");

    // Person clears the draft; no turn hook runs.
    input(&mut scene.rig, b"\x15", "k-clear");
    show_screen(&mut scene.rig, AT_PROMPT);
    scene.rig.advance(1_000);
    advance(&mut scene.rig.core).unwrap();
    scene.drain();
    assert_eq!(scene.stored(id).state, State::Queued);

    // 2 s after the last key, the screen shows the empty prompt and the message is typed.
    scene.rig.advance(1_000);
    advance(&mut scene.rig.core).unwrap();
    scene.drain();
    let expected = format!("[Plans → Reviews · {id}]\nqueued behind draft");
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
    show_screen(&mut scene.rig, AT_PROMPT);
    turn_ends(&mut scene.rig, &scene.hook);
    scene.drain();
    assert_eq!(scene.terminal.typed(), "draft");

    show_screen(&mut scene.rig, &with_line("draft"));
    scene.rig.advance(2_000);
    advance(&mut scene.rig.core).unwrap();
    scene.drain();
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
    let expected = format!("[Plans → Reviews · {id}]\ninterrupted");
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
    reconcile_on_restart(&mut scene.rig.core);
    found_running(&mut scene.rig.core, &scene.rig.pane);

    assert_eq!(scene.stored(typing_id).state, State::NeedsYou);
    assert_eq!(scene.stored(typed_id).state, State::Unconfirmed);
    assert_eq!(scene.stored(queued_id).state, State::Queued);

    // Once the screen is read and stands still at the prompt, only the queued message is typed.
    show_screen(&mut scene.rig, AT_PROMPT);
    for _ in 0..3 {
        scene.rig.core.drain_panes().unwrap();
        advance(&mut scene.rig.core).unwrap();
        scene.drain();
        scene.rig.advance(look::LOOK_AFTER_MS);
    }
    let expected = format!("[Plans → Reviews · {queued_id}]\nstill queued");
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
