//! `pane.session.reset` on the avatar's pane (contract 19, section 6.1).

use super::{
    project_pane::{project, started},
    *,
};
use crate::agents::{
    Changes, effects,
    state::{Phase, State},
    transcript,
};
use crate::ports::StorePort;
use soyeht_protocol::{PaneState, PromptOrigin, event as event_name};

/// The avatar pane of a workspace with a session open, one message answered, a turn running and a
/// message waiting.
fn talking() -> (Rig, String) {
    let (mut rig, avatar, workspace) = project();
    let pane = started(&mut rig, &workspace, &avatar);
    let mut state = rig.core.agent_state(&pane).unwrap();
    state.phase = Phase::Ready;
    state.session_id = Some("native-1".into());
    state.has_finished_turn = true;
    for text in ["old question", "waiting question"] {
        state
            .enqueue(
                text.into(),
                PromptOrigin::Human,
                "2026-01-01T00:00:00Z".into(),
            )
            .unwrap();
    }
    let running = state.queue.pop_front().unwrap();
    let mut changes = Changes::default();
    transcript::user_prompt(&mut state, 1, &running, &mut changes).unwrap();
    state.active = Some(running);
    let mut saved = rig.core.panes[&pane].stored.clone();
    saved.pane.state = PaneState::Working;
    saved.instance_id = Some("process-1".into());
    saved.supervisor_id = Some("supervisor-1".into());
    rig.core
        .commit_agent(saved, state, changes, None, json!({}))
        .unwrap();
    (rig, pane)
}

/// Leaves a request of the running turn open, as the agent's process asked it.
fn asked(rig: &mut Rig, pane: &str, method: &str) {
    let saved = rig.core.panes[pane].stored.clone();
    let state = rig.core.agent_state(pane).unwrap();
    let mut request = effects::receive(
        pane,
        saved.pane.generation,
        1,
        json!(1),
        method.into(),
        json!({}),
        rig.core.now_ms(),
    );
    request.public = json!({"paneId": pane, "requestId": request.request_id, "options": []});
    let changes = Changes {
        received: vec![request],
        ..Changes::default()
    };
    rig.core
        .commit_agent(saved, state, changes, None, json!({}))
        .unwrap();
}

fn reset(rig: &mut Rig, pane: &str) -> Result<Value> {
    rig.call("pane.session.reset", json!({"paneId": pane}))
}

fn transcript_of(rig: &mut Rig, pane: &str) -> Value {
    rig.call("pane.transcript", json!({"paneId": pane}))
        .unwrap()["items"]
        .clone()
}

#[test]
fn starting_the_conversation_over_drops_the_turn_the_queue_and_the_transcript() {
    let (mut rig, pane) = talking();
    let before = rig.core.panes[&pane].stored.clone();
    assert_ne!(transcript_of(&mut rig, &pane), json!([]));
    let (since, _) = rig.core.store.replay(0).unwrap();

    assert_eq!(reset(&mut rig, &pane).unwrap()["paneId"], pane.as_str());

    let (_, events) = rig.core.store.replay(since).unwrap();
    let published = events
        .iter()
        .find(|event| event.method == event_name::PANE_SESSION_RESET)
        .expect("the reset is published");
    assert_eq!(published.params["paneId"], pane.as_str());
    assert_eq!(published.params["generation"], before.pane.generation + 1);
    // That it ends in the reset's own commit is the failed reset's test: nothing earlier ends it.
    let methods: Vec<&str> = events.iter().map(|event| event.method.as_str()).collect();
    let at = |name| methods.iter().position(|method| *method == name);
    let ended = at(event_name::PANE_TURN_ENDED).expect("the running turn ends");
    let started_over = at(event_name::PANE_SESSION_RESET).unwrap();
    assert!(ended < started_over);
    assert_eq!(events[ended].params["stopReason"], "cancelled");

    assert_eq!(transcript_of(&mut rig, &pane), json!([]));
    let state = rig.core.agent_state(&pane).unwrap();
    assert!(state.active.is_none());
    assert!(state.queue.is_empty());
    assert_eq!(state.session_id, None);
    assert!(!state.has_finished_turn);
    assert!(state.avatar);
    let after = &rig.core.panes[&pane].stored;
    assert_eq!(after.pane.generation, before.pane.generation + 1);
    assert_ne!(after.instance_key, before.instance_key);
    assert_eq!(after.pane.name, before.pane.name);
}

#[test]
fn a_reset_decides_what_the_turn_had_open() {
    for method in ["session/request_permission", "terminal/wait_for_exit"] {
        let (mut rig, pane) = talking();
        asked(&mut rig, &pane, method);
        let generation = rig.core.panes[&pane].stored.pane.generation;

        reset(&mut rig, &pane).unwrap_or_else(|error| panic!("{method}: {error}"));

        assert_eq!(rig.core.store.agent_open_requests(&pane).unwrap(), []);
        assert_eq!(transcript_of(&mut rig, &pane), json!([]), "{method}");
        let after = &rig.core.panes[&pane].stored.pane;
        assert_eq!(after.generation, generation + 1, "{method}");
    }
}

/// The engine stops between the two commits of a reset, or the second one fails.
#[test]
fn a_reset_that_fails_after_the_decisions_leaves_the_turn_running() {
    let (mut rig, pane) = talking();
    // The last generation there is: what follows the decisions cannot give the next process one.
    let mut saved = rig.core.panes[&pane].stored.clone();
    saved.pane.generation = u32::MAX;
    saved.pane.state = PaneState::WaitingForYou;
    let state = rig.core.agent_state(&pane).unwrap();
    rig.core
        .commit_agent(saved, state, Changes::default(), None, json!({}))
        .unwrap();
    asked(&mut rig, &pane, "session/request_permission");
    let said = transcript_of(&mut rig, &pane);
    let (since, _) = rig.core.store.replay(0).unwrap();

    reset(&mut rig, &pane).expect_err("there is no next generation");

    assert_eq!(rig.core.store.agent_open_requests(&pane).unwrap(), []);
    assert!(rig.core.agent_state(&pane).unwrap().active.is_some());
    assert_eq!(rig.core.panes[&pane].stored.pane.state, PaneState::Working);
    assert_eq!(transcript_of(&mut rig, &pane), said);
    let (_, events) = rig.core.store.replay(since).unwrap();
    assert!(
        events
            .iter()
            .all(|event| event.method != event_name::PANE_TURN_ENDED)
    );
}

#[test]
fn a_pane_that_is_not_ready_keeps_its_conversation() {
    // The second is `pane.auth.start` on a signed-in pane: ready while its sign-in terminal runs.
    type Case = (&'static str, fn(&mut State));
    let not_ready: [Case; 2] = [
        ("a sign-in is needed", |state| {
            state.phase = Phase::NeedsLogin
        }),
        ("a sign-in replaces the account", |state| {
            state.login_pane_id = Some("sign-in".into())
        }),
    ];
    for (case, make_it_so) in not_ready {
        let (mut rig, pane) = talking();
        make_it_so(&mut rig.core.agents.get_mut(&pane).unwrap().state);
        assert_eq!(kind(&reset(&mut rig, &pane)), ErrorKind::PaneBusy, "{case}");
        assert_ne!(transcript_of(&mut rig, &pane), json!([]), "{case}");
    }
}

#[test]
fn only_a_person_starts_the_conversation_over() {
    let (mut rig, pane) = talking();
    rig.refuses_agent_and_chief(&[("pane.session.reset", json!({"paneId": pane}))]);
}
