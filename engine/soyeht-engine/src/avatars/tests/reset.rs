//! `pane.session.reset` on the avatar's pane (contract 19, section 6.1).

use super::*;
use crate::agents::{Changes, state::Phase, transcript};
use soyeht_protocol::{PaneState, PromptOrigin};

/// The avatar pane of a workspace with a session open, one message answered, a turn running and a
/// message waiting.
fn talking(rig: &mut Rig) -> String {
    let avatar = rig.avatar("Sabio");
    let workspace = rig.workspace("project");
    let bound = rig
        .assign(&workspace, &avatar.avatar_id, "0", json!({}))
        .unwrap();
    let pane = bound["paneId"].as_str().unwrap().to_owned();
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
    rig.core
        .commit_agent(saved, state, changes, None, json!({}))
        .unwrap();
    pane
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
    let mut rig = Rig::new();
    let pane = talking(&mut rig);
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
fn a_pane_that_is_not_ready_keeps_its_conversation() {
    let mut rig = Rig::new();
    let pane = talking(&mut rig);
    rig.core.agents.get_mut(&pane).unwrap().state.phase = Phase::NeedsLogin;
    assert_eq!(kind(&reset(&mut rig, &pane)), ErrorKind::PaneBusy);
    assert_ne!(transcript_of(&mut rig, &pane), json!([]));
}

#[test]
fn only_a_person_starts_the_conversation_over() {
    let mut rig = Rig::new();
    let pane = talking(&mut rig);
    rig.refuses_agent_and_chief(&[("pane.session.reset", json!({"paneId": pane}))]);
}
