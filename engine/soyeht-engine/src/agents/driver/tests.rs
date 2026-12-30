use super::*;
use crate::ports::testing::{FixedClock, MemoryStore};
use soyeht_protocol::{HarnessLaunch, PromptOrigin};

#[test]
fn rejected_permission_is_visible_without_echoing_native_payload() {
    let mut state = super::super::state::State::new(
        HarnessLaunch {
            id: "test".into(),
            name: "Test".into(),
            command: "/test".into(),
            args: Vec::new(),
            version: "1".into(),
            environment: None,
        },
        "digest".into(),
        None,
    )
    .unwrap();
    let mut changes = Changes::default();
    reject_question(
        "pane",
        &mut state,
        1,
        json!("native-id"),
        "session/request_permission",
        errors::invalid("Executable permission has no command to display"),
        &mut changes,
    )
    .unwrap();
    assert_eq!(changes.messages.len(), 1);
    assert_eq!(changes.messages[0].role, TranscriptRole::System);
    assert_eq!(changes.messages[0].kind, TranscriptKind::System);
    assert!(changes.messages[0].text.contains("no command to display"));
    assert!(changes.messages[0].text.contains("Nothing was approved"));
    assert_eq!(changes.events.len(), 1);
    assert_eq!(changes.events[0].0, "pane.update");
    assert_eq!(changes.events[0].1["kind"], "system_message");
    // The update names its text and that it is complete, as the contract requires.
    assert!(
        changes.events[0].1["text"]
            .as_str()
            .is_some_and(|text| text.contains("Nothing was approved"))
    );
    assert_eq!(changes.events[0].1["complete"], true);
    assert_eq!(changes.outgoing.len(), 1);
    assert!(matches!(
        &changes.outgoing[0],
        Message::Response { result: Err(error), .. } if error.code == -32602
    ));
}

#[test]
fn agent_session_rule_reads_requests_and_time_through_ports() {
    let store = MemoryStore::default();
    let mut state = super::super::idle::tests::ready_state();
    state
        .enqueue("do work".into(), PromptOrigin::Automatic, "fixed".into())
        .unwrap();
    state.draft_until_ms = 20_001;

    let (_, held) = next_prompt(&store, &FixedClock(20_000), "pane", 1, &mut state).unwrap();
    assert!(held.is_none());
    let (_, released) = next_prompt(&store, &FixedClock(20_001), "pane", 1, &mut state).unwrap();
    assert_eq!(released.unwrap().text, "do work");
}

/// Commits a request of the agent that the engine itself answers.
fn asked_by_the_agent(
    core: &mut Core,
    saved: crate::model::StoredPane,
    state: &State,
    method: &str,
    at: i64,
) {
    let receive = super::super::effects::receive;
    let changes = Changes {
        received: vec![receive(
            "agent",
            1,
            1,
            json!(1),
            method.into(),
            json!({}),
            at,
        )],
        ..Changes::default()
    };
    core.commit_agent(saved, state.clone(), changes, None, json!({}))
        .unwrap();
}

/// The work of a file request answers it, however long the disk takes: its time does not run out
/// under it, or the agent would be told a write failed that is then on the disk.
#[test]
fn a_file_request_does_not_expire_while_its_work_runs() {
    let (mut core, root) = crate::test_panes::core_with_workspace("workspace");
    crate::test_panes::insert_agent_pane(&mut core, &root, "agent", "workspace");
    let stored = &mut core.panes.get_mut("agent").unwrap().stored;
    stored.instance_id = Some("instance".into());
    stored.supervisor_id = Some("supervisor".into());
    let (saved, mut state) = (stored.clone(), core.agent_state("agent").unwrap());
    let method = super::super::effects::file_work::WRITE;
    let late = i64::from(i16::MIN);
    asked_by_the_agent(&mut core, saved, &state, method, late);

    let open = |core: &Core| core.store.agent_open_requests("agent").unwrap().len();
    let under_way = super::super::effects::file_work::UnderWay::since(core.now_ms());
    core.agents.get_mut("agent").unwrap().files_under_way = Some(under_way);
    core.decide_open_questions("agent", &mut state).unwrap();
    assert_eq!(open(&core), 1);
    core.agents.get_mut("agent").unwrap().files_under_way = None;
    core.decide_open_questions("agent", &mut state).unwrap();
    assert_eq!(open(&core), 0, "nothing works on it, so its time ran out");
    crate::test_paths::remove_after(core, root);
}

#[test]
fn start_next_prompt_shows_working_when_only_engine_requests_remain_open() {
    let (mut core, root) = crate::test_panes::core_with_agent(&[]);
    let mut saved = core.panes["agent"].stored.clone();
    let mut state = core.agent_state("agent").unwrap();
    state.session_id = Some("session".into());
    state.active = Some(crate::agents::state::tests::active_prompt("p1"));
    saved.pane.state = PaneState::WaitingForYou;
    saved.pane.phrase = "Waiting for your answer".into();
    let now = core.now_ms();
    asked_by_the_agent(&mut core, saved, &state, "terminal/wait_for_exit", now);

    core.start_next_prompt("agent", state).unwrap();
    assert_eq!(core.panes["agent"].stored.pane.state, PaneState::Working);
    crate::test_paths::remove_after(core, root);
}
