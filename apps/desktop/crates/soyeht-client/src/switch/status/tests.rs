use super::*;
use crate::{
    Command, Event, Snapshot,
    agent::{Action, Controls},
    composer::Submission,
    switch::Draft,
    testing::{agent_pane, cases, event, harness, switch_phase, text, workspace},
};
use serde_json::{Value, json};
use soyeht_protocol::{ErrorKind, EventName, PaneState};

fn connected() -> State {
    let mut state = State::default();
    state.apply(Event::Connected(Snapshot {
        workspaces: vec![workspace("w")],
        panes: vec![agent_pane("a", "w", json!({}))],
        ..Snapshot::default()
    }));
    state.apply(Event::Harnesses(
        vec![harness("claude", true), harness("codex", true)],
        None,
    ));
    state
}

fn notify(state: &mut State, name: EventName, fields: Value) {
    let mut params = json!({"paneId": "a", "fromHarness": "claude", "toHarness": "codex"});
    for (key, field) in fields.as_object().into_iter().flatten() {
        params[key] = field.clone();
    }
    state.apply(event(name, params));
}

fn refusal(kind: ErrorKind, message: &str) -> crate::Error {
    crate::Error::Remote(
        serde_json::from_value(json!({
            "code": -32000, "message": message, "data": {"kind": kind}
        }))
        .unwrap(),
    )
}

fn switch_command(state: &State) -> Option<Command> {
    Draft::open(state, "a").0.confirm(state)
}

#[test]
fn a_pane_says_what_the_shared_vector_says_about_its_switch() {
    let pane = agent_pane("a", "w", json!({}));
    for case in cases("harness-switch", "status") {
        let name = text(&case["name"]);
        let view = case["switch"].as_str().map(|phase| HarnessSwitchView {
            from: "registry.claude-acp".into(),
            to: "registry.codex-acp".into(),
            phase: switch_phase(phase),
            reason: case["reason"].as_str().map(str::to_owned),
            restored: case["restored"].as_bool() == Some(true),
        });
        let said = status(view.as_ref(), &[]);
        let kind = said.as_ref().map(|said| match said.kind {
            StatusKind::Starting => "starting",
            StatusKind::Failed => "failed",
        });
        assert_eq!(kind, case["kind"].as_str(), "{name}");
        let title = said.as_ref().map(|said| said.title.as_str());
        assert_eq!(title, case["title"].as_str(), "{name}");
        let detail = said.as_ref().and_then(|said| said.detail.as_deref());
        assert_eq!(detail, case["detail"].as_str(), "{name}");

        // The composer takes a message exactly when the vector says so.
        let controls = Controls::new(&pane, None, Some("Codex"), true, true)
            .unwrap()
            .during_switch(said.as_ref());
        let takes = case["takesMessages"].as_bool().unwrap();
        assert_eq!(controls.action, Action::Send { enabled: takes }, "{name}");
        if !takes {
            assert_eq!(Some(controls.placeholder.as_str()), title, "{name}");
        }
    }
}

#[test]
fn a_message_typed_during_a_switch_is_not_sent() {
    let mut state = connected();
    notify(&mut state, EventName::PaneHarnessSwitchStarted, json!({}));

    let sent = state.submit_prompt("a", "keep me", Vec::new());

    assert_eq!(sent, Submission::Refused);
    assert_eq!(state.problem(), None);
}

/// The done event says the new agent has the pane, not that it is idle: its first turn can still
/// run, and then a message queues by the rule of any running turn.
#[test]
fn the_switch_ends_with_the_done_event_whatever_the_pane_does_next() {
    for next in [PaneState::Idle, PaneState::Working] {
        let mut state = connected();
        notify(&mut state, EventName::PaneHarnessSwitchStarted, json!({}));
        assert!(state.is_switching("a"));

        let done = json!({"newSessionId": "s", "markerSeq": "4"});
        notify(&mut state, EventName::PaneHarnessSwitchDone, done);

        assert_eq!(state.switch_status("a"), None);
        assert!(!state.is_switching("a"));
        let mut pane = state.pane("a").unwrap().clone();
        pane.state = next;
        let controls = Controls::new(&pane, None, Some("Codex"), true, true)
            .unwrap()
            .during_switch(state.switch_status("a").as_ref());
        let running = pane.state == PaneState::Working;
        assert_eq!(
            matches!(controls.action, Action::Stop { .. }),
            running,
            "{:?}",
            pane.state
        );
        assert!(matches!(
            state.submit_prompt("a", "after", Vec::new()),
            Submission::Send(_)
        ));
    }
}

#[test]
fn a_failed_switch_stays_in_the_pane_until_it_is_read() {
    let mut state = connected();
    notify(&mut state, EventName::PaneHarnessSwitchStarted, json!({}));
    state.dismiss_switch_failure("a");
    assert!(
        state.is_switching("a"),
        "a switch that runs is not dismissed"
    );

    let failed = json!({"reason": "Not signed in.", "restored": true});
    notify(&mut state, EventName::PaneHarnessSwitchFailed, failed);

    assert_eq!(
        state.switch_status("a"),
        Some(Status {
            kind: StatusKind::Failed,
            title: client_policy::HARNESS_SWITCH_FAILED_RESTORED.to_owned(),
            detail: Some("Not signed in.".to_owned()),
        })
    );
    state.dismiss_switch_failure("a");
    assert_eq!(state.switch_status("a"), None);
}

#[test]
fn a_second_press_while_the_request_is_on_its_way_asks_nothing() {
    let mut state = connected();
    assert!(switch_command(&state).is_some());

    state.switch_sent("a");

    assert_eq!(switch_command(&state), None);
    notify(&mut state, EventName::PaneHarnessSwitchStarted, json!({}));
    assert!(!state.switch_is_sent("a"), "the pane says the rest");
}

#[test]
fn a_refused_request_is_said_by_the_popover_or_the_failure_line_and_a_started_one_by_neither() {
    let mut state = connected();
    let command = switch_command(&state).unwrap();
    state.switch_sent("a");
    assert!(command.failure_is_shown_in_place(&refusal(ErrorKind::PaneBusy, "")));
    let event = command
        .failure(&refusal(
            ErrorKind::PaneBusy,
            "Another operation is pending",
        ))
        .unwrap();

    state.apply(event);

    let reason = state.switch_refusal("a").unwrap().to_owned();
    assert!(reason.contains("Another operation is pending"), "{reason}");
    assert_eq!(state.problem(), Some(reason.as_str()), "no popover is open");
    state.keep_refusal_in_popover("a");
    assert_eq!(state.problem(), None, "the popover says it");
    assert_eq!(state.switch_refusal("a"), Some(reason.as_str()));
    assert!(switch_command(&state).is_some(), "it may be asked again");
    state.clear_switch_refusal("a");
    assert_eq!(state.switch_refusal("a"), None);

    // A switch that started and failed is told by its own event, in the pane.
    let started_then_failed = refusal(ErrorKind::HarnessSwitchFailed, "exited");
    assert!(command.failure(&started_then_failed).is_none());
}

#[test]
fn a_change_picked_while_the_pane_switches_is_not_sent() {
    let mut state = connected();
    let change = state.config_change("a", "model", "m");
    assert!(matches!(change, Some(Command::SetConfig { .. })));

    notify(&mut state, EventName::PaneHarnessSwitchStarted, json!({}));
    assert_eq!(state.config_change("a", "model", "m"), None);

    notify(
        &mut state,
        EventName::PaneHarnessSwitchFailed,
        json!({"reason": "no", "restored": true}),
    );
    assert_eq!(state.config_change("a", "model", "m"), change);
}
