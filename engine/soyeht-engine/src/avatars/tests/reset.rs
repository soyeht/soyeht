//! `pane.session.reset` on the avatar's pane (contract 19, section 6.1).

use super::{
    project_pane::{project, started},
    *,
};
use crate::agents::{Changes, effects, state::Phase, transcript};
use crate::ports::StorePort;
use soyeht_protocol::{PaneState, PromptOrigin};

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

    assert_eq!(reset(&mut rig, &pane).unwrap()["paneId"], pane.as_str());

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

#[test]
fn a_sign_in_that_replaces_the_account_keeps_the_conversation() {
    let (mut rig, pane) = talking();
    // `pane.auth.start` on a signed-in pane: it stays ready while its sign-in terminal runs.
    rig.core.agents.get_mut(&pane).unwrap().state.login_pane_id = Some("sign-in".into());
    assert_eq!(kind(&reset(&mut rig, &pane)), ErrorKind::PaneBusy);
    assert_ne!(transcript_of(&mut rig, &pane), json!([]));
}

#[test]
fn a_pane_that_is_not_ready_keeps_its_conversation() {
    let (mut rig, pane) = talking();
    rig.core.agents.get_mut(&pane).unwrap().state.phase = Phase::NeedsLogin;
    assert_eq!(kind(&reset(&mut rig, &pane)), ErrorKind::PaneBusy);
    assert_ne!(transcript_of(&mut rig, &pane), json!([]));
}

#[test]
fn only_a_person_starts_the_conversation_over() {
    let (mut rig, pane) = talking();
    rig.refuses_agent_and_chief(&[("pane.session.reset", json!({"paneId": pane}))]);
}
