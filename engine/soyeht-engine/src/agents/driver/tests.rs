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

#[test]
fn batched_tool_call_is_visible_to_permission_in_same_batch() {
    let tool_update = |id, raw_input| {
        json!({
            "jsonrpc": "2.0",
            "method": soyeht_acp::session::UPDATE,
            "params": {
                "sessionId": "session",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": id,
                    "title": "mcp.soyeht-workspace.message_agent",
                    "kind": "execute",
                    "status": "in_progress",
                    "rawInput": raw_input,
                }
            }
        })
    };
    let ask = |id: u64, tool_id| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "session/request_permission",
            "params": {
                "sessionId": "session",
                "toolCall": {"toolCallId": tool_id, "kind": "execute", "status": "pending"},
                "options": [{"optionId": "allow_once", "kind": "allow_once", "name": "Allow"}],
            }
        })
    };
    let mcp = json!({
        "server": "soyeht-workspace",
        "tool": "message_agent",
        "arguments": {"text": "hello"},
    });
    let batch = [
        tool_update("exec-1", mcp),
        ask(2, "exec-1"),
        tool_update("exec-2", json!({})),
        ask(4, "exec-2"),
        ask(5, "exec-1"),
    ]
    .iter()
    .map(|line| format!("{line}\n"))
    .collect::<String>();
    let (mut core, root) = working_agent_pane(None);

    let len = batch.len() as u64;
    let output = soyeht_ptyd::wire::Output {
        from_seq: 0,
        next_seq: len,
        end_seq: len,
        exited: false,
        gap: None,
        bytes: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &batch),
    };
    core.append_agent_output("agent", &output, 0).unwrap();
    core.decode_agent_log("agent").unwrap();
    let open = core.store.agent_open_requests("agent").unwrap();
    assert_eq!(open.len(), 2);
    for request in &open {
        assert_eq!(
            request.public["title"],
            "Use soyeht-workspace · message_agent"
        );
        assert_eq!(
            request.public["presentation"]["toolArguments"],
            json!([{"name": "text", "value": "hello"}])
        );
    }
    assert_eq!(
        core.panes["agent"].stored.pane.state,
        PaneState::WaitingForYou
    );
    let blocked = (1..=10).any(|seq| {
        transcript::message(&core.store, &Earlier::default(), "agent", seq)
            .unwrap()
            .is_some_and(|item| {
                item.role == TranscriptRole::System
                    && item.text.contains("no command to display")
                    && item.text.contains("Nothing was approved")
            })
    });
    assert!(blocked);
    crate::test_paths::remove_after(core, root);
}

struct AwakeClock(i64, i64);

impl Clock for AwakeClock {
    fn now_ms(&self) -> i64 {
        self.0
    }

    fn uptime_ms(&self) -> i64 {
        self.1
    }
}

fn working_agent_pane(silent_since_ms: Option<i64>) -> (Core, std::path::PathBuf) {
    let (mut core, root) = crate::test_panes::core_with_agent(&[]);
    let mut saved = core.panes["agent"].stored.clone();
    let mut state = core.agent_state("agent").unwrap();
    state.phase = Phase::Ready;
    state.session_id = Some("session".into());
    state.active = Some(crate::agents::state::tests::active_prompt("p1"));
    if let Some(at) = silent_since_ms {
        state.active_output_observed = false;
        state.active_silent_since_ms = Some(at);
    }
    saved.pane.state = PaneState::Working;
    core.commit_agent(saved, state, Changes::default(), None, json!({}))
        .unwrap();
    (core, root)
}

#[test]
fn no_signal_waits_on_awake_time_across_computer_sleep() {
    let limit = soyeht_protocol::limits::NO_SIGNAL_SEC as i64 * 1000;
    let (mut core, root) = working_agent_pane(Some(1_000_000));
    core.clock = Arc::new(AwakeClock(1_000_000, 50));
    core.check_agent_deadlines("agent").unwrap();
    assert_eq!(core.panes["agent"].stored.pane.state, PaneState::Working);

    core.clock = Arc::new(AwakeClock(1_000_000 + limit + 60_000, 150));
    core.check_agent_deadlines("agent").unwrap();
    assert_eq!(
        core.panes["agent"].stored.pane.state,
        PaneState::Working,
        "computer sleep must not trip NoSignal"
    );

    core.clock = Arc::new(AwakeClock(1_000_000 + limit + 60_000, 50 + limit));
    core.check_agent_deadlines("agent").unwrap();
    assert_eq!(core.panes["agent"].stored.pane.state, PaneState::NoSignal);

    // The turn speaks; a later silence with the same stamp is a new one.
    let hear = |core: &mut Core, heard: bool| {
        let mut state = core.agent_state("agent").unwrap();
        let mut saved = core.panes["agent"].stored.clone();
        state.active_output_observed = heard;
        saved.pane.state = PaneState::Working;
        core.commit_agent(saved, state, Changes::default(), None, json!({}))
            .unwrap();
        core.check_agent_deadlines("agent").unwrap();
        core.panes["agent"].stored.pane.state.clone()
    };
    core.clock = Arc::new(AwakeClock(1_000_000, 50 + limit));
    assert_eq!(hear(&mut core, true), PaneState::Working);
    assert_eq!(hear(&mut core, false), PaneState::Working);
    crate::test_paths::remove_after(core, root);
}

fn pane_in_no_signal() -> (Core, std::path::PathBuf) {
    let (mut core, root) = working_agent_pane(Some(1_000_000));
    core.clock = Arc::new(AwakeClock(1_000_000, 50));
    core.check_agent_deadlines("agent").unwrap();
    let limit = soyeht_protocol::limits::NO_SIGNAL_SEC as i64 * 1000;
    core.clock = Arc::new(AwakeClock(1_000_000 + limit, 50 + limit));
    core.check_agent_deadlines("agent").unwrap();
    assert_eq!(core.panes["agent"].stored.pane.state, PaneState::NoSignal);
    (core, root)
}

#[test]
fn leaving_no_signal_clears_its_attention_on_cancel_stop_and_recovery() {
    let has_no_signal = |core: &mut Core| {
        core.store
            .snapshot()
            .unwrap()
            .sections
            .iter()
            .any(|(name, value)| {
                name == "attention"
                    && value.as_array().is_some_and(|items| {
                        items
                            .iter()
                            .any(|item| item["attentionId"] == "agent:no-signal")
                    })
            })
    };

    // Cancel transitions NoSignal -> Cancelling and drops agent:no-signal.
    let (mut core, root) = pane_in_no_signal();
    assert!(has_no_signal(&mut core));
    let mut state = core.agent_state("agent").unwrap();
    let mut saved = core.panes["agent"].stored.clone();
    let mut changes = Changes::default();
    let now = core.now_ms();
    let ts = core.timestamp();
    super::super::methods::cancel(
        &core.store,
        "agent",
        &mut state,
        &mut saved,
        &mut changes,
        now,
        &ts,
    )
    .unwrap();
    core.commit_agent(saved, state, changes, None, json!({}))
        .unwrap();
    assert_eq!(core.panes["agent"].stored.pane.state, PaneState::Cancelling);
    assert!(!has_no_signal(&mut core));
    crate::test_paths::remove_after(core, root);

    // Stopping a silent pane transitions NoSignal -> Dead and drops agent:no-signal.
    let (mut core, root) = pane_in_no_signal();
    assert!(has_no_signal(&mut core));
    core.fail_agent("agent", "Agent process exited").unwrap();
    assert_eq!(core.panes["agent"].stored.pane.state, PaneState::Dead);
    assert!(!has_no_signal(&mut core));
    crate::test_paths::remove_after(core, root);

    // Recovering a missing silent pane transitions NoSignal -> Recovering and drops it.
    let (mut core, root) = pane_in_no_signal();
    core.panes.get_mut("agent").unwrap().stored.supervisor_id = Some("answering".into());
    core.link_supervisor(Box::new(crate::test_panes::Answering(|_| {
        Ok(soyeht_ptyd::wire::Response::Ok)
    })));
    assert!(has_no_signal(&mut core));
    // ignored: spawn_after fails on the dummy supervisor after recovery commits
    let _ = core.recover_missing_agent("agent");
    assert!(!has_no_signal(&mut core));
    crate::test_paths::remove_after(core, root);
}
