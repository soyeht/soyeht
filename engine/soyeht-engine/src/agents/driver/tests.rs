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
    let request =
        super::super::effects::receive("agent", 1, 1, json!(1), method.into(), json!({}), late);
    let changes = Changes {
        received: vec![request],
        ..Changes::default()
    };
    core.commit_agent(saved, state.clone(), changes, None, json!({}))
        .unwrap();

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
