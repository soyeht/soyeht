//! The prompts of a task that still wait in its pane when a person moves the task away.

use super::*;
use crate::agents::{
    pending::UserOperation,
    state::{HarnessSwitchCheckpoint, State},
};
use soyeht_protocol::PromptOrigin::{Automatic, Human};

const PANE: &str = "pane-1";
/// The id of the first prompt of `A-1`, whose fixture is on its second attempt.
const FIRST: &str = "task:workspace-1:A-1:2";
const FEEDBACK: &str = "task-feedback:A-1:1";

/// `A-1` dispatched to `pane-1`, its first prompt in the queue with `others`, whose text is their id.
fn dispatched(others: &[(&str, PromptOrigin)]) -> (Core, std::path::PathBuf) {
    let (mut core, directory) = core_with_claimed_tasks(Vec::new());
    core.advance_task_dispatches().unwrap();
    change(&mut core, |state, _| {
        for (id, origin) in others {
            let (id, text) = ((*id).to_owned(), (*id).to_owned());
            state
                .enqueue_identified(id, text, origin.clone(), "now".into())
                .unwrap();
        }
    });
    assert!(ids(&core).contains(&FIRST.to_owned()));
    (core, directory)
}

fn change(core: &mut Core, change: impl FnOnce(&mut State, &mut crate::model::StoredPane)) {
    let mut saved = core.pane(PANE).unwrap().stored.clone();
    let mut state = core.agent_state(PANE).unwrap();
    change(&mut state, &mut saved);
    core.commit_agent(saved, state, Changes::default(), None, json!({}))
        .unwrap();
}

/// Starts a turn of the person's in the pane.
fn run_a_turn(state: &mut State, saved: &mut crate::model::StoredPane) {
    let mut turn = state.queue[0].clone();
    turn.prompt_id = "running".into();
    state.session_id = Some("native".into());
    state.active = Some(turn);
    saved.instance_id = Some("process".into());
    saved.supervisor_id = Some("answering".into());
    saved.pane.state = PaneState::Working;
}

/// The person moves `A-1` back to the list; the events of the pane's queue and turns, with the
/// prompt a turn was of.
fn move_away(core: &mut Core) -> Vec<(String, Value)> {
    let since = core.store.replay(0).unwrap().0;
    let to_do = json!({"workspaceId":WORKSPACE,"taskId":"A-1","state":"todo","reason":"not now"});
    take_back(core, method::TASK_MOVE, to_do);
    let told = [
        event::PANE_QUEUE_PAUSED,
        event::PANE_QUEUE_RESUMED,
        event::PANE_TURN_ENDED,
    ];
    let (_, events) = core.store.replay(since).unwrap();
    events
        .into_iter()
        .filter(|event| told.contains(&event.method.as_str()))
        .map(|event| (event.method, event.params["promptId"].clone()))
        .collect()
}

fn ids(core: &Core) -> Vec<String> {
    let queue = &core.agents.agent(PANE).state.queue;
    queue.iter().map(|item| item.prompt_id.clone()).collect()
}

#[test]
fn the_prompts_of_a_moved_task_end_as_cancelled_turns_and_the_others_stay() {
    let (mut core, directory) = dispatched(&[
        ("person", Human),
        (FEEDBACK, Automatic),
        ("task-feedback:A-10:1", Automatic),
        ("loop:one", Automatic),
    ]);

    let told = move_away(&mut core);

    assert_eq!(ids(&core), ["person", "task-feedback:A-10:1", "loop:one"]);
    let ended = |id: &str| (event::PANE_TURN_ENDED.to_owned(), json!(id));
    assert_eq!(told, [ended(FIRST), ended(FEEDBACK)]);
    let state = core.agent_state(PANE).unwrap();
    assert!(
        !state.queue_paused,
        "the person moved a task, not a message"
    );
    // As after a turn, so that the pane can start again for another task.
    assert!(state.has_finished_turn);
    let pane = &core.pane(PANE).unwrap().stored.pane;
    assert_eq!(pane.state, PaneState::Idle);
    assert_eq!(pane.phrase, "Agent turn ended");
    let said = core.store.agent_transcript(PANE, None, 50).unwrap().items;
    let said: Vec<&str> = said
        .iter()
        .map(|item| item.text.lines().next().unwrap_or_default())
        .collect();
    let notice = "Turn cancelled by the user.";
    assert_eq!(said, ["# Do the work", notice, FEEDBACK, notice]);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_turn_that_runs_is_cancelled_and_no_empty_queue_is_held() {
    let (mut core, directory) = dispatched(&[]);
    change(&mut core, run_a_turn);

    let told = move_away(&mut core);

    assert_eq!(told, [(event::PANE_TURN_ENDED.to_owned(), json!(FIRST))]);
    assert_eq!(ids(&core), [""; 0]);
    let state = core.agent_state(PANE).unwrap();
    assert!(state.cancel_at_ms.is_some());
    assert!(!state.queue_paused);
    let pane = &core.pane(PANE).unwrap().stored.pane;
    assert_eq!(pane.state, PaneState::Cancelling);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_prompt_the_package_of_a_switch_carried_does_not_come_back() {
    let (mut core, directory) = dispatched(&[("person", Human)]);
    change(&mut core, |state, saved| {
        run_a_turn(state, saved);
        state.carried = state.queue.drain(..).collect();
    });

    move_away(&mut core);

    let carried = core.agent_state(PANE).unwrap().carried;
    let carried: Vec<&str> = carried.iter().map(|item| item.prompt_id.as_str()).collect();
    assert_eq!(carried, ["person"]);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_queue_left_empty_is_given_back_unless_a_switch_holds_it() {
    let switch = HarnessSwitchCheckpoint {
        user: UserOperation {
            scope: "scope".into(),
            key: "key".into(),
        },
        from_harness: "test".into(),
        to_harness: "other".into(),
        to_name: "Other".into(),
        candidate_instance_key: "candidate-key".into(),
        previous_queue_paused: false,
        model: None,
        effort: None,
    };
    for held in [None, Some(switch)] {
        let (mut core, directory) = dispatched(&[]);
        let switching = held.is_some();
        change(&mut core, |state, _| {
            state.queue_paused = true;
            state.harness_switch = held;
        });

        let told = move_away(&mut core);

        assert_eq!(ids(&core), [""; 0]);
        assert_eq!(core.agent_state(PANE).unwrap().queue_paused, switching);
        let resumed = told
            .iter()
            .any(|(name, _)| name == event::PANE_QUEUE_RESUMED);
        assert_eq!(resumed, !switching);
        crate::test_paths::remove_after(core, directory);
    }
}

#[test]
fn a_held_queue_with_only_the_package_of_the_engine_left_is_given_back() {
    let (mut core, directory) = dispatched(&[("continuation:one", Automatic)]);
    change(&mut core, |state, _| state.queue_paused = true);

    let told = move_away(&mut core);

    assert_eq!(ids(&core), ["continuation:one"]);
    assert!(!core.agent_state(PANE).unwrap().queue_paused);
    let resumed = (event::PANE_QUEUE_RESUMED.to_owned(), json!(null));
    let ended = (event::PANE_TURN_ENDED.to_owned(), json!(FIRST));
    assert_eq!(told, [ended, resumed]);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_pane_that_asks_the_person_goes_on_asking() {
    let (mut core, directory) = dispatched(&[]);
    change(&mut core, |_, saved| {
        saved.pane.state = PaneState::WaitingForYou;
    });

    move_away(&mut core);

    let pane = &core.pane(PANE).unwrap().stored.pane;
    assert_eq!(pane.state, PaneState::WaitingForYou);
    crate::test_paths::remove_after(core, directory);
}
