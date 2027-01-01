use super::*;
use crate::{agents::state::Phase, core::Core};
use soyeht_protocol::{ErrorKind, Role};

#[test]
fn only_people_may_request_full_access_for_tasks() {
    let root = std::env::temp_dir().join(format!("soyeht-full-access-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let core = Core::open(&root).unwrap();
    for mode in ["bypassPermissions", "agent-full-access", "allow_all"] {
        assert!(
            core.require_person_for_full_access(&Role::Chief, [Some(mode)])
                .is_err()
        );
        assert!(
            core.require_person_for_full_access(&Role::Agent, [None, Some(mode)])
                .is_err()
        );
        assert!(
            core.require_person_for_full_access(&Role::HumanLocal, [Some(mode)])
                .is_ok()
        );
        assert!(
            core.require_person_for_full_access(&Role::HumanDevice, [Some(mode)])
                .is_ok()
        );
    }
    assert!(
        core.require_person_for_full_access(&Role::Chief, [Some("read-only"), None])
            .is_ok()
    );
    crate::test_paths::remove_after(core, root);
}

#[test]
fn config_change_is_refused_unless_session_is_ready() {
    let change_in = |phase: Phase| {
        let mut state = crate::agents::state::tests::state();
        state.phase = phase;
        state.session_id = Some("session-1".into());
        state.options = Options::from_response(&json!({"configOptions": [{"id": "model",
            "name": "Model", "category": "model", "type": "select", "currentValue": "a",
            "options": [{"value": "a", "name": "A"}, {"value": "b", "name": "B"}]}]}))
        .unwrap();
        let request = ChangeRequest {
            config: "model",
            value: ConfigValue::V0("b".into()),
            user: None,
            started_at: "now".into(),
            now_ms: 1,
        };
        let mut changes = Changes::default();
        let answer = begin(&mut state, "agent", request, &mut changes);
        (answer, state.operation.is_some(), changes.outgoing.len())
    };
    for phase in [
        Phase::Initializing,
        Phase::ProbeNew,
        Phase::ProbeList,
        Phase::ProbeLoad,
        Phase::ProbeConfig,
        Phase::RestartAfterProbe,
        Phase::Opening,
        Phase::Loading,
        Phase::NeedsLogin,
        Phase::Recovering,
        Phase::Faulted,
    ] {
        let (answer, pending, sent) = change_in(phase.clone());
        let error = answer.unwrap_err();
        assert_eq!(errors::kind(&error), ErrorKind::PaneBusy, "{phase:?}");
        assert_eq!(error.to_string(), "Agent session is not ready", "{phase:?}");
        assert_eq!((pending, sent), (false, 0), "{phase:?}");
    }
    let (answer, pending, sent) = change_in(Phase::Ready);
    assert!(answer.unwrap().is_some());
    assert_eq!((pending, sent), (true, 1));
}

fn ready_state_with(options: Options) -> State {
    let mut state = crate::agents::state::tests::state();
    state.phase = Phase::Ready;
    state.session_id = Some("session-1".into());
    state.options = options;
    state
}

fn modes(current: &str) -> serde_json::Value {
    json!({"configOptions": [{"id": "mode", "name": "Mode",
    "category": "mode", "type": "select", "currentValue": current, "options": [
        {"value": "ask", "name": "Ask", "_meta": {"kind": "standard"}},
        {"value": "allow_all", "name": "Allow all", "_meta": {"kind": "full_access"}}
    ]}]})
}

fn mode_options(current: &str) -> Options {
    Options::from_response(&modes(current)).unwrap()
}

fn model_and_effort_options(model: &str, effort: &str, efforts: &[&str]) -> Options {
    Options::from_response(&model_and_effort(model, effort, efforts)).unwrap()
}

fn model_and_effort(model: &str, effort: &str, efforts: &[&str]) -> serde_json::Value {
    let choices: Vec<_> = efforts
        .iter()
        .map(|v| json!({"value": v, "name": v}))
        .collect();
    json!({"configOptions": [
        {"id": "model", "name": "Model", "category": "model", "type": "select",
            "currentValue": model, "options": [
                {"value": "model-a", "name": "A"}, {"value": "model-b", "name": "B"}]},
        {"id": "reasoning_effort", "name": "Effort", "category": "thought_level",
            "type": "select", "currentValue": effort, "options": choices}
    ]})
}

/// The agent confirms the request under way with `answer`.
fn confirm(state: &mut State, answer: serde_json::Value) -> Changes {
    let pane = crate::test_panes::pane("pane", "w", soyeht_protocol::PaneMode::Agent, "/tmp");
    let pane = crate::model::stored_pane(pane);
    let mut changes = Changes::default();
    let operation = state.operation.clone().unwrap();
    let method = state
        .client
        .pending
        .values()
        .find(|call| call.context == operation.operation_id)
        .map_or("session/set_config_option", |call| call.method.as_str())
        .to_owned();
    crate::agents::responses::finish_configuration(
        state,
        &pane,
        &method,
        operation,
        Ok(answer),
        &mut changes,
    )
    .unwrap();
    changes
}

fn run_initial(state: &mut State) -> (Option<bool>, Changes) {
    let mut changes = Changes::default();
    let outcome = apply_initial_options(state, "pane", 1, ("now", 1), &mut changes).unwrap();
    (outcome, changes)
}

#[test]
fn initial_config_ceiling_downgrade_is_sent_after_an_earlier_option_failed() {
    let parent = ready_state_with(mode_options("ask"));
    let mut state = ready_state_with(mode_options("ask"));
    state.mode_ceiling = Some(ModeCeiling::of(&parent, false));
    state
        .requested_options
        .insert("model".into(), ConfigValue::V0("removed".into()));
    assert_eq!(run_initial(&mut state).0, Some(true));
    assert!(state.initial_config_failed);
    agent_changed(&mut state, mode_options("allow_all")).unwrap();
    let (outcome, changes) = run_initial(&mut state);
    assert_eq!(outcome, Some(true));
    assert_eq!(state.initial_option.as_deref(), Some(MODE_KEY));
    assert_eq!(changes.outgoing.len(), 1);
    let operation = state.operation.clone().unwrap();
    assert_eq!(operation.value, ConfigValue::V0("ask".into()));
    // The option that failed is not asked for again once the mode is confirmed.
    confirm(&mut state, modes("ask"));
    assert!(state.initial_config_failed);
    assert!(run_initial(&mut state).1.events.is_empty());
}

#[test]
fn initial_config_waits_while_cancel_is_in_flight_or_session_is_not_ready() {
    let parent = ready_state_with(mode_options("ask"));
    let mut state = ready_state_with(mode_options("allow_all"));
    state.mode_ceiling = Some(ModeCeiling::of(&parent, false));
    state.cancel_at_ms = Some(10);
    let (outcome, changes) = run_initial(&mut state);
    assert_eq!(outcome, None);
    assert!(changes.events.is_empty() && changes.messages.is_empty());
    assert!(
        state
            .mode_ceiling
            .as_ref()
            .is_some_and(ModeCeiling::pending)
    );
    state.cancel_at_ms = None;
    state.phase = Phase::Opening;
    let (outcome, changes) = run_initial(&mut state);
    assert_eq!(outcome, None);
    assert!(changes.events.is_empty() && !state.initial_config_failed);
}

#[test]
fn initial_config_restores_the_model_before_its_effort() {
    let v0 = |s: &str| ConfigValue::V0(s.into());
    let previous = model_and_effort_options("model-b", "high", &["low", "high"]);
    let mut state = ready_state_with(model_and_effort_options("model-a", "low", &["low"]));
    keep_model_and_effort(&mut state, &previous);
    assert_eq!(state.requested_options.get("model"), Some(&v0("model-b")));
    assert_eq!(state.requested_options.get("effort"), Some(&v0("high")));
    assert_eq!(run_initial(&mut state).0, Some(true));
    assert_eq!(state.initial_option.as_deref(), Some("model"));
    confirm(
        &mut state,
        model_and_effort("model-b", "low", &["low", "high"]),
    );
    assert_eq!(run_initial(&mut state).0, Some(true));
    assert_eq!(state.initial_option.as_deref(), Some("effort"));
    assert_eq!(
        state.operation.as_ref().map(|op| &op.value),
        Some(&v0("high"))
    );
    // The model came back without that effort: it is told, and nothing is held.
    let mut without = ready_state_with(model_and_effort_options("model-a", "low", &["low"]));
    keep_model_and_effort(&mut without, &previous);
    run_initial(&mut without);
    confirm(&mut without, model_and_effort("model-b", "low", &["low"]));
    let told = run_initial(&mut without).1;
    assert!(
        told.events
            .iter()
            .any(|(_, event)| event["configId"] == "effort")
    );
    assert!(without.requested_options.is_empty() && !without.initial_config_failed);
    // The session is on that model already, and it has no such effort any more.
    let mut same = ready_state_with(model_and_effort_options("model-b", "low", &["low"]));
    keep_model_and_effort(&mut same, &previous);
    assert!(!same.requested_options.contains_key("effort"));
    // The agent itself went to the model, with no request for it: the effort left is dropped too.
    same.requested_options.insert("effort".into(), v0("high"));
    assert_eq!(run_initial(&mut same).1.events.len(), 1);
    assert!(same.requested_options.is_empty() && !same.initial_config_failed);
    // Another model was chosen meanwhile: the effort was the old one's.
    let mut chosen = ready_state_with(model_and_effort_options("model-a", "low", &["low"]));
    chosen
        .requested_options
        .insert("model".into(), v0("model-c"));
    keep_model_and_effort(&mut chosen, &previous);
    assert!(!chosen.requested_options.contains_key("effort"));
}
