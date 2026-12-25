//! The prompts that wait when a session moves (contract 26, sections 6.4 and 9.2). One that has its
//! row already goes as waiting only: the other computer gives rows and prompts ids of its own, and
//! would give the row to the new session as delivered and write a second one when the prompt runs.

use super::harness_switch_first_turn::{
    WAITING, asked_at, assert_back_with_their_rows, queue_texts, resume_and_wait_for_both,
    switch_with_two_waiting, wait_for_the_prompts_back,
};
use super::move_arrival::{Pair, pair};
use super::move_native::{arrival_session, arrive, start};
use super::move_source::{prepare, status, updated};
use super::*;

const NOTICE: &str = "Sign-in is required";

/// A pair whose source switched its agent with two prompts waiting. The new agent asked for sign-in
/// instead of answering, so they came back, with their rows and the notice after them.
fn with_returned_prompts(name: &str) -> Pair {
    let mut pair = pair(name);
    pair.from.wait_state(&pair.pane, "idle");
    pair.source.install_switch_harnesses();
    pair.target.install_switch_harnesses();
    let next = pair.source.path.join("next-native");
    fs::create_dir_all(&next).unwrap();
    fs::write(next.join("first-turn"), "auth-expired-with-chunk").unwrap();
    switch_with_two_waiting(&mut pair.from, &pair.pane);
    wait_for_the_prompts_back(&mut pair.from, &pair.pane);
    pair
}

fn said(items: &[Value], start: &str) -> usize {
    items
        .iter()
        .filter(|item| {
            let text = item["text"].as_str().unwrap_or_default();
            text.starts_with(start)
        })
        .count()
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

/// The new session was given the conversation without `texts`, and ran each of them once.
fn assert_ran_after_the_package(pair: &mut Pair, pane: &str, folder: &str, texts: &[&str]) {
    let session = arrival_session(pair, pane);
    let file = pair.target.path.join(folder);
    let file = file.join(format!("{session}.json"));
    eventually("the prompts did not run once each", || {
        let saved: Value = fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let turns = saved["history"].as_array().cloned().unwrap_or_default();
        let asked: Vec<&str> = turns.iter().filter_map(|turn| turn[0].as_str()).collect();
        let (package, prompts) = asked.split_first().ok_or("nothing ran")?;
        assert!(package.contains("hello"), "{package}");
        for text in texts {
            assert!(!package.contains(text), "{text} is delivered: {package}");
        }
        if prompts == texts {
            Ok(())
        } else {
            Err(format!("{prompts:?}"))
        }
    });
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

/// What the move leaves out of what it sends is still on the source, which goes on as it was.
#[test]
fn a_move_cancelled_at_the_source_leaves_the_waiting_prompts_with_their_rows() {
    let mut pair = with_returned_prompts("waiting-cancelled");
    let pane = pair.pane.clone();
    let before = assert_back_with_their_rows(&mut pair.from, &pane);
    assert_eq!(said(&before, NOTICE), 1, "{before:?}");
    prepare(&mut pair.from, &pane, "waiting-cancelled");
    updated(&mut pair.from, "waiting-cancelled", "prepared");
    pair.from.call(
        "move.cancel",
        json!({"moveId":"waiting-cancelled","idempotencyKey":"cancel"}),
    );
    pair.from.wait_state(&pane, "idle");
    let state = status(&mut pair.from, "waiting-cancelled")["state"].clone();
    assert_eq!(state, "released");

    let after = assert_back_with_their_rows(&mut pair.from, &pane);
    assert_eq!(said(&after, NOTICE), 1, "{after:?}");
    for item in &before {
        let kept = after.iter().filter(|row| row["localId"] == item["localId"]);
        assert_eq!(kept.count(), 1, "{item} is gone: {after:?}");
    }
    resume_and_wait_for_both(&mut pair.from, &pane);
}
