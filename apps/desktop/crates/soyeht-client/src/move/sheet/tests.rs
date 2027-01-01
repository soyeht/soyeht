use super::*;
use crate::testing::vector;
use soyeht_protocol::{MoveSummary, MoveTargetCheckResult, client_policy::MOVE_THIS_COMPUTER};

/// What the window of these tests calls the source.
const HERE: &str = "Laptop";

fn summary(turn_running: bool, native_likely: bool) -> MoveSummary {
    serde_json::from_value(serde_json::json!({
        "branch": "feat/x", "head": "abc", "repoKey": "host/a/b", "origin": "https://host/a/b",
        "changedFiles": 3, "newFiles": 1, "estimatedBytes": "2048", "harness": "claude",
        "leftBehind": {"ignored": 2, "large": {"names": [], "count": 0},
                       "secret": {"names": [".env"], "count": 1}},
        "turnRunning": turn_running, "nativeLikely": native_likely,
    }))
    .unwrap()
}

fn workspace_with(id: &str, trust: &str) -> MoveWorkspace {
    serde_json::from_value(serde_json::json!({
        "workspaceId": id, "name": id, "folder": format!("/work/{id}"),
        "trust": trust, "harness": "ready",
    }))
    .unwrap()
}

fn workspace(id: &str) -> MoveWorkspace {
    workspace_with(id, "trusted")
}

fn checked(turn_running: bool) -> Checked {
    Checked {
        summary: summary(turn_running, true),
        warnings: Vec::new(),
        target: MoveTargetCheckResult {
            ready: true,
            refusals: Vec::new(),
            workspaces: vec![workspace("one"), workspace("two")],
            other_origins: vec![workspace("elsewhere")],
            move_back: None,
            cloneable: None,
        },
    }
}

fn sheet() -> Sheet {
    Sheet::new(
        "pane-1",
        HERE,
        "Claude Code",
        &[
            ("e1".to_owned(), "Linux box".to_owned()),
            ("e2".to_owned(), "Mac Studio".to_owned()),
        ],
    )
}

fn ready(sheet: &mut Sheet, index: usize, turn_running: bool) {
    sheet.apply(Update::Checked {
        index,
        answer: Ok(Box::new(checked(turn_running))),
    });
}

fn refusal(reason: &str) -> Box<Outcome> {
    Box::new(Outcome::Refused(Refused {
        side: soyeht_protocol::MoveSide::Target,
        findings: vec![serde_json::from_value(serde_json::json!({"reason": reason})).unwrap()],
    }))
}

#[test]
fn the_first_computer_that_is_ready_is_chosen_with_its_first_project() {
    let mut sheet = sheet();
    assert!(
        sheet
            .candidates
            .iter()
            .all(|c| c.readiness == Readiness::Checking)
    );
    sheet.apply(Update::Checked {
        index: 0,
        answer: Err(refusal("repository_not_found")),
    });
    assert_eq!(sheet.chosen, None);
    assert_eq!(
        sheet.candidates[0].readiness,
        Readiness::Refused(vec![
            "Linux box doesn't have this project open. Open it there first, then move.".to_owned()
        ])
    );
    ready(&mut sheet, 1, false);
    assert_eq!(sheet.chosen, Some(1));
    assert_eq!(sheet.project, Some(0));
    assert_eq!(sheet.projects().len(), 3);
    assert!(sheet.can_move());
    let (index, choice) = sheet.choice().unwrap();
    assert_eq!((index, choice.workspace_id.as_str()), (1, "one"));
}

#[test]
fn a_project_of_another_origin_waits_for_the_person_to_say_it_is_the_same() {
    let mut sheet = sheet();
    ready(&mut sheet, 0, false);
    sheet.choose_project(2);
    assert!(sheet.needs_confirmation());
    assert!(!sheet.can_move());
    sheet.confirm_same_repository = true;
    assert!(sheet.can_move());
    assert!(sheet.choice().unwrap().1.confirm_same_repository);
    // Another project is another question.
    sheet.choose_project(1);
    assert!(!sheet.confirm_same_repository && !sheet.needs_confirmation());
}

#[test]
fn a_turn_that_runs_moves_only_when_the_person_stops_it() {
    let mut sheet = sheet();
    ready(&mut sheet, 0, true);
    assert!(sheet.turn_running() && sheet.continue_work);
    assert!(!sheet.can_move());
    sheet.stop_turn = true;
    assert!(sheet.choice().unwrap().1.stop_turn);
    let mut idle = Sheet::new(
        "pane-1",
        HERE,
        "Claude Code",
        &[("e1".into(), "Linux box".into())],
    );
    ready(&mut idle, 0, false);
    assert!(
        !idle.continue_work,
        "an agent that waits continues only when asked"
    );
}

/// The `preselected` section of `contracts/vectors/move.json`, which the Mac passes too.
#[test]
fn the_sheet_chooses_the_computer_the_vector_says() {
    for case in vector("move")["preselected"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let computers: Vec<_> = (0..case["computers"].as_u64().unwrap())
            .map(|index| (format!("e{index}"), format!("Computer {index}")))
            .collect();
        let mut sheet = Sheet::new("pane-1", HERE, "Claude Code", &computers);
        for step in case["steps"].as_array().unwrap() {
            let index = step["computer"].as_u64().map(|index| index as usize);
            match (step["does"].as_str().unwrap(), index) {
                ("asksAgain", None) => sheet.check_again(),
                ("ready", Some(index)) => ready(&mut sheet, index, false),
                ("picked", Some(index)) => sheet.choose(index),
                ("refused", Some(index)) => sheet.apply(Update::Checked {
                    index,
                    answer: Err(refusal("repository_not_found")),
                }),
                ("failed", Some(index)) => sheet.apply(Update::Checked {
                    index,
                    answer: Err(Box::new(Outcome::Stopped {
                        cause: Cause::Failed("timeout".into()),
                        try_again: true,
                    })),
                }),
                step => panic!("{name}: unknown step {step:?}"),
            }
            let chosen = step["chosen"].as_u64().map(|index| index as usize);
            assert_eq!(sheet.chosen, chosen, "{name}: after {step}");
        }
    }
}

#[test]
fn a_computer_that_could_not_be_asked_can_be_asked_again() {
    let mut sheet = sheet();
    sheet.apply(Update::Checked {
        index: 0,
        answer: Err(Box::new(Outcome::Stopped {
            cause: Cause::Failed("timeout".into()),
            try_again: true,
        })),
    });
    assert_eq!(sheet.candidates[0].readiness, Readiness::Failed);
}

#[test]
fn the_progress_says_the_phase_and_the_bytes_and_who_does_not_answer() {
    let mut sheet = sheet();
    ready(&mut sheet, 0, false);
    sheet.begin();
    assert_eq!(
        sheet.progress(),
        None,
        "nothing is said before the first phase: no turn runs, so no agent is stopped"
    );
    sheet.apply(Update::Report {
        index: 0,
        report: Report::Phase(MovePhase::Stopping),
    });
    assert_eq!(sheet.progress().as_deref(), Some("Stopping the agent"));
    for (report, line) in [
        (Report::Phase(MovePhase::Packing), "Packing the work"),
        (Report::Phase(MovePhase::Sending), "Sending 0 of 40 MB"),
    ] {
        sheet.apply(Update::Report { index: 0, report });
        if let Stage::Moving {
            phase: Some(MovePhase::Sending),
            sent,
            ..
        } = &mut sheet.stage
        {
            *sent = Some((0, 40_000_000));
        }
        assert_eq!(sheet.progress().as_deref(), Some(line));
    }
    sheet.apply(Update::Report {
        index: 0,
        report: Report::Sent {
            done: 12_000_000,
            total: 40_000_000,
        },
    });
    assert_eq!(sheet.progress().as_deref(), Some("Sending 12 of 40 MB"));
    sheet.apply(Update::Report {
        index: 0,
        report: Report::Unreachable(End::Target),
    });
    assert_eq!(
        sheet.silent().as_deref(),
        Some("Linux box is not answering. Soyeht keeps trying.")
    );
    sheet.apply(Update::Report {
        index: 0,
        report: Report::Reached(End::Target),
    });
    assert_eq!(sheet.silent(), None);
}

#[test]
fn a_report_about_another_computer_is_not_this_moves() {
    let mut sheet = sheet();
    ready(&mut sheet, 0, false);
    sheet.begin();
    sheet.apply(Update::Report {
        index: 1,
        report: Report::Phase(MovePhase::Packing),
    });
    assert_eq!(sheet.progress(), None);
}

/// A sheet that moves a session of the computer `case` calls the source to the vector's machine,
/// after the phase the carrier last told.
fn named(case: &serde_json::Value) -> Sheet {
    let source = case["source"].as_str().unwrap_or(MOVE_THIS_COMPUTER);
    let vector = vector("move");
    let machine = vector["sourceNamed"]["machine"].as_str().unwrap();
    let computers = [("e1".to_owned(), machine.to_owned())];
    let mut sheet = Sheet::new("pane-1", source, "Claude Code", &computers);
    ready(&mut sheet, 0, false);
    sheet.begin();
    if let Some(phase) = case.get("phase").filter(|phase| !phase.is_null()) {
        let report = Report::Phase(serde_json::from_value(phase.clone()).unwrap());
        sheet.apply(Update::Report { index: 0, report });
    }
    sheet
}

/// The `sourceNamed` section of `contracts/vectors/move.json`, which the Mac passes too.
#[test]
fn the_sheet_names_the_source_and_the_end_it_waits_for_as_the_vector_says() {
    let vector = vector("move");
    let cases = |list: &str| vector["sourceNamed"][list].as_array().unwrap().clone();
    for case in cases("silent") {
        let mut sheet = named(&case);
        let report = Report::Unreachable(match case["end"].as_str().unwrap() {
            "source" => End::Source,
            _ => End::Target,
        });
        sheet.apply(Update::Report { index: 0, report });
        assert_eq!(sheet.silent().as_deref(), case["text"].as_str());
        assert_eq!(sheet.waiting(), None);
    }
    for case in cases("waiting") {
        let mut sheet = named(&case);
        let report = Report::Waiting(End::Source);
        sheet.apply(Update::Report { index: 0, report });
        assert_eq!(sheet.waiting().as_deref(), case["text"].as_str());
        assert_eq!(sheet.silent(), None);
    }
    for case in cases("pauses") {
        let pause = match case["at"].as_str().unwrap() {
            "nowhere" => Pause::Nowhere,
            "cancelling_here" => Pause::CancellingHere { committed: false },
            "committing" => Pause::Committing,
            other => panic!("{other}"),
        };
        let Ended::Paused { lines, .. } = ended(&mut named(&case), Outcome::Paused(pause)) else {
            panic!("not paused")
        };
        assert_eq!(lines, [case["text"].as_str().unwrap()]);
    }
}

#[test]
fn the_sheet_says_that_it_waits_for_the_other_computer_and_a_cancel_not_taken_can_be_asked_again() {
    let mut sheet = sheet();
    ready(&mut sheet, 0, false);
    sheet.begin();
    let say = |sheet: &mut Sheet, report| sheet.apply(Update::Report { index: 0, report });
    say(&mut sheet, Report::Waiting(End::Target));
    assert_eq!(
        sheet.waiting().as_deref(),
        Some("Waiting for Linux box to finish.")
    );
    say(&mut sheet, Report::Reached(End::Target));
    assert_eq!(sheet.waiting(), None);
    for pause in [
        Pause::Committing,
        Pause::CancellingHere { committed: false },
    ] {
        let Ended::Paused { actions, .. } = ended(&mut sheet, Outcome::Paused(pause)) else {
            panic!("not paused")
        };
        assert_eq!(actions, [Action::CancelMove]);
    }
    let Ended::Paused { actions, .. } = ended(
        &mut sheet,
        Outcome::Paused(Pause::CancellingHere { committed: true }),
    ) else {
        panic!("not paused")
    };
    assert_eq!(actions, [Action::Force]);
}

fn ended(sheet: &mut Sheet, outcome: Outcome) -> Ended {
    sheet.apply(Update::Ended { index: 0, outcome });
    match &sheet.stage {
        Stage::Ended(ended) => ended.clone(),
        other => panic!("{other:?}"),
    }
}

/// What a sheet that is moving says when the move stops for `cause`.
fn stopped(sheet: &mut Sheet, cause: Cause, try_again: bool) -> (Vec<String>, bool) {
    sheet.begin();
    let Ended::Stopped { lines, try_again } = ended(sheet, Outcome::Stopped { cause, try_again })
    else {
        panic!("not stopped")
    };
    (lines, try_again)
}

#[test]
fn a_move_that_stopped_says_what_happened_and_that_nothing_was_lost() {
    let mut sheet = sheet();
    ready(&mut sheet, 0, false);
    let (lines, try_again) = stopped(&mut sheet, Cause::ChangedSinceCapture, true);
    assert!(try_again);
    assert_eq!(
        lines,
        [
            "Files changed while the session was moving, so it stayed here. Try again.",
            "Nothing was lost: the session is still here."
        ]
    );
    let (lines, _) = stopped(&mut sheet, Cause::Released("too_large".into()), false);
    assert!(lines[0].starts_with("This move is"), "{lines:?}");
    let (lines, _) = stopped(&mut sheet, Cause::Released("from_the_future".into()), false);
    assert_eq!(lines[0], "This session can't be moved right now.");
}

#[test]
fn a_move_released_by_force_does_not_say_that_nothing_was_lost() {
    let mut sheet = sheet();
    ready(&mut sheet, 0, false);
    let (lines, try_again) = stopped(&mut sheet, Cause::Forced, false);
    assert!(!try_again);
    assert_eq!(
        lines,
        ["The session was released here. If Linux box had started it, it is still running there."]
    );
}

#[test]
fn a_paused_move_offers_what_the_person_can_do() {
    let mut sheet = sheet();
    ready(&mut sheet, 0, false);
    sheet.begin();
    sheet.apply(Update::Report {
        index: 0,
        report: Report::Move("m1".into()),
    });
    for (pause, actions) in [
        (Pause::Copying, vec![Action::Finish, Action::CancelMove]),
        (
            Pause::Nowhere,
            vec![Action::Finish, Action::CancelMove, Action::Force],
        ),
        (Pause::CannotFinish, vec![Action::CancelMove]),
        (Pause::TooSoon, vec![Action::Force]),
        (Pause::Cancelling, vec![Action::CancelMove]),
    ] {
        let Ended::Paused {
            move_id,
            lines,
            actions: offered,
        } = ended(&mut sheet, Outcome::Paused(pause))
        else {
            panic!("not paused")
        };
        assert_eq!(move_id.as_deref(), Some("m1"), "the actions name the move");
        assert_eq!(offered, actions);
        assert!(!lines[0].contains('{'), "{lines:?}");
    }
    assert_eq!(Action::Force.decision(), Decision::Force);
}

#[test]
fn an_engine_refusal_while_moving_ends_the_sheet_with_its_words() {
    let mut sheet = sheet();
    ready(&mut sheet, 0, false);
    sheet.begin();
    let Ended::Refused { lines, .. } = ended(
        &mut sheet,
        Outcome::Refused(Refused {
            side: soyeht_protocol::MoveSide::Target,
            findings: vec![
                serde_json::from_value(serde_json::json!({"reason": "no_space"})).unwrap(),
            ],
        }),
    ) else {
        panic!("not refused")
    };
    assert_eq!(lines, ["Linux box doesn't have room for this move."]);
}

#[test]
fn a_sheet_over_an_open_move_is_already_moving_and_decides_with_the_states_of_the_engines() {
    let computers = [("e1".to_owned(), "Linux box".to_owned())];
    let mut over = Sheet::over_open_move("pane-1", HERE, "Claude Code", &computers, 0, "move-9");
    assert!(matches!(over.stage, Stage::Moving { .. }));
    assert_eq!(over.move_id.as_deref(), Some("move-9"));
    let (index, move_id, choice, decision) = over.deciding(Action::Finish).unwrap();
    assert_eq!((index, move_id.as_str()), (0, "move-9"));
    assert_eq!(choice.pane_id, "pane-1");
    assert!(choice.workspace_id.is_empty());
    assert_eq!(decision, Action::Finish.decision());
    // A computer that is not in the list is no computer to finish on.
    over = Sheet::over_open_move("pane-1", HERE, "Claude Code", &computers, 4, "move-9");
    assert!(over.deciding(Action::Finish).is_none());
    // A remembered choice is carried into deciding.
    let saved = Choice {
        pane_id: "pane-1".to_owned(),
        clone_project: true,
        trust_worktree: true,
        stop_turn: true,
        continue_work: true,
        ..Choice::default()
    };
    let resumed = Sheet::over_open_move("pane-1", HERE, "Claude Code", &computers, 0, "move-9")
        .with_choice(Some(saved.clone()));
    assert_eq!(resumed.deciding(Action::Finish).unwrap().2, saved);
}

#[test]
fn a_decision_of_the_last_page_carries_what_the_person_chose() {
    let mut sheet = sheet();
    ready(&mut sheet, 0, false);
    sheet.choose(0);
    sheet.choose_project(1);
    sheet.begin();
    sheet.move_id = Some("move-1".to_owned());
    let (_, _, choice, _) = sheet.deciding(Action::CancelMove).unwrap();
    assert_eq!(choice.workspace_id, "two");
}

#[test]
fn the_sheet_says_the_copy_is_trusted_and_sends_the_answer_only_with_it_said() {
    let mut sheet = sheet();
    assert_eq!(sheet.trust_notice(), None);
    ready(&mut sheet, 0, false);
    assert_eq!(
        sheet.trust_notice().as_deref(),
        Some("This copy will be trusted on Linux box, like the folder it comes from.")
    );
    assert!(sheet.choice().unwrap().1.trust_worktree);
}

/// What a target says that has no project of the repository and can clone it.
fn cloneable() -> Checked {
    let mut checked = checked(false);
    checked.target.ready = false;
    checked.target.workspaces = Vec::new();
    checked.target.other_origins = Vec::new();
    checked.target.cloneable = Some(true);
    checked
}

#[test]
fn a_computer_with_no_project_that_can_clone_one_offers_it_and_the_choice_clones() {
    let mut sheet = sheet();
    sheet.apply(Update::Checked {
        index: 0,
        answer: Ok(Box::new(cloneable())),
    });
    assert!(sheet.can_clone() && sheet.clone_it);
    assert!(sheet.can_move());
    assert!(
        sheet.trust_notice().is_some(),
        "a cloned project is trusted by the person"
    );
    let (index, choice) = sheet.choice().unwrap();
    assert_eq!(index, 0);
    assert!(choice.clone_project && choice.workspace_id.is_empty() && choice.trust_worktree);
}

#[test]
fn a_project_there_is_the_choice_before_a_clone_and_the_person_may_switch() {
    let mut sheet = sheet();
    let mut with_project = cloneable();
    with_project.target.workspaces = vec![workspace("one")];
    sheet.apply(Update::Checked {
        index: 0,
        answer: Ok(Box::new(with_project)),
    });
    // A project of the repository is open there, so there is nothing to clone.
    assert!(!sheet.can_clone() && !sheet.clone_it);
    assert_eq!(sheet.choice().unwrap().1.workspace_id, "one");
    let mut other = cloneable();
    other.target.other_origins = vec![workspace("elsewhere")];
    sheet.apply(Update::Checked {
        index: 1,
        answer: Ok(Box::new(other)),
    });
    sheet.choose(1);
    assert!(sheet.can_clone());
    assert_eq!(sheet.project, Some(0));
    assert!(
        !sheet.clone_it,
        "a project that is there is the first choice"
    );
    sheet.choose_clone();
    assert!(sheet.clone_it && sheet.project.is_none());
    assert!(sheet.choice().unwrap().1.clone_project);
    sheet.choose_project(0);
    assert!(!sheet.clone_it && sheet.needs_confirmation());
}

fn too_large() -> Box<Outcome> {
    refusal("too_large")
}

#[test]
fn a_move_over_the_limits_offers_to_push_the_branch_and_asks_again_after() {
    let mut sheet = sheet();
    sheet.apply(Update::Checked {
        index: 0,
        answer: Err(too_large()),
    });
    assert!(sheet.can_push());
    assert!(sheet.begin_push());
    assert_eq!(sheet.stage, Stage::Pushing);
    sheet.apply(Update::Pushed(Ok(soyeht_protocol::MovePushResult {
        branch: "feat/x".into(),
        head: "abc".into(),
    })));
    // The first page again, every computer asked afresh, and no second push to offer.
    assert_eq!(sheet.stage, Stage::Choosing);
    assert!(
        sheet
            .candidates
            .iter()
            .all(|c| c.readiness == Readiness::Checking)
    );
    assert!(sheet.pushed && !sheet.can_push());
    sheet.apply(Update::Checked {
        index: 0,
        answer: Err(too_large()),
    });
    assert!(
        !sheet.can_push(),
        "pushing again would not make the move smaller"
    );
}

/// A sheet whose only computer is over the limits, with "Push the branch" pressed.
fn pushing_sheet() -> Sheet {
    let mut sheet = sheet();
    sheet.apply(Update::Checked {
        index: 0,
        answer: Err(too_large()),
    });
    sheet.begin_push();
    sheet
}

#[test]
fn a_push_that_did_not_work_ends_on_its_words_and_may_be_tried_again() {
    // The source refused, or failed with an error of its own: the words are the same.
    let failed = Box::new(Outcome::Stopped {
        cause: Cause::Failed("internal_error".to_owned()),
        try_again: true,
    });
    for outcome in [refusal("push_failed"), failed] {
        let mut sheet = pushing_sheet();
        sheet.apply(Update::Pushed(Err(outcome)));
        let Stage::Ended(Ended::Stopped { lines, try_again }) = &sheet.stage else {
            panic!("{:?}", sheet.stage);
        };
        assert!(*try_again && lines[0].starts_with("The branch could not be pushed"));
        let named = format!("Check that {HERE} can reach the origin");
        assert!(lines[0].contains(&named), "{lines:?}");
        assert!(!sheet.pushed);
    }
}

#[test]
fn a_push_still_running_is_not_a_failure_and_may_be_asked_again() {
    let mut sheet = pushing_sheet();
    sheet.apply(Update::Pushed(Err(Box::new(Outcome::Stopped {
        cause: Cause::Failed("pane_busy".to_owned()),
        try_again: true,
    }))));
    let Stage::Ended(Ended::Stopped { lines, try_again }) = &sheet.stage else {
        panic!("{:?}", sheet.stage);
    };
    assert!(*try_again);
    assert_eq!(lines, &[MOVE_PUSH_BUSY.to_owned()]);
}

#[test]
fn a_refusal_for_size_after_pressing_move_offers_the_push_on_its_page() {
    let mut sheet = sheet();
    ready(&mut sheet, 0, false);
    sheet.begin();
    sheet.apply(Update::Ended {
        index: 0,
        outcome: *too_large(),
    });
    let Stage::Ended(Ended::Refused { too_large, .. }) = &sheet.stage else {
        panic!("{:?}", sheet.stage);
    };
    assert!(*too_large);
    assert!(sheet.begin_push());
}

#[test]
fn an_untrusted_workspace_stays_listed_is_not_preselected_and_cannot_move() {
    let mut sheet = sheet();
    let mut mixed = checked(false);
    mixed.target.workspaces = vec![
        workspace_with("untrusted", "undecided"),
        workspace("trusted"),
    ];
    mixed.target.other_origins = vec![workspace_with("other", "restricted")];
    sheet.apply(Update::Checked {
        index: 0,
        answer: Ok(Box::new(mixed)),
    });
    assert_eq!(sheet.projects().len(), 3);
    assert_eq!(sheet.project, Some(1));
    assert!(sheet.can_move());
    assert_eq!(sheet.choice().unwrap().1.workspace_id, "trusted");

    let not_trusted =
        Some("You haven't trusted this folder on Linux box yet. Trust it there, then move.");
    sheet.choose_project(0);
    assert!(!sheet.can_move() && sheet.choice().is_none());
    assert_eq!(sheet.trust_notice().as_deref(), not_trusted);

    sheet.choose_project(2);
    sheet.confirm_same_repository = true;
    assert!(!sheet.can_move() && sheet.choice().is_none());
    assert_eq!(sheet.trust_notice().as_deref(), not_trusted);
}
