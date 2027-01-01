use super::*;
use crate::agents::state::tests::{active_prompt, state};
use soyeht_protocol::{ConfigValue, PaneMode, PromptOrigin};

fn offering(methods: Value) -> State {
    let mut state = state();
    state.initialized =
        Some(Initialization::parse(&json!({"protocolVersion":1,"authMethods":methods})).unwrap());
    state
}

fn pane() -> StoredPane {
    let pane = crate::test_panes::pane("p", "w", PaneMode::Agent, "/tmp");
    StoredPane {
        pane,
        closed: false,
        instance_key: "key".into(),
        instance_id: None,
        supervisor_id: None,
        sequence_base: 0,
    }
}

#[test]
fn a_refused_reauthentication_forgets_the_harness_sign_in_and_asks_for_sign_in() {
    let mut state = offering(json!([{"id":"login","name":"Login"}]));
    let mut changes = Changes::default();
    refuse_reauthentication(&mut state, &mut pane(), &mut changes).unwrap();
    assert_eq!(
        changes.sign_in,
        Some(SignInChange::forget(&state.launch.id))
    );
    assert_eq!(state.phase, Phase::NeedsLogin);
}

#[test]
fn a_refused_authenticate_forgets_the_harness_sign_in_and_an_accepted_one_keeps_it() {
    let refused = soyeht_acp::RpcError {
        code: -32000,
        message: "Authentication required".into(),
        data: None,
    };
    let mut state = offering(json!([{"id":"login","name":"Login"}]));
    let mut accepted = Changes::default();
    auth_response(&mut state, &pane(), &mut accepted, Ok(json!({}))).unwrap();
    assert_eq!(accepted.sign_in, None);
    let mut rejected = Changes::default();
    auth_response(&mut state, &pane(), &mut rejected, Err(refused)).unwrap();
    assert_eq!(
        rejected.sign_in,
        Some(SignInChange::forget(&state.launch.id))
    );
}

/// An agent whose `session/new` is open and has held an update, over a store of its own.
fn opening_with_a_held_update() -> (soyeht_store::database::Store, std::path::PathBuf, State) {
    let (store, directory) = crate::agents::state::tests::scratch_store();
    let mut state = offering(json!([]));
    state.mcp_enabled = false;
    state.held_updates.push(json!({"sessionId":"old"}));
    state.held_overflowed = true;
    (store, directory, state)
}

#[test]
fn a_new_open_forgets_the_updates_held_for_the_last_one() {
    let (store, directory, mut state) = opening_with_a_held_update();
    let runtime = Runtime {
        data_directory: &directory,
        now_ms: 0,
        timestamp: "now",
    };
    open(
        &store,
        &runtime,
        &mut state,
        &pane(),
        &mut Changes::default(),
    )
    .unwrap();
    assert_eq!(state.phase, Phase::Opening);
    assert!(state.held_updates.is_empty() && !state.held_overflowed);
    crate::test_paths::remove_after(store, &directory);
}

#[test]
fn an_error_to_session_new_forgets_the_updates_held_for_it() {
    let (store, directory, mut state) = opening_with_a_held_update();
    state.phase = Phase::Opening;
    let runtime = Runtime {
        data_directory: &directory,
        now_ms: 0,
        timestamp: "now",
    };
    let refused = soyeht_acp::RpcError {
        code: -32603,
        message: "Could not start".into(),
        data: None,
    };
    let result = session_response(
        &store,
        &runtime,
        &mut state,
        &mut pane(),
        &Purpose::Open,
        &mut Changes::default(),
        Err(refused),
    );
    assert!(result.is_err());
    assert!(state.held_updates.is_empty());
    crate::test_paths::remove_after(store, &directory);
}

#[test]
fn the_session_of_a_probe_leaves_the_choices_of_the_pane_alone() {
    let mut state = offering(json!([]));
    state.options = Options::from_response(&json!({"modes": {"currentModeId": "plan",
        "availableModes": [{"id": "plan", "name": "Plan"}]}}))
    .unwrap();
    let chosen = state.options.values.clone();
    let named = Ok(json!({"sessionId": "probe"}));
    probe::probe_new_response(&mut state, &mut pane(), &mut Changes::default(), named, 0).unwrap();
    assert_eq!(state.options.values, chosen);
}

#[test]
fn a_stop_reason_the_engine_does_not_know_is_refused_not_passed_on() {
    assert_eq!(
        decode_stop_reason(&json!({"stopReason":"end_turn"})).unwrap(),
        TurnStopReason::EndTurn
    );
    // The ACP layer already names only the reasons it recognises; a reason it let through that the
    // contract lacks is refused here, as an internal error.
    assert!(decode_stop_reason(&json!({"stopReason":"stop_everything"})).is_err());
    assert!(
        serde_json::from_value::<TurnStopReason>(Value::String("stop_everything".into())).is_err()
    );
}

/// Queued prompts a switch gave its new agent, in a turn that ended without an answer (an error of
/// the agent, or its process lost): their rows are written, and the notice of a sign-in is not.
fn returned(texts: &[&str]) -> State {
    let mut state = offering(json!([{"id":"login","name":"Login"}]));
    let ids: Vec<String> = texts
        .iter()
        .map(|text| {
            state
                .enqueue((*text).into(), PromptOrigin::Human, "now".into())
                .unwrap()
                .prompt_id
        })
        .collect();
    state.carry(&ids).unwrap();
    let mut changes = Changes::default();
    crate::agents::carried::record(&mut state, 1, &mut changes).unwrap();
    crate::agents::carried::settle("p", &mut state, &TurnStopReason::Error, 0, &mut changes)
        .unwrap();
    assert_eq!(changes.messages.len(), texts.len());
    state
}

#[test]
fn a_returned_prompt_that_waits_for_sign_in_gets_the_notice_once_and_no_second_row() {
    let mut state = returned(&["first", "second"]);
    let mut changes = Changes::default();
    // The agent asks again each time it is started before the person has signed in.
    for _ in 0..2 {
        needs_login(&mut state, &mut pane(), &mut changes).unwrap();
    }
    let written: Vec<_> = changes.messages.iter().map(|m| m.text.as_str()).collect();
    assert_eq!(written, [crate::agents::sign_in::WAITING_NOTICE]);

    // With none of them left in the queue there is nothing to explain.
    let mut state = returned(&["removed"]);
    let id = state.queue[0].prompt_id.clone();
    assert!(state.remove(&id).unwrap());
    let mut changes = Changes::default();
    needs_login(&mut state, &mut pane(), &mut changes).unwrap();
    assert!(changes.messages.is_empty());
}

fn rpc_error(message: &str, data: Option<Value>) -> soyeht_acp::RpcError {
    soyeht_acp::RpcError {
        code: -32603,
        message: message.into(),
        data,
    }
}

#[test]
fn rpc_errors_use_their_cause_in_prompt_auth_and_logout_responses() {
    let (store, directory) = crate::agents::state::tests::scratch_store();
    let mut state = offering(json!([{"id": "login", "name": "Login"}]));
    state.options = Options::from_response(&json!({"configOptions": [{
        "id": "model",
        "name": "Model",
        "category": "model",
        "type": "select",
        "currentValue": "model-a",
        "options": [{"value": "model-a", "name": "Model A"}]
    }]}))
    .unwrap();

    state.active = Some(active_prompt("p1"));
    let refusal = rpc_error(
        "Internal error",
        Some(json!({
            "details": "Your coding plan package has expired and is temporarily unavailable"
        })),
    );
    let mut changes = Changes::default();
    prompt_response(
        &store,
        &mut state,
        &mut pane(),
        "p1",
        &mut changes,
        Err(refusal),
        (0, "now"),
    )
    .unwrap();
    assert_eq!(
        changes.model_refusal.as_ref().map(|r| r.model_id.as_str()),
        Some("model-a")
    );
    assert!(
        changes.messages[0]
            .text
            .contains("Your coding plan package has expired")
    );

    state.active = Some(active_prompt("p2"));
    let mut bare_changes = Changes::default();
    let bare = rpc_error("Internal error", None);
    prompt_response(
        &store,
        &mut state,
        &mut pane(),
        "p2",
        &mut bare_changes,
        Err(bare),
        (0, "now"),
    )
    .unwrap();
    assert_eq!(bare_changes.messages[0].text, "Agent error: Internal error");

    let mut auth_changes = Changes::default();
    let auth_err = rpc_error("Internal error", Some(json!({"details": "Token expired"})));
    auth_response(&mut state, &pane(), &mut auth_changes, Err(auth_err)).unwrap();
    assert_eq!(
        auth_changes.events[0].1["reason"],
        "Internal error: Token expired"
    );

    let mut outgoing = Changes::default();
    call(
        &mut state,
        &mut outgoing,
        "logout",
        json!({}),
        &Purpose::Logout,
        0,
    )
    .unwrap();
    let Message::Request { id, .. } = outgoing.outgoing.remove(0) else {
        panic!("expected logout request");
    };
    let logout_err = rpc_error("Internal error", Some(json!({"errorKind": "rate_limited"})));
    let runtime = Runtime {
        data_directory: &directory,
        now_ms: 0,
        timestamp: "now",
    };
    let mut logout_changes = Changes::default();
    let reply = Message::Response {
        id,
        result: Err(logout_err),
    };
    response(
        &store,
        &runtime,
        &mut state,
        &mut pane(),
        reply,
        &mut logout_changes,
    )
    .unwrap();
    assert_eq!(
        logout_changes.events[0].1["reason"],
        "Signing out failed: Internal error: rate_limited"
    );
    crate::test_paths::remove_after(store, &directory);
}

/// The queued options of a new session that offers `model-old`, `model-new` and only a low effort,
/// after one with the old model and a high effort was lost while `waiting` waited.
fn requested_after_a_loss(waiting: &[(&str, &str)]) -> Vec<(String, ConfigValue)> {
    let select = |id: &str, category: &str, values: &[&str]| {
        let choices: Vec<_> = values
            .iter()
            .map(|value| json!({"value": value, "name": value}))
            .collect();
        json!({"id": id, "name": id, "category": category, "type": "select",
            "currentValue": values[0], "options": choices})
    };
    let (store, directory) = crate::agents::state::tests::scratch_store();
    let mut state = offering(json!([]));
    state.session_id = Some("lost-session".into());
    state.options = Options::from_response(&json!({"configOptions": [
        select("model", "model", &["model-old", "model-new"]),
        select("thought", "thought_level", &["high", "low"]),
    ]}))
    .unwrap();
    for (key, value) in waiting {
        let value = ConfigValue::V0((*value).into());
        state.requested_options.insert((*key).into(), value);
    }
    let (mut saved, mut changes) = (pane(), Changes::default());
    let reason = "session missing".into();
    record_lost(&store, "now", &mut state, &saved, &mut changes, reason).unwrap();
    let answer = json!({"sessionId": "fresh-session", "configOptions": [
        select("model", "model", &["model-new", "model-old"]),
        select("thought", "thought_level", &["low"]),
    ]});
    let opened = &Purpose::Open;
    session_opened(
        &store,
        &mut state,
        &mut saved,
        opened,
        &mut changes,
        &answer,
    )
    .unwrap();
    assert_eq!(state.phase, Phase::Ready);
    crate::test_paths::remove_after(store, &directory);
    state.requested_options.into_iter().collect()
}

#[test]
fn a_new_session_is_asked_for_the_lost_ones_model_and_effort_when_it_offers_them() {
    let model = |name: &str| vec![("model".to_owned(), ConfigValue::V0(name.into()))];
    // The model in use offers no high effort; the lost session's model, asked for first, did.
    let mut both = model("model-old");
    both.insert(0, ("effort".to_owned(), ConfigValue::V0("high".into())));
    assert_eq!(requested_after_a_loss(&[]), both);
    assert_eq!(
        requested_after_a_loss(&[("model", "model-new")]),
        model("model-new"),
        "what the person asked last wins"
    );
}

#[test]
fn session_load_disconnects_unfinished_replayed_subagents() {
    use crate::agents::subagents::{self, Scope, Spawn};
    use crate::test_panes::{core_with_workspace, insert_agent_pane};
    use soyeht_acp::subagents::Spawned;
    use soyeht_protocol::SubagentStatus;

    let (mut core, directory) = core_with_workspace("w");
    insert_agent_pane(&mut core, &directory, "p", "w");
    let mut saved = core.pane("p").unwrap().stored.clone();
    let mut state = offering(json!([]));
    state.session_id = Some("s1".into());
    state.phase = Phase::Loading;

    let mut spawn_changes = Changes {
        replay_messages: true,
        ..Changes::default()
    };
    let spawned = Spawned {
        session_id: "replayed-child".into(),
        name: "Helper".into(),
        task: "Check".into(),
    };
    let spawn = Spawn {
        owner: Scope::Parent,
        timestamp: None,
    };
    subagents::spawned(
        &core.store,
        "p",
        saved.pane.generation,
        &mut state,
        spawned,
        spawn,
        &mut spawn_changes,
    )
    .unwrap();
    core.commit_agent(saved.clone(), state.clone(), spawn_changes, None, json!({}))
        .unwrap();
    assert!(subagents::any_running(&state));

    let mut load_changes = Changes::default();
    session_opened(
        &core.store,
        &mut state,
        &mut saved,
        &Purpose::Load,
        &mut load_changes,
        &json!({}),
    )
    .unwrap();
    assert!(!subagents::any_running(&state));
    core.commit_agent(saved, state, load_changes, None, json!({}))
        .unwrap();
    let items = core.store.agent_transcript("p", None, 20).unwrap().items;
    let row = items
        .iter()
        .find(|item| {
            item.subagent
                .as_ref()
                .is_some_and(|r| r.subagent_id == "replayed-child")
        })
        .expect("replayed subagent row");
    assert!(row.complete);
    assert_eq!(
        row.subagent.as_ref().unwrap().status,
        SubagentStatus::Disconnected
    );
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn in_flight_set_mode_response_succeeds_after_config_option_update_switches_route() {
    use crate::agents::configuration::{self, ChangeRequest};
    use soyeht_acp::config::Route;

    let (store, directory) = crate::agents::state::tests::scratch_store();
    let mut state = offering(json!([]));
    state.phase = Phase::Ready;
    state.session_id = Some("s1".into());
    state.options = Options::from_response(&json!({"modes": {
        "currentModeId": "ask",
        "availableModes": [{"id": "ask", "name": "Ask"}, {"id": "all", "name": "Allow"}]
    }}))
    .unwrap();
    let mut begin_changes = Changes::default();
    let request = ChangeRequest {
        config: "mode",
        value: ConfigValue::V0("all".into()),
        user: None,
        started_at: "now".into(),
        now_ms: 0,
    };
    configuration::begin(&mut state, "p", request, &mut begin_changes).unwrap();
    let Message::Request { id, method, .. } = begin_changes.outgoing.remove(0) else {
        panic!("expected mode request");
    };
    assert_eq!(method, "session/set_mode");

    let native = Options::from_response(&json!({"configOptions": [{
        "id": "permissions", "name": "Mode", "category": "mode", "type": "select",
        "currentValue": "ask",
        "options": [{"value": "ask", "name": "Ask"}, {"value": "all", "name": "Allow"}]
    }]}))
    .unwrap();
    configuration::agent_changed(&mut state, native).unwrap();
    assert_eq!(
        state.options.route("permissions"),
        Some(&Route::ConfigOption)
    );

    let runtime = Runtime {
        data_directory: &directory,
        now_ms: 0,
        timestamp: "now",
    };
    let reply = Message::Response {
        id,
        result: Ok(json!({})),
    };
    let mut changes = Changes::default();
    response(
        &store,
        &runtime,
        &mut state,
        &mut pane(),
        reply,
        &mut changes,
    )
    .unwrap();
    assert_eq!(state.options.current_mode(), Some("all"));
    assert_eq!(state.mode.as_deref(), Some("all"));
    assert!(state.operation.is_none());
    crate::test_paths::remove_after(store, &directory);
}
