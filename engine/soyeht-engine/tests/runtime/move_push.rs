//! "Push the branch" (contract 26, sections 8.4 and 9.2, slice M14): the source pushes the pane's
//! branch to its origin when the person asks, so that a move that was too large has the commits on
//! origin and a smaller bundle. Real git over a bare origin.

use super::move_arrival::{Pair, pair};
use super::move_check::git;
use super::*;

fn push(pair: &mut Pair, key: &str) -> Value {
    let pane = pair.pane.clone();
    pair.from
        .request("move.push", json!({"paneId":pane,"idempotencyKey":key}))
}

#[test]
fn the_branch_is_pushed_when_the_person_asks_and_asking_again_answers_the_same() {
    let mut pair = pair("push-branch");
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
    let mut pair = pair("push-refused");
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
    let mut pair = pair("push-nobody");
    let response = pair.from.request(
        "move.push",
        json!({"paneId":uuid::Uuid::new_v4().to_string(),"idempotencyKey":"push-three"}),
    );
    assert_eq!(response["error"]["data"]["kind"], "not_found", "{response}");
}
