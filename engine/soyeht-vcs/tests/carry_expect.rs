//! The branch a session arrives on, told before its commits are here and planned when they are
//! (contract 26, section 5.3).
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use soyeht_vcs::carry::{self, BranchKind, Error, expect_branch, plan_branch};

#[test]
fn the_branch_a_session_will_arrive_on_is_told_before_its_commits_are_here() {
    let pair = pair();
    let expect = |branch: &str, head: Option<&str>| {
        expect_branch(&pair.target, &rules(), MOVE_ID, branch, head).unwrap()
    };
    // No such branch: the same name, new.
    let plan = expect("feat/none", None);
    assert_eq!(
        (plan.name.as_str(), plan.kind),
        ("feat/none", BranchKind::New)
    );
    // A branch that is free is taken to advance when the head is not here to compare with.
    git(&pair.target, &["branch", "feat/free", "origin/main"]);
    let free = expect("feat/free", Some(&"a".repeat(40)));
    assert!(matches!(free.kind, BranchKind::Advance { .. }));
    // A branch that is checked out never moves: the arrival gets a branch of its own.
    let main = git(&pair.target, &["branch", "--show-current"]);
    let in_use = expect(&main, None);
    assert_eq!(in_use.kind, BranchKind::MoveBranch);
    assert!(in_use.name.starts_with(&format!("soyeht/move/{main}/")));
    // A move id that is not one is refused, as for the plan itself.
    assert!(matches!(
        expect_branch(&pair.target, &rules(), "../x", "feat/none", None),
        Err(Error::ManifestInvalid)
    ));
}

#[test]
fn a_plan_made_for_the_work_never_advances_a_branch_over_a_head_it_does_not_have() {
    let pair = pair();
    git(&pair.target, &["branch", "feat/own", "origin/main"]);
    // The head is not in this repository: nothing proves the branch is behind it.
    let received = carry::Received {
        move_id: MOVE_ID.into(),
        branch: "feat/own".into(),
        head: "a".repeat(40),
        staged: None,
        work: None,
    };
    let plan = plan_branch(&pair.target, &rules(), &received).unwrap();
    assert_eq!(plan.kind, BranchKind::MoveBranch);
    // A branch name or a head git would not take is refused before it reaches git.
    for (branch, head) in [
        ("-x", None),
        ("a..b", None),
        ("feat/own", Some("not-an-id")),
    ] {
        assert!(matches!(
            expect_branch(&pair.target, &rules(), MOVE_ID, branch, head),
            Err(Error::ManifestInvalid)
        ));
    }
}
