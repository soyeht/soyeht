//! "Push the branch" (contract 26, sections 8.4 and 9.2, slice M14): the source pushes the pane's
//! branch to its origin when the person asks, so that a move that was too large has the commits on
//! origin and a smaller bundle. Real git over a bare origin.

use super::move_arrival::{Pair, pair};
use super::move_check::git;
use super::*;

/// A pair whose source may push to an origin that is a path, which only a test has.
fn pair_to_push(name: &str) -> Pair {
    let pair = pair(name);
    fs::write(pair.source.path.join("test-clone-local-origins"), "").unwrap();
    pair
}

fn push(pair: &mut Pair, key: &str) -> Value {
    let pane = pair.pane.clone();
    pair.from
        .request("move.push", json!({"paneId":pane,"idempotencyKey":key}))
}

#[test]
fn the_branch_is_pushed_when_the_person_asks_and_asking_again_answers_the_same() {
    let mut pair = pair_to_push("push-branch");
    let origin = pair.origin.clone();
    let before = git(&origin, &["rev-parse", "main"]);
    let head = git(&pair.work, &["rev-parse", "HEAD"]);
    assert_ne!(before, head, "the source has a commit origin does not");
    let pushed = push(&mut pair, "push-one");
    assert_eq!(pushed["result"]["branch"], "main", "{pushed}");
    assert_eq!(pushed["result"]["head"], head);
    assert_eq!(git(&origin, &["rev-parse", "main"]), head);
    // What was not committed stays here and goes nowhere.
    let again = push(&mut pair, "push-one");
    assert_eq!(again["result"], pushed["result"]);
}

#[test]
fn a_push_that_origin_refuses_is_a_refusal_with_no_words_of_git() {
    let mut pair = pair_to_push("push-refused");
    fs::remove_dir_all(&pair.origin).unwrap();
    let refused = push(&mut pair, "push-two");
    assert_eq!(
        refused["error"]["data"]["kind"], "move_refused",
        "{refused}"
    );
    assert_eq!(refused["error"]["data"]["moveReason"], "push_failed");
    assert_eq!(refused["error"]["data"]["side"], "source");
    let text = refused.to_string();
    assert!(!text.contains("origin.git"), "{text}");
}

#[test]
fn a_pane_that_does_not_exist_is_not_pushed() {
    let mut pair = pair_to_push("push-nobody");
    let response = pair.from.request(
        "move.push",
        json!({"paneId":uuid::Uuid::new_v4().to_string(),"idempotencyKey":"push-three"}),
    );
    assert_eq!(response["error"]["data"]["kind"], "not_found", "{response}");
}

#[test]
fn a_hook_of_the_repository_does_not_run_and_the_reasons_git_has_stay_what_they_are() {
    let mut pair = pair_to_push("push-hooks");
    // The repository names a directory of hooks of its own, and its pre-push hook says it ran.
    let hooks = pair.work.join("my-hooks");
    fs::create_dir_all(&hooks).unwrap();
    let ran = pair.work.join("hook-ran");
    let script = hooks.join("pre-push");
    fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{}'\nexit 1\n", ran.display()),
    )
    .unwrap();
    #[cfg(unix)]
    std::process::Command::new("chmod")
        .arg("+x")
        .arg(&script)
        .status()
        .unwrap();
    git(
        &pair.work,
        &["config", "core.hooksPath", hooks.to_str().unwrap()],
    );
    let head = git(&pair.work, &["rev-parse", "HEAD"]);
    let pushed = push(&mut pair, "push-hooked");
    assert_eq!(pushed["result"]["head"], head, "{pushed}");
    assert!(!ran.exists(), "a hook of the repository ran");
    // A head that is detached is that refusal, and not "could not be pushed".
    git(&pair.work, &["checkout", "-q", "--detach"]);
    let detached = push(&mut pair, "push-detached");
    assert_eq!(
        detached["error"]["data"]["moveReason"], "detached_head",
        "{detached}"
    );
}

#[test]
fn a_second_push_of_the_pane_while_one_runs_is_busy() {
    let mut pair = pair_to_push("push-busy");
    fs::write(pair.source.path.join("test-move-push-delay-ms"), "1500").unwrap();
    let pane = pair.pane.clone();
    let first = pair.from.send(
        "move.push",
        json!({"paneId":pane,"idempotencyKey":"push-first"}),
    );
    let mut other = pair.source.subscribed_client();
    let busy = other.request(
        "move.push",
        json!({"paneId":pane,"idempotencyKey":"push-second"}),
    );
    assert_eq!(busy["error"]["data"]["kind"], "pane_busy", "{busy}");
    let done = pair.from.wait(first);
    assert_eq!(done["result"]["branch"], "main", "{done}");
}
