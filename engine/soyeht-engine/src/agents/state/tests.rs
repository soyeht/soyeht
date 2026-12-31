use super::*;
use soyeht_protocol::ErrorKind;
/// A store in a directory of its own; the test removes the directory when it is done.
pub(crate) fn scratch_store() -> (soyeht_store::database::Store, std::path::PathBuf) {
    let directory = std::env::temp_dir().join(format!("soyeht-agent-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&directory).unwrap();
    (
        soyeht_store::database::Store::open(&directory).unwrap(),
        directory,
    )
}

pub(crate) fn state() -> State {
    State::new(
        HarnessLaunch {
            id: "test".into(),
            name: "Test".into(),
            command: "/test".into(),
            args: vec![],
            version: "1".into(),
            environment: None,
        },
        "digest".into(),
        Some("default".into()),
    )
    .unwrap()
}

#[test]
fn full_queue_fits_the_snapshot_and_pages_preserve_every_prompt_byte() {
    let mut state = state();
    for _ in 0..64 {
        state
            .enqueue(
                "\0".repeat(limits::PROMPT_BYTES),
                PromptOrigin::Human,
                "now".into(),
            )
            .unwrap();
    }
    assert!(
        state
            .enqueue("overflow".into(), PromptOrigin::Human, "now".into())
            .is_err()
    );
    assert!(serde_json::to_vec(&state.public(0)).unwrap().len() < 65536);
    let mut cursor = None;
    let mut count = 0;
    loop {
        let page = state.queue_page(cursor.as_deref(), 64, 0).unwrap();
        assert!(serde_json::to_vec(&page).unwrap().len() <= limits::TRANSCRIPT_PAGE_BYTES);
        for item in page.items {
            assert_eq!(item.text, "\0".repeat(limits::PROMPT_BYTES));
            count += 1;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(count, 64);
    let cursor = state.queue_page(None, 1, 0).unwrap().next_cursor.unwrap();
    let first = state.queue[0].prompt_id.clone();
    state.remove(&first).unwrap();
    assert_eq!(
        errors::kind(&state.queue_page(Some(&cursor), 1, 0).unwrap_err()),
        ErrorKind::ResyncRequired
    );
    assert!(
        state
            .enqueue("🌍".repeat(16385), PromptOrigin::Human, "now".into())
            .is_err()
    );
}

#[test]
fn public_state_restores_an_in_progress_harness_switch() {
    let mut state = state();
    state.harness_switch = Some(HarnessSwitchCheckpoint {
        user: crate::agents::pending::UserOperation {
            scope: "person".into(),
            key: "switch-once".into(),
        },
        from_harness: "first".into(),
        to_harness: "second".into(),
        to_name: "Second".into(),
        candidate_instance_key: "candidate".into(),
        previous_queue_paused: false,
        model: None,
        effort: None,
    });

    let public = state.public(0);
    let switch = public.harness_switch.unwrap();
    assert_eq!(switch.from_harness, "first");
    assert_eq!(switch.to_harness, "second");
}

#[test]
fn checkpoints_from_before_native_modes_do_not_hold_the_queue() {
    for phase in ["NeedsLogin", "Faulted"] {
        let mut legacy = serde_json::to_value(state()).unwrap();
        legacy["phase"] = serde_json::json!(phase);
        legacy["requested_options"] = serde_json::json!({"permission": "ask"});
        legacy["initial_config_failed"] = serde_json::json!(true);
        legacy["permission"] = serde_json::json!("ask");
        legacy["yolo"] = serde_json::json!(false);

        let mut restored: State = serde_json::from_value(legacy).unwrap();

        assert!(restored.requested_options.is_empty(), "{phase}");
        restored.phase = Phase::Ready;
        let prompt = restored
            .enqueue("after upgrade".into(), PromptOrigin::Human, "now".into())
            .unwrap();
        let taken = restored.take_next(1, 0, false).unwrap().unwrap();
        assert_eq!(taken.prompt_id, prompt.prompt_id, "{phase}");
        assert!(restored.queue.is_empty(), "{phase}");
    }
}

#[test]
fn checkpoints_from_before_reviewer_isolation_keep_the_task_server_enabled() {
    let serialized = serde_json::to_value(state()).unwrap();
    let mut object = serialized.as_object().unwrap().clone();
    object.remove("mcp_enabled");

    let restored: State = serde_json::from_value(serde_json::Value::Object(object)).unwrap();

    assert!(restored.mcp_enabled);
}

#[test]
fn task_restart_keeps_binding_and_transcript_sequence_but_opens_a_fresh_session() {
    let mut prior = state();
    prior.session_id = Some("old-session".into());
    prior.next_message_seq = 17;
    let preset = TaskExecutor {
        workspace_default: false,
        harness: Some("task-harness".into()),
        model: Some("task-model".into()),
        effort: Some("high".into()),
        permission_mode: Some("acceptEdits".into()),
    };
    let launch = HarnessLaunch {
        id: "task-harness".into(),
        name: "Task harness".into(),
        command: "/task".into(),
        args: vec![],
        version: "2".into(),
        environment: None,
    };

    let restarted = prior
        .restart_for_task(launch, "task-digest".into(), &preset)
        .unwrap();

    assert_eq!(restarted.binding, prior.binding);
    assert_ne!(restarted.hook_binding, prior.hook_binding);
    assert_eq!(restarted.next_message_seq, 17);
    assert!(restarted.session_id.is_none());
    assert!(restarted.queue.is_empty());
    assert_eq!(restarted.mode.as_deref(), Some("acceptEdits"));
    assert_eq!(
        restarted.requested_options.get("model"),
        Some(&ConfigValue::V0("task-model".into()))
    );
}

#[test]
fn task_restart_keeps_waiting_messages_revision_and_retired_processes_behind_task_prompt() {
    let mut prior = state();
    prior
        .enqueue("from person".into(), PromptOrigin::Human, "now".into())
        .unwrap();
    prior
        .enqueue_identified(
            "agent-msg:1".into(),
            "from peer".into(),
            PromptOrigin::Automatic,
            "now".into(),
        )
        .unwrap();
    for id in [
        "loop:one",
        "task:workspace-1:WS-0:1",
        "task-feedback:WS-0:1",
    ] {
        prior
            .enqueue_identified(id.into(), id.into(), PromptOrigin::Automatic, "now".into())
            .unwrap();
    }
    prior.retired_processes.push(RetiredAgentProcess {
        instance_key: "old-key".into(),
        instance_id: "old-instance".into(),
        supervisor_id: "sup".into(),
    });
    let preset = TaskExecutor {
        workspace_default: false,
        harness: Some("test".into()),
        model: None,
        effort: None,
        permission_mode: None,
    };

    let mut restarted = prior
        .restart_for_task(prior.launch.clone(), "digest".into(), &preset)
        .unwrap();

    assert_eq!(restarted.queue.len(), 2);
    assert!(restarted.queue_revision > prior.queue_revision);
    assert_eq!(restarted.retired_processes.len(), 1);
    restarted
        .enqueue_identified(
            "task:workspace-1:WS-1:2".into(),
            "task prompt".into(),
            PromptOrigin::Automatic,
            "now".into(),
        )
        .unwrap();
    assert!(restarted.queue_revision > prior.queue_revision);
    assert_eq!(
        drain_ready(&mut restarted, 3),
        vec!["task prompt", "from person", "from peer"]
    );
}

fn drain_ready(state: &mut State, count: u32) -> Vec<String> {
    state.phase = Phase::Ready;
    state.requested_options.clear();
    (1..=count)
        .map(|generation| {
            let prompt = state.take_next(generation, 1, false).unwrap().unwrap();
            state.active = None;
            prompt.text
        })
        .collect()
}

#[test]
fn restored_queue_obeys_draft_priority_open_requests_and_serial_changes() {
    let mut state = state();
    state.phase = Phase::Ready;
    state.draft_until_ms = 1000;
    let automatic = state
        .enqueue("automatic".into(), PromptOrigin::Automatic, "now".into())
        .unwrap();
    assert!(state.take_next(1, 1, false).unwrap().is_none());
    let human = state
        .enqueue("human".into(), PromptOrigin::Human, "now".into())
        .unwrap();
    assert!(state.take_next(1, 1, false).unwrap().is_none());
    state.requested_options.clear(); // Native initial configuration completed.
    assert!(state.take_next(1, 1, true).unwrap().is_none());
    assert_eq!(
        state.take_next(1, 1, false).unwrap().unwrap().prompt_id,
        human.prompt_id
    );
    let mut restored: State = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    restored.queue = state.queue.clone(); // Hydrated separately from ordered queue rows.
    assert!(restored.take_next(1, 2000, false).unwrap().is_none());
    restored.active = None;
    assert_eq!(
        restored
            .take_next(2, 2000, false)
            .unwrap()
            .unwrap()
            .prompt_id,
        automatic.prompt_id
    );
    assert_eq!(restored.active.unwrap().generation, Some(2));
}

#[test]
fn feedback_is_queued_after_people_and_before_loop_ticks() {
    let mut state = state();
    state
        .enqueue_identified(
            "loop:one".into(),
            "pull work".into(),
            PromptOrigin::Automatic,
            "now".into(),
        )
        .unwrap();
    let person = state
        .enqueue("person".into(), PromptOrigin::Human, "now".into())
        .unwrap();
    state
        .enqueue_feedback("task-feedback:WS-1:1".into(), "fix CI".into(), "now".into())
        .unwrap();
    assert_eq!(
        state
            .queue
            .iter()
            .map(|item| item.prompt_id.as_str())
            .collect::<Vec<_>>(),
        vec![
            person.prompt_id.as_str(),
            "task-feedback:WS-1:1",
            "loop:one"
        ]
    );

    assert_eq!(
        drain_ready(&mut state, 3),
        vec!["person", "fix CI", "pull work"]
    );
}

#[test]
fn restored_queue_recovers_source_priority_without_changing_fifo_order() {
    let mut state = state();
    for (id, text, origin) in [
        ("loop:one", "loop one", PromptOrigin::Automatic),
        ("task-feedback:one", "feedback one", PromptOrigin::Automatic),
        ("person-one", "person one", PromptOrigin::Human),
        ("loop:two", "loop two", PromptOrigin::Automatic),
        ("task-feedback:two", "feedback two", PromptOrigin::Automatic),
        ("person-two", "person two", PromptOrigin::Human),
    ] {
        state.queue.push_back(PromptItem {
            prompt_id: id.into(),
            text: text.into(),
            origin,
            status: PromptStatus::Queued,
            queued_at: "now".into(),
            generation: None,
            attachments: None,
            agent_message: None,
        });
    }
    let restored = state.queue.drain(..).collect();
    state.restore_queue(restored);
    assert_eq!(
        state
            .queue
            .iter()
            .map(|item| item.prompt_id.as_str())
            .collect::<Vec<_>>(),
        vec![
            "person-one",
            "person-two",
            "task-feedback:one",
            "task-feedback:two",
            "loop:one",
            "loop:two"
        ]
    );
}

/// The prompt a pane works on.
pub(crate) fn active_prompt(id: &str) -> soyeht_protocol::PromptItem {
    soyeht_protocol::PromptItem {
        prompt_id: id.into(),
        text: "hello".into(),
        origin: soyeht_protocol::PromptOrigin::Human,
        status: soyeht_protocol::PromptStatus::Active,
        queued_at: "now".into(),
        generation: Some(1),
        attachments: None,
        agent_message: None,
    }
}

#[test]
fn harness_switch_holds_move_prompts_until_it_ends() {
    let mut state = state();
    state.phase = Phase::Ready;
    state.requested_options.clear();
    state
        .enqueue_identified(
            "continuation:move:continue:1".into(),
            "continue".into(),
            PromptOrigin::Automatic,
            "now".into(),
        )
        .unwrap();
    state.harness_switch = Some(crate::agents::switching::tests::checkpoint(true));
    for paused in [true, false] {
        state.queue_paused = paused;
        assert!(!state.move_prompt_waits());
        assert!(!state.queued_work());
        assert!(state.take_next(1, 1, false).unwrap().is_none());
    }
    state.queue_paused = true;
    state.harness_switch = None;
    assert!(state.move_prompt_waits());
    assert!(state.queued_work());
    let taken = state.take_next(1, 1, false).unwrap().unwrap();
    assert_eq!(taken.prompt_id, "continuation:move:continue:1");
    state.active = None;
    assert!(state.take_next(2, 2, false).unwrap().is_none());
}

#[test]
fn package_ahead_of_move_prompt_runs_while_paused_and_keeps_human_paused() {
    let mut state = state();
    state.phase = Phase::Ready;
    state.requested_options.clear();
    state.queue_paused = true;
    state.draft_until_ms = 100;
    state
        .enqueue("human".into(), PromptOrigin::Human, "now".into())
        .unwrap();
    for id in ["continuation:move:continue:1", "continuation:pkg"] {
        state
            .enqueue_identified(id.into(), id.into(), PromptOrigin::Automatic, "now".into())
            .unwrap();
    }

    for expected in ["continuation:pkg", "continuation:move:continue:1"] {
        assert!(state.move_prompt_waits());
        assert!(state.queued_work());
        assert_eq!(state.held_until(1), Some(100));
        assert!(state.take_next(1, 1, false).unwrap().is_none());
        let taken = state.take_next(1, 200, false).unwrap().unwrap();
        assert_eq!(taken.prompt_id, expected);
        state.active = None;
    }

    assert!(!state.move_prompt_waits());
    assert!(!state.queued_work());
    assert_eq!(state.held_until(1), None);
    assert!(state.take_next(2, 200, false).unwrap().is_none());

    state
        .enqueue_identified(
            "continuation:alone".into(),
            "pkg".into(),
            PromptOrigin::Automatic,
            "now".into(),
        )
        .unwrap();
    assert!(!state.move_prompt_waits());
    assert!(!state.queued_work());
    assert!(state.take_next(3, 200, false).unwrap().is_none());
}

#[test]
fn queue_page_always_returns_at_least_one_oversized_item() {
    let mut state = state();
    state.queue.push_back(PromptItem {
        prompt_id: "huge".into(),
        text: "a".repeat(limits::TRANSCRIPT_PAGE_BYTES),
        origin: PromptOrigin::Human,
        status: PromptStatus::Queued,
        queued_at: "now".into(),
        generation: None,
        attachments: None,
        agent_message: None,
    });
    state
        .enqueue("next".into(), PromptOrigin::Human, "now".into())
        .unwrap();

    let first = state.queue_page(None, 64, 0).unwrap();
    assert_eq!(first.items.len(), 1);
    assert_eq!(first.items[0].prompt_id, "huge");
    assert!(first.next_cursor.is_some());

    let second = state
        .queue_page(first.next_cursor.as_deref(), 64, 0)
        .unwrap();
    assert_eq!(second.items.len(), 1);
    assert_eq!(second.items[0].text, "next");
    assert!(second.next_cursor.is_none());
}
