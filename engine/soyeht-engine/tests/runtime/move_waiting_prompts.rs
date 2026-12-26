//! The prompts that wait when a session moves (contract 26, sections 6.4 and 9.2). One that has its
//! row already goes as waiting only: the other computer gives rows and prompts ids of its own, and
//! would give the row to the new session as delivered and write a second one when the prompt runs.

use super::harness_switch_first_turn::{
    WAITING, asked_at, assert_back_with_their_rows, assert_each_ran_once_after_the_package,
    queue_texts, resume_and_wait_for_both, switch_with_two_waiting, wait_for_the_prompts_back,
};
use super::move_arrival::{Pair, pair};
use super::move_native::{arrival_session, arrive, start};
use super::move_source::{prepare, updated};
use super::*;

const NOTICE: &str = "Sign-in is required";

/// A pair whose source switched its agent with two prompts waiting. The new agent asked for sign-in
/// instead of answering, so they came back, with their rows and the notice after them.
fn with_returned_prompts(name: &str) -> Pair {
    let mut pair = pair(name);
    pair.from.wait_state(&pair.pane, "idle");
    pair.source.install_switch_harnesses();
    pair.target.install_switch_harnesses();
    // A computer can run a harness of a move once a session of it was open there.
    let workspace = json!(pair.workspace);
    let used = create_agent_pane(&mut pair.to, &workspace, "next-agent");
    arrival_session(&mut pair, &used);
    let next = pair.source.path.join("next-native");
    fs::create_dir_all(&next).unwrap();
    fs::write(next.join("first-turn"), "auth-expired-with-chunk").unwrap();
    switch_with_two_waiting(&mut pair.from, &pair.pane);
    wait_for_the_prompts_back(&mut pair.from, &pair.pane);
    pair
}

/// The prompts `texts` arrived as waiting ones, held and with no row.
fn assert_only_waiting(pair: &mut Pair, pane: &str, texts: &[&str]) {
    assert_eq!(queue_texts(&mut pair.to, pane), texts);
    assert_eq!(pair.to.pane(pane)["agent"]["queuePaused"], true);
    let items = transcript_items(&mut pair.to, pane);
    assert_eq!(asked_at(&items, "hello").len(), 1, "{items:?}");
    for text in texts {
        assert!(asked_at(&items, text).is_empty(), "{text}: {items:?}");
    }
}

/// The new session of the arrival was given the earlier conversation without `texts`, and ran each
/// of them once.
fn assert_ran_after_the_package(pair: &mut Pair, pane: &str, folder: &str, texts: &[&str]) {
    let session = arrival_session(pair, pane);
    let target = &pair.target;
    let package = assert_each_ran_once_after_the_package(target, (folder, &session), texts);
    assert!(package.contains("hello"), "{package}");
}

#[test]
fn prompts_that_came_back_from_a_switch_move_as_waiting_and_have_one_row_after_they_ran() {
    let mut pair = with_returned_prompts("waiting-returned");
    let pane = arrive(&mut pair, "waiting-returned");
    assert_only_waiting(&mut pair, &pane, &WAITING);
    start(&mut pair, "waiting-returned");
    pair.to.wait_state(&pane, "idle");
    resume_and_wait_for_both(&mut pair.to, &pane);
    assert_ran_after_the_package(&mut pair, &pane, "next-native", &WAITING);
}

#[test]
fn a_prompt_that_waits_for_sign_in_moves_as_waiting_and_has_one_row_after_it_ran() {
    let mut pair = pair("waiting-sign-in");
    let source = pair.pane.clone();
    // The agent asks for sign-in in the turn before it, so the last one is written while it waits.
    for text in ["slow", "auth-expired", "waiting prompt"] {
        pair.from.call(
            "pane.prompt",
            json!({"paneId":source,"text":text,"idempotencyKey":text}),
        );
    }
    wait_for_transcript(&mut pair.from, &source, "no notice", |item| {
        item["text"].as_str().unwrap().starts_with(NOTICE)
    });
    let items = transcript_items(&mut pair.from, &source);
    assert_eq!(asked_at(&items, "waiting prompt").len(), 1, "{items:?}");

    let pane = arrive(&mut pair, "waiting-sign-in");
    assert_only_waiting(&mut pair, &pane, &["waiting prompt"]);
    start(&mut pair, "waiting-sign-in");
    pair.to.wait_state(&pane, "idle");
    pair.to.call(
        "pane.queue.resume",
        json!({"paneId":pane,"idempotencyKey":"resume"}),
    );
    wait_for_transcript(&mut pair.to, &pane, "the prompt did not run", |item| {
        item["text"] == "Echo: waiting prompt"
    });
    let items = transcript_items(&mut pair.to, &pane);
    assert_eq!(asked_at(&items, "waiting prompt").len(), 1, "{items:?}");
    assert_ran_after_the_package(&mut pair, &pane, "native", &["waiting prompt"]);
}

/// What the move leaves out of what it sends stays on the source. After the cancel the agent loads
/// its session again, which replaces the transcript as any restart does: each prompt still waits,
/// and has one row when it ran.
#[test]
fn a_move_cancelled_at_the_source_loses_no_waiting_prompt() {
    let mut pair = with_returned_prompts("waiting-cancelled");
    let pane = pair.pane.clone();
    let before = assert_back_with_their_rows(&mut pair.from, &pane);
    prepare(&mut pair.from, &pane, "waiting-cancelled");
    updated(&mut pair.from, "waiting-cancelled", "prepared");
    let prepared = assert_back_with_their_rows(&mut pair.from, &pane);
    assert_eq!(prepared, before);

    pair.from.call(
        "move.cancel",
        json!({"moveId":"waiting-cancelled","idempotencyKey":"cancel"}),
    );
    pair.from.wait_state(&pane, "idle");
    assert_eq!(queue_texts(&mut pair.from, &pane), WAITING);
    resume_and_wait_for_both(&mut pair.from, &pane);
}
