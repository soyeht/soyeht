use super::*;
use crate::testing::{cases, pane_json};
use crate::{Effect, Event};
use serde_json::{Value, json};
use soyeht_protocol::EventName;

fn message_json(id: &str, seq: &str, kind: &str, text: &str) -> Value {
    json!({"localId": id, "generation": 1, "seq": seq, "role": "assistant", "kind": kind,
           "text": text, "complete": true})
}

fn message(id: &str, seq: &str, text: &str) -> TranscriptMessage {
    serde_json::from_value(message_json(id, seq, "message", text)).unwrap()
}

#[test]
fn a_sequence_that_is_not_a_decimal_is_refused() {
    let mut view = AgentView::default();
    assert!(view.merge(message("x", "not a number", "text")).is_err());
    assert!(view.messages().is_empty());
}

#[test]
fn the_tail_leaves_out_the_oldest_messages() {
    let mut view = AgentView::default();
    view.set_shown(true);
    for index in 0..(TAIL + 5) {
        view.merge(message(&format!("m{index}"), &index.to_string(), "t"))
            .unwrap();
    }
    let (shown, hidden) = view.tail(TAIL);
    assert_eq!((shown.len(), hidden), (TAIL, 5));
    assert_eq!(shown[0].local_id, "m5");
}

#[test]
fn a_message_update_becomes_a_transcript_message() {
    let update: PaneUpdateEvent = serde_json::from_value(json!({
        "eventId": "9", "at": "now", "actor": {"role": "human_local", "client": "mac"},
        "paneId": "p", "kind": "agent_message_chunk",
        "generation": 1, "seq": "3", "localId": "m", "text": "Hello", "complete": false
    }))
    .unwrap();
    let (pane_id, message) = message_of(update).unwrap();
    assert_eq!(pane_id, "p");
    assert_eq!(message.role, TranscriptRole::Assistant);
    assert_eq!(message.kind, TranscriptKind::Message);
    assert!(!message.complete);
}

fn configuration_update(pane: &str, text: Option<&str>) -> Value {
    let mut event = json!({
        "eventId": "9", "at": "now", "paneId": pane, "kind": "config_option_update",
        "generation": 1, "seq": "3", "localId": "m", "options": []
    });
    if let Some(text) = text {
        event["text"] = json!(text);
    }
    event
}

/// The line of a configuration change is the engine's, live and read back: one row, its words.
#[test]
fn a_configuration_change_is_one_line_in_the_engines_words() {
    let event = |text: Option<&str>| -> PaneUpdateEvent {
        serde_json::from_value(configuration_update("p", text)).unwrap()
    };
    let line = "Agent updated its configuration";
    let (pane_id, live) = message_of(event(Some(line))).unwrap();
    assert_eq!(pane_id, "p");
    let read: TranscriptMessage = serde_json::from_value(json!({
        "localId": "m", "generation": 1, "seq": "3", "role": "system", "kind": "system",
        "text": line, "complete": true
    }))
    .unwrap();
    let mut view = AgentView::default();
    let lines = |view: &AgentView| -> Vec<(TranscriptRole, String)> {
        view.messages()
            .iter()
            .map(|message| (message.role.clone(), message.text.clone()))
            .collect()
    };
    view.merge(live).unwrap();
    assert_eq!(lines(&view), [(TranscriptRole::System, line.to_owned())]);
    view.merge_page(vec![read]).unwrap();
    assert_eq!(lines(&view), [(TranscriptRole::System, line.to_owned())]);
    // An engine that sends no line leaves the row to the transcript: no words of this client's.
    assert!(message_of(event(None)).is_none());
}

#[test]
fn a_tool_update_carries_the_call_and_completes_with_it() {
    let update: PaneUpdateEvent = serde_json::from_value(json!({
        "eventId": "9", "at": "now", "paneId": "p", "kind": "tool_call",
        "generation": 1, "seq": "4", "localId": "t",
        "tool": {"toolCallId": "c", "title": "ls", "kind": "execute",
                 "status": "completed", "locations": []}
    }))
    .unwrap();
    let (_, message) = message_of(update).unwrap();
    assert_eq!(message.kind, TranscriptKind::Tool);
    assert!(message.complete);
    let mut view = AgentView::default();
    view.merge(message).unwrap();
    assert_eq!(
        view.ticker(&agent_pane("working"), None),
        ["\u{2713} Ran ls"]
    );
}

#[test]
fn a_tool_status_this_build_does_not_know_is_under_way_and_keeps_its_title() {
    let tool = |status: &str| -> ToolCall {
        serde_json::from_value(json!({
            "toolCallId": "c", "title": "ls", "kind": "execute",
            "status": status, "locations": []
        }))
        .unwrap()
    };
    for (status, reached, text) in [
        ("pending", 0, "Waiting: Running ls"),
        ("in_progress", 1, "Running ls"),
        ("completed", 2, "\u{2713} Ran ls"),
        ("failed", 2, "\u{2715} Running ls failed"),
        // A value a later engine adds: under way, with nothing claimed about it.
        ("paused", 1, "ls"),
    ] {
        let call = tool(status);
        assert_eq!(progress(&call.status), reached);
        assert_eq!(action::describe(&call, None), text);
    }
    assert_eq!(tool("paused").status, ToolStatus::Unknown);
}

#[test]
fn a_commands_output_is_its_bytes_read_as_text() {
    let output = |bytes: &str| -> TerminalOutput {
        serde_json::from_value(json!({
            "terminalId": "t", "bytes": bytes, "offset": "0", "truncated": false
        }))
        .unwrap()
    };
    assert_eq!(terminal_text(&output("aGkKb2s=")), "hi\nok");
    assert_eq!(terminal_text(&output("/w==")), "\u{fffd}");
    assert_eq!(terminal_text(&output("not base64!")), "");
}

#[test]
fn a_turn_is_timed_from_the_moment_its_prompt_appears() {
    let start = Instant::now();
    let mut clock = TurnClock::default();
    assert_eq!(clock.elapsed(start), None);
    clock.observe(Some("p1"), start);
    clock.observe(Some("p1"), start + Duration::from_secs(5));
    assert_eq!(
        clock.elapsed(start + Duration::from_secs(65)),
        Some(Duration::from_secs(65))
    );
    clock.observe(Some("p2"), start + Duration::from_secs(70));
    assert_eq!(
        clock.elapsed(start + Duration::from_secs(71)),
        Some(Duration::from_secs(1))
    );
    clock.observe(None, start + Duration::from_secs(80));
    assert_eq!(clock.elapsed(start + Duration::from_secs(90)), None);
    assert_eq!(elapsed_text(Duration::from_secs(125)), "2m 5s");
    assert_eq!(elapsed_text(Duration::from_secs(3_780)), "1h 3m");
}

fn usage_message(id: &str, seq: &str, used: &str, size: &str) -> TranscriptMessage {
    let mut item = message(id, seq, "");
    item.kind = TranscriptKind::Usage;
    item.usage = serde_json::from_value(json!({"totalTokens": used, "contextSize": size})).unwrap();
    item
}

#[test]
fn the_context_ring_follows_the_last_usage_report() {
    let mut view = AgentView::default();
    assert_eq!(view.context_fraction(), None);
    view.merge(usage_message("u", "5", "250", "1000")).unwrap();
    assert_eq!(view.context_fraction(), Some(0.25));
}

#[test]
fn context_ring_clears_after_harness_handover() {
    let mut view = AgentView::default();
    view.merge(usage_message("u1", "5", "850", "1000")).unwrap();
    assert_eq!(view.context_fraction(), Some(0.85));
    let handover: TranscriptMessage =
        serde_json::from_value(message_json("h", "6", "handover", "other")).unwrap();
    view.merge(handover).unwrap();
    assert_eq!(view.context_fraction(), None);
    // The mark of the change leaves with the old messages, and the report before it does too.
    for seq in 7..400 {
        let id = format!("m{seq}");
        view.merge(message(&id, &seq.to_string(), "said")).unwrap();
    }
    view.set_shown(true);
    view.set_shown(false);
    assert!(view.messages.iter().all(|held| held.local_id != "h"));
    assert_eq!(view.context_fraction(), None);
    view.merge(usage_message("u2", "400", "200", "1000"))
        .unwrap();
    assert_eq!(view.context_fraction(), Some(0.2));
}

#[test]
fn reloading_newest_page_after_reaching_start_keeps_no_earlier_cursor() {
    let mut view = AgentView::default();
    view.set_shown(true);
    let newest = vec![message("m3", "3", "c"), message("m4", "4", "d")];
    view.merge_transcript(newest, Some("3".into()), true, 0)
        .unwrap();
    assert_eq!(view.cards.older.as_deref(), Some("3"));
    let oldest = vec![message("m1", "1", "a"), message("m2", "2", "b")];
    view.merge_transcript(oldest, None, false, 0).unwrap();
    assert_eq!(view.cards.older, None);
    let after_turn = vec![message("m4", "4", "d"), message("m5", "5", "e")];
    view.merge_transcript(after_turn, Some("4".into()), true, 0)
        .unwrap();
    assert_eq!(view.cards.older, None);
}

fn agent_pane(state: &str) -> Pane {
    let mut value = pane_json("p", "w", "agent");
    value["state"] = json!(state);
    value["agent"] = json!({
        "harness": "claude", "version": "1", "fingerprint": "f", "authMethods": [],
        "queue": [], "draft": false, "role": "worker",
        "options": [
            {"id": "model", "name": "Model", "type": "select", "currentValue": "opus",
             "options": [{"value": "opus", "name": "Opus"}, {"value": "sonnet", "name": "Sonnet"}]},
            {"id": "mode", "name": "Mode", "type": "select", "currentValue": "manual",
             "options": [{"value": "manual", "name": "Manual"}]}
        ]
    });
    serde_json::from_value(value).unwrap()
}

#[test]
fn the_control_row_comes_from_the_options_the_harness_advertises() {
    let pane = agent_pane("idle");
    let controls = Controls::new(&pane, None, Some("Claude"), false, true).unwrap();
    assert_eq!(controls.model.as_ref().map(Menu::label), Some("Opus"));
    assert_eq!(
        controls.permission.as_ref().map(Menu::label),
        Some("Manual")
    );
    assert!(controls.effort.is_none());
    assert_eq!(controls.placeholder, "Message Claude\u{2026}");
    assert_eq!(controls.action, Action::Send { enabled: false });
    assert_eq!(controls.context_label(), "\u{2013}");
}

#[test]
fn a_running_agent_turns_send_into_stop_and_queues_messages() {
    let pane = agent_pane("working");
    let controls = Controls::new(&pane, None, None, true, true).unwrap();
    assert_eq!(controls.action, Action::Stop { enabled: true });
    assert_eq!(controls.placeholder, "Queue a message for claude\u{2026}");
    let cancelling = agent_pane("cancelling");
    let controls = Controls::new(&cancelling, None, None, true, true).unwrap();
    assert_eq!(controls.action, Action::Stop { enabled: false });
}

#[test]
fn a_pane_without_a_session_has_no_control_row() {
    let pane: Pane = serde_json::from_value(pane_json("p", "w", "agent")).unwrap();
    assert!(Controls::new(&pane, None, None, true, true).is_none());
}

#[test]
fn the_status_word_names_the_state() {
    assert_eq!(status_word(&PaneState::Idle, false, true, false), "idle");
    assert_eq!(
        status_word(&PaneState::WaitingForYou, false, true, false),
        "waiting for you"
    );
    assert_eq!(
        status_word(&PaneState::Starting, false, true, false),
        "ready"
    );
    assert_eq!(status_word(&PaneState::Idle, true, true, false), "Sign in");
}

fn state(name: &str) -> PaneState {
    serde_json::from_value(Value::from(name)).unwrap()
}

#[test]
fn the_status_word_is_the_one_in_the_vector() {
    for case in cases("pane-state-presentation", "statusWords") {
        assert_eq!(
            status_word(
                &state(case["state"].as_str().unwrap()),
                case["needsAuthentication"].as_bool().unwrap(),
                case["hasSession"].as_bool().unwrap(),
                case["switching"].as_bool() == Some(true),
            ),
            case["title"].as_str().unwrap(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn every_state_word_is_its_wire_spelling_spaced() {
    for case in cases("pane-state-presentation", "states") {
        let wire = case["state"].as_str().unwrap();
        assert_eq!(
            status_word(&state(wire), false, false, false),
            case["word"].as_str().unwrap()
        );
    }
}

#[test]
fn two_replies_of_one_pane_are_named_apart_and_so_are_their_blocks() {
    let (first, second) = (owner_of("p1", "m1"), owner_of("p1", "m2"));
    assert_ne!(first, second);
    assert_ne!(owner_of("p1", "m1"), owner_of("p2", "m1"));
    assert_ne!(
        crate::markdown::text_key(&first, 0),
        crate::markdown::text_key(&second, 0)
    );
    assert_ne!(
        crate::markdown::code_key(&first, 0),
        crate::markdown::code_key(&second, 0)
    );
    assert_ne!(
        crate::markdown::text_key(&first, 0),
        crate::markdown::code_key(&first, 0)
    );
    assert_ne!(
        crate::markdown::text_key(&first, 0),
        crate::markdown::text_key(&first, 1)
    );
}

#[test]
fn a_message_that_changes_gets_a_new_revision_and_one_that_does_not_keeps_it() {
    let mut view = AgentView::default();
    assert_eq!(view.revision_of("m"), 0);
    view.merge(message("m", "1", "he")).unwrap();
    view.merge(message("other", "2", "x")).unwrap();
    let (first, other) = (view.revision_of("m"), view.revision_of("other"));
    assert_ne!(first, 0);
    assert_ne!(first, other);
    // The same message again changes nothing.
    view.merge(message("m", "1", "he")).unwrap();
    assert_eq!(view.revision_of("m"), first);
    view.merge(message("m", "1", "hello")).unwrap();
    assert_ne!(view.revision_of("m"), first);
    assert_eq!(view.revision_of("other"), other);
}

#[test]
fn a_page_that_is_behind_the_known_message_changes_nothing() {
    let mut view = AgentView::default();
    view.merge(message("m", "1", "hello")).unwrap();
    let known = view.revision_of("m");
    let behind = serde_json::from_value(json!({
        "localId": "m", "generation": 1, "seq": "1", "role": "assistant", "kind": "message",
        "text": "he", "complete": false
    }))
    .unwrap();
    view.merge_page(vec![behind]).unwrap();
    assert_eq!(view.revision_of("m"), known);
    assert_eq!(view.messages()[0].text, "hello");
}

/// A state with workspaces `a` (selected) and `b`, and the agent panes `(id, workspace)`.
fn two_workspaces(panes: &[(&str, &str)]) -> crate::State {
    let mut state = crate::State::default();
    state.apply(crate::Event::Connected(crate::Snapshot {
        workspaces: vec![
            crate::testing::workspace("a"),
            crate::testing::workspace("b"),
        ],
        panes: panes
            .iter()
            .map(|(id, workspace)| crate::testing::pane(id, workspace, "agent"))
            .collect(),
        ..crate::Snapshot::default()
    }));
    state
}

#[test]
fn only_the_panes_of_the_selected_workspace_hold_the_large_window() {
    let mut state = two_workspaces(&[("p", "a"), ("q", "b")]);
    let count = held::Limits::default().held;
    for pane in ["p", "q"] {
        for index in 0..count {
            let view = state.agents.get_mut(pane).unwrap();
            view.merge(message(&format!("m{index}"), &index.to_string(), "t"))
                .unwrap();
        }
    }
    let held = |state: &crate::State, pane: &str| state.agent(pane).unwrap().messages().len();
    state.select_workspace("a");
    assert_eq!(held(&state, "p"), count);
    assert!(
        held(&state, "q") < count,
        "a pane not shown trims as it grows"
    );
    state.select_workspace("b");
    assert_eq!(
        held(&state, "p"),
        soyeht_protocol::client_policy::CAPS_OFFSCREEN_MESSAGES
    );
}

/// It is no growing text, so a pane that is not shown is not left to read it again.
#[test]
fn a_configuration_change_reaches_a_pane_that_is_not_shown() {
    let mut state = two_workspaces(&[("p", "a"), ("q", "b")]);
    assert!(state.agent("p").unwrap().is_shown());
    assert!(!state.agent("q").unwrap().is_shown());
    let line = "Agent updated its mode";
    for pane in ["p", "q"] {
        state
            .agent_notification(
                EventName::PaneUpdate,
                configuration_update(pane, Some(line)),
            )
            .unwrap();
        let rows: Vec<_> = state.agent(pane).unwrap().messages().iter().collect();
        assert_eq!(rows.len(), 1, "{pane}");
        assert_eq!(rows[0].text, line, "{pane}");
    }
}

#[test]
fn a_turn_that_ends_while_a_pane_is_not_shown_is_read_when_it_is_shown() {
    let mut state = two_workspaces(&[("q", "b")]);
    let ended = |state: &mut crate::State| {
        state
            .agent_notification(EventName::PaneTurnEnded, json!({"paneId": "q"}))
            .unwrap()
    };
    assert!(
        ended(&mut state).is_empty(),
        "a pane not shown skips the reload"
    );
    assert_eq!(state.refill_transcript("q"), None);
    state.select_workspace("b");
    assert!(
        state.refill_transcript("q").is_some(),
        "short and complete, it is read all the same"
    );
    assert_eq!(
        state.refill_transcript("q"),
        None,
        "once each time it is shown"
    );
    assert_eq!(
        ended(&mut state),
        [Effect::LoadTranscript {
            pane_id: "q".into(),
            epoch: 0
        }]
    );
}

#[test]
fn a_reload_that_fails_is_made_again_the_next_time_the_pane_is_shown() {
    let mut state = two_workspaces(&[("q", "b")]);
    state
        .agent_notification(EventName::PaneTurnEnded, json!({"paneId": "q"}))
        .unwrap();
    state.select_workspace("b");
    assert!(state.refill_transcript("q").is_some());
    // The page never arrives: the pane is left and shown again.
    state.select_workspace("a");
    state.select_workspace("b");
    assert!(state.refill_transcript("q").is_some(), "still stale");
    // A page of earlier messages that arrives meanwhile does not hold what the turn brought.
    let page = |newest| Event::Transcript {
        pane_id: "q".into(),
        items: Vec::new(),
        next_cursor: None,
        newest,
        epoch: 0,
    };
    state.apply(page(false));
    state.select_workspace("a");
    state.select_workspace("b");
    assert!(
        state.refill_transcript("q").is_some(),
        "earlier messages leave it stale"
    );
    state.apply(page(true));
    state.select_workspace("a");
    state.select_workspace("b");
    assert_eq!(state.refill_transcript("q"), None, "the page cleared it");
}

#[test]
fn the_menu_knows_which_modes_approve_every_action_without_asking() {
    let mut pane = agent_pane("idle");
    let agent = pane.agent.as_mut().unwrap();
    let mode = agent.options.iter_mut().find(|o| o.id == "mode").unwrap();
    mode.options = serde_json::from_value(json!([
        {"value": "manual", "name": "Manual"},
        {"value": "bypass", "name": "Bypass", "kind": "full_access"}
    ]))
    .unwrap();
    let controls = Controls::new(&pane, None, None, false, true).unwrap();
    let menu = controls.permission.unwrap();
    assert_eq!(menu.full_access, ["bypass"]);
    assert!(controls.model.unwrap().full_access.is_empty());
}

#[test]
fn folding_an_update_for_the_last_message_replaces_it_in_place() {
    let mut view = AgentView::default();
    for i in 0..10 {
        view.merge(message(&format!("m{i}"), &i.to_string(), "v1"))
            .unwrap();
    }
    let (first_rev, last_rev) = (view.revision_of("m0"), view.revision_of("m9"));
    view.merge(message("m9", "9", "v2")).unwrap();
    assert_eq!(view.messages().len(), 10);
    assert_eq!(view.messages()[9].text, "v2");
    assert_eq!(view.revision_of("m0"), first_rev);
    assert_ne!(view.revision_of("m9"), last_rev);
}
