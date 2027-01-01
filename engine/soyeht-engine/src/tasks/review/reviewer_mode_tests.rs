use super::{State, start::reviewer_mode};
use crate::{
    agents::mode_ceiling::ModeCeiling,
    test_panes::{CLAUDE_MODES, CODEX_MODES, agent_with_modes, codex_2_agent},
};

/// An executor on the harness `test` that announces `choices` and runs in `current`.
fn executor(current: &str, choices: &[(&str, &str)]) -> State {
    agent_with_modes("test", current, choices)
}

fn reviewer(executor: &State) -> Option<String> {
    reviewer_mode(executor, &ModeCeiling::of(executor, true))
}

#[test]
fn reviewers_prefer_plan_then_standard_and_never_full_access() {
    for current in [
        "default",
        "acceptEdits",
        "plan",
        "auto",
        "bypassPermissions",
    ] {
        assert_eq!(
            reviewer(&executor(current, &CLAUDE_MODES)).as_deref(),
            Some("plan"),
            "an executor in {current}"
        );
    }
    // The Codex adapter announces no plan mode: its `read-only` is a standard one.
    for current in ["read-only", "agent", "agent-full-access"] {
        assert_eq!(
            reviewer(&executor(current, &CODEX_MODES)).as_deref(),
            Some("read-only"),
            "an executor in {current}"
        );
    }
    let open = [("everything", "full_access"), ("auto", "auto_review")];
    assert_eq!(reviewer(&executor("everything", &open)), None);
}

#[test]
fn a_reviewer_is_never_in_a_mode_above_its_executors() {
    // A harness whose lowest mode is a standard one leaves a reviewer for an executor it cannot
    // rank no mode at all.
    let unranked = [("mystery", "unknown"), ("default", "standard")];
    assert_eq!(reviewer(&executor("mystery", &unranked)), None);
    assert_eq!(
        reviewer(&executor("default", &unranked)).as_deref(),
        Some("default")
    );
    let planned = [("plan", "plan"), ("default", "standard")];
    let ceiling = ModeCeiling::of(&executor("plan", &planned), true);
    assert!(!ceiling.allows("test", "default", Some("standard")));
    assert!(ceiling.allows("test", "plan", Some("plan")));
}

#[test]
fn a_reviewer_of_the_codex_adapter_2_modes_starts_read_only() {
    // The kinds are where the adapter announces them to this client, and an executor in any mode
    // it can rank gets the first standard one.
    for current in ["read-only", "workspace-write", "agent", "agent-full-access"] {
        assert_eq!(
            reviewer(&codex_2_agent("test", current)).as_deref(),
            Some("read-only"),
            "an executor in {current}"
        );
    }
    // A permission profile has no kind: the executor has no rank, and no reviewer mode is shown
    // to stay under it.
    assert_eq!(
        reviewer(&codex_2_agent("test", "permission-profile:work")),
        None
    );
}

#[test]
fn a_returned_review_names_why_the_reviewer_stopped_and_an_approved_one_does_not() {
    use crate::tasks::drift::DriftDecision;
    let decision = |approved| DriftDecision {
        approved,
        lines: Vec::new(),
        comment: "a.rs::f → incomplete → returned: x".into(),
    };
    let returned = super::with_stop_cause(decision(false), Some("No mode within the ceiling"));
    assert!(returned.comment.starts_with(
        "The reviewer could not run: No mode within the ceiling. This is not a fault of your change.\n"
    ));
    assert!(returned.comment.ends_with("returned: x"));
    assert_eq!(
        super::with_stop_cause(decision(true), Some("late")),
        decision(true)
    );
    assert_eq!(
        super::with_stop_cause(decision(false), None),
        decision(false)
    );
}

#[test]
fn closing_or_losing_the_reviewer_pane_explains_why_the_review_returned() {
    use super::{
        ReviewStage,
        tests::{proposal, seed_review},
    };
    use crate::{
        ports::StorePort,
        test_panes::{core_with_workspace, insert_agent_pane},
    };
    use serde_json::json;
    use soyeht_protocol::TaskState;

    let (mut core, directory) = core_with_workspace("ws");
    for pane in ["pane-1", "rev"] {
        insert_agent_pane(&mut core, &directory, pane, "ws");
    }
    StorePort::mutate(&mut core.store, "test", "rev-closed", "seed", |change| {
        seed_review(
            change,
            "A-1",
            TaskState::InReview,
            "pane-1",
            ReviewStage::PromptAccepted,
            Vec::new(),
            proposal(),
        );
        Ok((json!({}), Vec::new()))
    })
    .unwrap();

    core.panes.get_mut("rev").unwrap().stored.closed = true;
    core.advance_task_reviews().unwrap();

    let comments = core.store.task_comments("ws", "A-1", None, 10).unwrap();
    assert_eq!(comments.len(), 1);
    let expected =
        "The reviewer could not run: its pane was closed. This is not a fault of your change.\n";
    assert!(
        comments[0].text.starts_with(expected),
        "{}",
        comments[0].text
    );
    assert_eq!(
        core.reviewer_stopped("missing-pane").as_deref(),
        Some("its pane was closed")
    );
    assert_eq!(core.reviewer_stopped("pane-1"), None);
    crate::test_paths::remove_after(core, directory);
}

fn sample_surface() -> crate::tasks::revision::ChangedSurface {
    crate::tasks::revision::ChangedSurface {
        path: "src/lib.rs".into(),
        name: "f".into(),
        kind: crate::tasks::revision::SurfaceKind::PublicFunction,
        patch: "+x".into(),
    }
}

#[test]
fn the_review_of_a_task_whose_pane_closed_still_ends() {
    use super::{
        ReviewCheckpoint, ReviewStage,
        tests::{proposal, seed_review},
    };
    use crate::{
        ports::StorePort,
        tasks::{
            apply_owner_loss,
            rules::tests::{attempt_fixture, task_fixture},
        },
        test_panes::{core_with_workspace, insert_agent_pane},
    };
    use serde_json::json;
    use soyeht_protocol::{AttemptResult, TaskState};
    use soyeht_store::tasks::TaskReviewRecord;

    let (mut core, directory) = core_with_workspace("ws");
    for pane in ["pane-1", "rev"] {
        insert_agent_pane(&mut core, &directory, pane, "ws");
    }
    let surface = sample_surface();
    StorePort::mutate(&mut core.store, "test", "unowned-rev", "seed", |change| {
        for (id, surfaces, completion) in [
            ("A-1", Vec::new(), proposal()),
            ("A-2", vec![surface], proposal()),
            ("A-3", Vec::new(), None),
        ] {
            let has_proposal = completion.is_some();
            seed_review(
                change,
                id,
                TaskState::InReview,
                "pane-1",
                ReviewStage::Classified,
                surfaces,
                completion,
            );
            let mut task = task_fixture(TaskState::InReview);
            task.workspace_id = "ws".into();
            task.task_id = id.into();
            task.race_id = Some("race-1".into());
            let lost = apply_owner_loss(&task).unwrap();
            change.replace_task(&lost, task.version)?;
            let mut attempt = attempt_fixture(&task);
            attempt.end = Some("then".into());
            attempt.result = Some(AttemptResult::Returned);
            change.replace_attempt("ws", id, &attempt)?;
            if has_proposal {
                let failed = crate::tasks::feedback::attention_fixture;
                soyeht_store::agents::save_attention(change, "ws", &failed(id))?;
            }
        }
        Ok((json!({}), Vec::new()))
    })
    .unwrap();

    let (before, _) = core.store.replay(0).unwrap();
    core.advance_task_reviews().unwrap();

    assert!(
        soyeht_store::agents::attention(&core.store, "ws")
            .unwrap()
            .is_empty()
    );
    assert_eq!(crate::tasks::attention_changed_since(&mut core, before), 2);

    let approved = core.store.task("ws", "A-1").unwrap().unwrap();
    assert_eq!(approved.state, TaskState::Completed);
    let returned = core.store.task("ws", "A-2").unwrap().unwrap();
    assert_eq!(returned.state, TaskState::Todo);
    assert_eq!(returned.race_id, None);
    assert_eq!(returned.review_badge, None);
    assert_eq!(
        core.store
            .task_comments("ws", "A-2", None, 10)
            .unwrap()
            .len(),
        1
    );
    let no_proposal = core.store.task("ws", "A-3").unwrap().unwrap();
    assert_eq!(no_proposal.state, TaskState::InReview);
    for id in ["A-1", "A-2", "A-3"] {
        let rec: TaskReviewRecord<ReviewCheckpoint> =
            core.store.task_review("ws", id, 2).unwrap().unwrap();
        assert_eq!(rec.stage, ReviewStage::Resolved, "{id}");
    }
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn returned_review_prompt_uses_feedback_prefix_survives_feedback_and_cancels_on_move() {
    use super::{
        ReviewStage,
        tests::{proposal, seed_review},
    };
    use crate::{
        ports::StorePort,
        tasks::feedback,
        test_panes::{core_with_workspace, human_client, insert_agent_pane},
    };
    use serde_json::json;
    use soyeht_protocol::{PromptOrigin, TaskMoveParams, TaskState};

    let (mut core, directory) = core_with_workspace("ws");
    insert_agent_pane(&mut core, &directory, "pane-1", "ws");
    core.agents
        .get_mut("pane-1")
        .unwrap()
        .state
        .enqueue_identified(
            "loop:waiting".into(),
            "next".into(),
            PromptOrigin::Automatic,
            "t0".into(),
        )
        .unwrap();
    let surface = sample_surface();
    StorePort::mutate(&mut core.store, "test", "ret-prefix", "seed", |change| {
        seed_review(
            change,
            "A-1",
            TaskState::InReview,
            "pane-1",
            ReviewStage::Classified,
            vec![surface],
            proposal(),
        );
        Ok((json!({}), Vec::new()))
    })
    .unwrap();

    let (before, _) = core.store.replay(0).unwrap();
    core.advance_task_reviews().unwrap();

    let prefix = feedback::prompt_prefix("A-1");
    let state = &mut core.agents.get_mut("pane-1").unwrap().state;
    let return_id = state
        .queue
        .iter()
        .find(|p| p.prompt_id.starts_with(&prefix))
        .expect("returned review prompt must use feedback::prompt_prefix")
        .prompt_id
        .clone();
    let queued = core
        .store
        .replay(before)
        .unwrap()
        .1
        .into_iter()
        .find(|event| event.method == soyeht_protocol::event::PANE_QUEUED)
        .expect("review return must emit pane.queued");
    assert_eq!(queued.params["paneId"], "pane-1");
    assert!(
        queued.params["promptIds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == &return_id)
    );
    let state = &mut core.agents.get_mut("pane-1").unwrap().state;
    state
        .enqueue_feedback(format!("{prefix}1"), "CI red".into(), "t2".into())
        .unwrap();
    let ids: Vec<_> = state.queue.iter().map(|p| p.prompt_id.as_str()).collect();
    assert!(
        ids.contains(&return_id.as_str()),
        "CI feedback must not replace a review return prompt: {ids:?}"
    );
    assert!(ids.contains(&"task-feedback:A-1:1"));
    assert_eq!(
        ids.last(),
        Some(&"loop:waiting"),
        "review return and feedback should precede loop: {ids:?}"
    );

    let (conn, _rx) = human_client(&mut core);
    core.clients.get_mut(&conn).unwrap().scope = "local:test".into();
    let raw = json!({
        "workspaceId": "ws",
        "taskId": "A-1",
        "state": "todo",
        "reason": "moving off pane",
        "idempotencyKey": "move-1"
    });
    let params: TaskMoveParams = serde_json::from_value(raw.clone()).unwrap();
    core.task_move(&conn, &raw, params).unwrap();

    let remaining: Vec<_> = core
        .agents
        .agent("pane-1")
        .state
        .queue
        .iter()
        .map(|p| p.prompt_id.as_str())
        .collect();
    assert_eq!(remaining, vec!["loop:waiting"]);
    crate::test_paths::remove_after(core, directory);
}
