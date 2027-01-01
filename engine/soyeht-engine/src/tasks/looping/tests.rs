use super::*;
use crate::{
    offload::SharedPort,
    ports::testing::{FixedClock, Worktrees},
    spawn_retry::MAX_ATTEMPTS,
    supervisor_link::tests::short_directory,
    test_panes::{as_agent, connect_as, insert_agent_pane},
};
use soyeht_protocol::{LoopSetParams, PromptItem, PromptStatus, TaskState, Workspace, limits};
use soyeht_store::tasks::DispatchCheckpoint;
use std::sync::Arc;

const NOW_MS: i64 = 1_000_000;

fn loop_config(prompt: String) -> LoopConfig {
    LoopConfig {
        prompt,
        interval: 60,
        max_rounds: 0,
        stop_when: LoopStopWhen::ExplicitOff,
        enabled: true,
        rounds: Some(0),
        empty_results: Some(0),
    }
}

/// A core with the idle agent panes `pane-a` and `pane-b`, each in a workspace of its own, and
/// `pane-a` ahead of `pane-b` in the order the loops are read.
fn core_with_two_loops(first: LoopConfig, second: LoopConfig) -> (Core, std::path::PathBuf) {
    let directory = short_directory();
    let mut core = Core::open(&directory).unwrap();
    core.clock = Arc::new(FixedClock(NOW_MS));
    core.background = crate::offload::Background::inline();
    for (pane, workspace) in [("pane-a", "workspace-a"), ("pane-b", "workspace-b")] {
        let record = Workspace {
            workspace_id: workspace.into(),
            name: workspace.into(),
            path: directory.to_string_lossy().into(),
            layout: json!({}),
        };
        StorePort::mutate(&mut core.store, "test", workspace, "seed", |change| {
            change.insert_workspace(&record)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
        insert_agent_pane(&mut core, &directory, pane, workspace);
    }
    StorePort::mutate(&mut core.store, "test", "loops", "seed-loops", |change| {
        change.save_loop_config("pane-a", &first, 100)?;
        change.save_loop_config("pane-b", &second, 200)?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
    (core, directory)
}

fn queued(core: &Core, pane: &str) -> Vec<String> {
    core.agents
        .agent(pane)
        .state
        .queue
        .iter()
        .map(|item| item.prompt_id.clone())
        .collect()
}

#[test]
fn a_loop_row_that_cannot_dispatch_does_not_stop_the_loops_after_it() {
    // A row stored before the prompt length was checked: the first in the order, never able
    // to enter a queue.
    let oversized = loop_config("x".repeat(limits::PROMPT_BYTES + 1));
    let (mut core, directory) = core_with_two_loops(oversized, loop_config("go on".into()));

    core.advance_task_loops().unwrap();

    assert!(queued(&core, "pane-a").is_empty());
    let queue = queued(&core, "pane-b");
    assert_eq!(queue.len(), 1);
    assert!(queue[0].starts_with(LOOP_PROMPT_PREFIX));
    let (_, held_until) = core.store.loop_config("pane-a").unwrap().unwrap();
    assert!(
        held_until > NOW_MS as u64,
        "the failed row waits for its next interval instead of leading the order every tick"
    );

    core.advance_task_loops().unwrap();
    assert!(queued(&core, "pane-a").is_empty());
    assert_eq!(
        queued(&core, "pane-b"),
        queue,
        "nothing is dispatched twice"
    );
    crate::test_paths::remove_after(core, &directory);
}

#[test]
fn a_loop_prompt_is_bounded_by_the_prompt_limit() {
    let params = |prompt: String, enabled| LoopSetParams {
        pane_id: "pane-a".into(),
        prompt,
        interval: 60,
        max_rounds: 0,
        stop_when: LoopStopWhen::ExplicitOff,
        enabled,
        idempotency_key: "key".into(),
    };
    let limit = "x".repeat(limits::PROMPT_BYTES);
    assert!(new_loop_config(&params(limit.clone(), true)).is_ok());
    for enabled in [true, false] {
        let refused = new_loop_config(&params(format!("{limit}x"), enabled)).unwrap_err();
        assert_eq!(
            errors::kind(&refused),
            soyeht_protocol::ErrorKind::InvalidParams
        );
    }
}

#[test]
fn holding_a_loop_back_keeps_the_saved_round_and_does_not_enable_a_finished_loop() {
    let counted = LoopConfig {
        rounds: Some(5),
        ..loop_config("go on".into())
    };
    let finished = LoopConfig {
        enabled: false,
        rounds: Some(7),
        ..loop_config("go on".into())
    };
    let (mut core, directory) = core_with_two_loops(counted, finished.clone());

    core.hold_task_loop("pane-a", NOW_MS as u64).unwrap();
    let (kept, held_until) = core.store.loop_config("pane-a").unwrap().unwrap();
    assert_eq!(kept.rounds, Some(5), "the round already saved stays");
    assert!(kept.enabled);
    assert!(held_until > NOW_MS as u64);

    core.hold_task_loop("pane-b", NOW_MS as u64).unwrap();
    assert_eq!(
        core.store.loop_config("pane-b").unwrap(),
        Some((finished, 200)),
        "a loop that has ended is left as it is"
    );
    crate::test_paths::remove_after(core, &directory);
}

fn system_lines(core: &Core, pane: &str) -> Vec<String> {
    core.store
        .agent_transcript(pane, None, 50)
        .unwrap()
        .items
        .into_iter()
        .filter(|message| message.role == TranscriptRole::System)
        .map(|message| message.text)
        .collect()
}

fn replayed_methods(core: &mut Core, since: u64) -> Vec<String> {
    core.store
        .replay(since)
        .unwrap()
        .1
        .into_iter()
        .map(|item| item.method)
        .collect()
}

/// The loop of `pane-a` is on, and its conversation says nothing of it.
fn assert_loop_goes_on(core: &Core) {
    assert!(core.store.loop_config("pane-a").unwrap().unwrap().0.enabled);
    assert!(system_lines(core, "pane-a").is_empty());
}

/// The loop of `pane-a` ended after event `since`, and `line` is all its conversation says of it.
fn assert_loop_said(core: &mut Core, since: u64, line: &str) {
    assert!(!core.store.loop_config("pane-a").unwrap().unwrap().0.enabled);
    assert_eq!(system_lines(core, "pane-a"), vec![line]);
    assert_eq!(core.agents.agent("pane-a").state.next_message_seq, 1);
    let methods = replayed_methods(core, since);
    assert!(methods.iter().any(|method| method == event::PANE_UPDATE));
    assert!(methods.iter().any(|method| method == event::LOOP_STOPPED));
}

#[test]
fn reaching_the_round_limit_writes_one_system_line_before_the_last_round_runs() {
    let limited = LoopConfig {
        max_rounds: 2,
        stop_when: LoopStopWhen::RoundLimit,
        ..loop_config("go on".into())
    };
    let (mut core, directory) = core_with_two_loops(limited, loop_config("other".into()));

    core.advance_task_loops().unwrap();
    assert_loop_goes_on(&core);

    core.agents.get_mut("pane-a").unwrap().state.queue.clear();
    core.clock = Arc::new(FixedClock(NOW_MS + 60_000));
    let before = core.store.replay(0).unwrap().0;
    core.advance_task_loops().unwrap();

    assert_loop_said(
        &mut core,
        before,
        "The loop ends with this round: it was round 2 of 2.",
    );
    assert_eq!(queued(&core, "pane-a").len(), 1);

    core.clock = Arc::new(FixedClock(NOW_MS + 120_000));
    core.advance_task_loops().unwrap();
    assert_eq!(system_lines(&core, "pane-a").len(), 1);
    crate::test_paths::remove_after(core, &directory);
}

#[test]
fn three_empty_task_next_rounds_write_one_system_line() {
    let three_empty = LoopConfig {
        stop_when: LoopStopWhen::ThreeEmpty,
        ..loop_config("pull".into())
    };
    let (mut core, directory) = core_with_two_loops(three_empty, loop_config("other".into()));
    core.agents.get_mut("pane-a").unwrap().state.active = Some(PromptItem {
        prompt_id: format!("{LOOP_PROMPT_PREFIX}1"),
        text: "pull".into(),
        origin: PromptOrigin::Automatic,
        status: PromptStatus::Active,
        queued_at: "2026-09-11T00:00:00Z".into(),
        generation: Some(1),
        attachments: None,
        agent_message: None,
    });
    let (outbox, _rx) = crate::outbox::channel();
    let agent = as_agent(&mut core, "pane-a", outbox);

    let call = |core: &mut Core, key: &str| {
        let raw = json!({
            "workspaceId": "workspace-a",
            "paneId": "pane-a",
            "sessionGeneration": 1,
            "idempotencyKey": key
        });
        core.task_next(&agent, &raw).unwrap()
    };

    for key in ["empty-1", "empty-2"] {
        assert_eq!(call(&mut core, key)["empty"], true);
        assert_loop_goes_on(&core);
    }

    let before = core.store.replay(0).unwrap().0;
    assert_eq!(call(&mut core, "empty-3")["empty"], true);
    assert_loop_said(
        &mut core,
        before,
        "The loop stopped: three rounds in a row found nothing to do.",
    );

    assert_eq!(call(&mut core, "empty-4")["empty"], true);
    assert_eq!(system_lines(&core, "pane-a").len(), 1);
    crate::test_paths::remove_after(core, &directory);
}

#[test]
fn three_lost_tasks_write_one_system_line() {
    let (mut core, directory) =
        core_with_two_loops(loop_config("pull".into()), loop_config("other".into()));
    core.worktrees = SharedPort::new(Box::new(Worktrees { failures: u32::MAX }));
    core.agents.get_mut("pane-a").unwrap().state.session_id = Some("session".into());
    let mut task = crate::tasks::task_fixture(TaskState::Todo);
    task.workspace_id = "workspace-a".into();
    task.task_id = "A-1".into();
    task.owner_pane_id = None;
    crate::tasks::rules::tests::seed_task(&mut core, &task);

    let claim_and_lose = |core: &mut Core, round: u32| {
        StorePort::mutate(
            &mut core.store,
            "test",
            &format!("claim-{round}"),
            "claim",
            |change| {
                let claimed = change
                    .reserve_next_task(
                        "workspace-a",
                        "pane-a",
                        "test",
                        "model",
                        "2026-09-11T00:00:00Z",
                    )?
                    .expect("task to claim");
                let checkpoint = DispatchCheckpoint {
                    stage: "reserved".into(),
                    worktree_path: None,
                    branch: Some("task/work".into()),
                    pane_id: Some("pane-a".into()),
                };
                change.save_dispatch_checkpoint("workspace-a", &claimed.task_id, &checkpoint)?;
                Ok((json!({}), Vec::new()))
            },
        )
        .unwrap();
        for _ in 0..MAX_ATTEMPTS {
            core.clock = Arc::new(FixedClock(core.now_ms() + 60_000));
            core.advance_task_dispatches().unwrap();
        }
    };

    for round in 1..EMPTY_ROUNDS {
        claim_and_lose(&mut core, round);
        assert_loop_goes_on(&core);
    }

    let before = core.store.replay(0).unwrap().0;
    claim_and_lose(&mut core, EMPTY_ROUNDS);
    assert_loop_said(
        &mut core,
        before,
        "The loop stopped: three tasks in a row could not start.",
    );

    claim_and_lose(&mut core, EMPTY_ROUNDS + 1);
    assert_eq!(system_lines(&core, "pane-a").len(), 1);
    crate::test_paths::remove_after(core, &directory);
}

#[test]
fn turning_the_loop_off_manually_writes_no_system_line() {
    let (mut core, directory) =
        core_with_two_loops(loop_config("go on".into()), loop_config("other".into()));
    let person = connect_as(&mut core, Role::HumanLocal, None);
    let raw = json!({
        "paneId": "pane-a",
        "prompt": "go on",
        "interval": 60,
        "maxRounds": 0,
        "stopWhen": "explicit_off",
        "enabled": false,
        "idempotencyKey": "off"
    });
    let before = core.store.replay(0).unwrap().0;
    core.loop_set(&person, &raw).unwrap();

    assert!(!core.store.loop_config("pane-a").unwrap().unwrap().0.enabled);
    assert!(system_lines(&core, "pane-a").is_empty());
    let methods = replayed_methods(&mut core, before);
    assert!(methods.iter().any(|method| method == event::LOOP_STOPPED));
    assert!(!methods.iter().any(|method| method == event::PANE_UPDATE));
    crate::test_paths::remove_after(core, &directory);
}

#[test]
fn closing_a_pane_or_workspace_stops_its_task_loop_and_emits_loop_stopped() {
    let (mut core, directory) =
        core_with_two_loops(loop_config("go on".into()), loop_config("other".into()));
    let person = connect_as(&mut core, Role::HumanLocal, None);
    for (pane, method, mut params) in [
        ("pane-a", method::PANE_CLOSE, json!({"paneId":"pane-a"})),
        (
            "pane-b",
            method::WORKSPACE_CLOSE,
            json!({"workspaceId":"workspace-b"}),
        ),
    ] {
        params["idempotencyKey"] = json!(pane);
        let before = core.store.replay(0).unwrap().0;
        core.dispatch(
            &person,
            json!({"jsonrpc":"2.0","id":pane,"method":method,"params":params}),
        )
        .unwrap();
        assert!(!core.store.loop_config(pane).unwrap().unwrap().0.enabled);
        let methods = replayed_methods(&mut core, before);
        assert!(methods.iter().any(|method| method == event::LOOP_STOPPED));
    }
    crate::test_paths::remove_after(core, &directory);
}

#[test]
fn clock_rollback_does_not_stall_active_task_loops() {
    let (mut core, directory) =
        core_with_two_loops(loop_config("go on".into()), loop_config("other".into()));
    let now = 10_000_000;
    core.clock = Arc::new(FixedClock(now));
    core.advance_task_loops().unwrap();
    assert_eq!(queued(&core, "pane-a").len(), 1);

    let agent = core.agents.get_mut("pane-a").unwrap();
    agent.state.queue.clear();
    agent.state.draft_until_ms = now + 10_000;

    let rolled_back = now - 3_600_000;
    core.clock = Arc::new(FixedClock(rolled_back));
    core.advance_task_loops().unwrap();
    assert_eq!(queued(&core, "pane-a").len(), 1);
    let (_, next_tick_ms) = core.store.loop_config("pane-a").unwrap().unwrap();
    assert_eq!(next_tick_ms, (rolled_back + 60_000) as u64);

    core.agents.get_mut("pane-a").unwrap().state.queue.clear();
    core.advance_task_loops().unwrap();
    assert!(queued(&core, "pane-a").is_empty());
    crate::test_paths::remove_after(core, &directory);
}
