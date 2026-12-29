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
    use super::{CompletionProposal, ReviewStage, tests::seed_review};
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
    let proposal = Some(CompletionProposal {
        summary: "done".into(),
        contract_changes: Vec::new(),
        out_of_scope_edits: Vec::new(),
    });
    StorePort::mutate(&mut core.store, "test", "rev-closed", "seed", |change| {
        seed_review(
            change,
            "A-1",
            TaskState::InReview,
            "pane-1",
            ReviewStage::PromptAccepted,
            Vec::new(),
            proposal,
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
