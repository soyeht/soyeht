//! What a session that opens, or a conversation started over, does to what a pane holds.

use super::tests::notification;
use crate::{Command, Effect, Event, snapshot::Snapshot, state::State, testing::pane};
use serde_json::json;
use soyeht_protocol::{EventName, TranscriptMessage};

fn said(seq: &str, text: &str) -> TranscriptMessage {
    serde_json::from_value(
        json!({"localId": text, "generation": 1, "seq": seq, "role": "user",
        "kind": "message", "text": text, "complete": true}),
    )
    .unwrap()
}

fn page(items: Vec<TranscriptMessage>, epoch: u64) -> Event {
    Event::Transcript {
        pane_id: "a".into(),
        items,
        next_cursor: None,
        newest: true,
        epoch,
    }
}

/// A pane holding one message of the conversation, read from the engine.
fn holding_a_message() -> State {
    let mut state = State::default();
    state.apply(Event::Connected(Snapshot {
        panes: vec![pane("a", "w", "agent")],
        ..Snapshot::default()
    }));
    state.apply(page(vec![said("1", "old question")], 0));
    state
}

fn session_started() -> Event {
    notification(
        EventName::PaneSessionStarted,
        json!({"eventId": "9", "at": "now", "paneId": "a", "harness": "h", "version": "1",
               "sessionId": "s", "generation": 2, "options": []}),
    )
}

fn read_epoch(effects: &[Effect]) -> u64 {
    effects
        .iter()
        .find_map(|effect| match effect {
            Effect::LoadTranscript { epoch, .. } => Some(*epoch),
            _ => None,
        })
        .expect("the conversation is read")
}

/// As on the Mac: the page read for a session that opened is the conversation, so one that
/// started over (`pane.session.reset`) is not drawn under the messages it dropped.
#[test]
fn a_session_that_opens_replaces_the_conversation_with_what_the_engine_keeps() {
    let mut state = holding_a_message();

    let epoch = read_epoch(&state.apply(session_started()));
    // Until the page lands the person goes on seeing what was there.
    assert_eq!(state.agent("a").unwrap().messages().len(), 1);

    state.apply(page(Vec::new(), epoch));
    assert!(state.agent("a").unwrap().messages().is_empty());
    // The next page adds to the conversation again.
    state.apply(page(vec![said("3", "new question")], epoch));
    state.apply(page(vec![said("4", "another")], epoch));
    assert_eq!(state.agent("a").unwrap().messages().len(), 2);
}

/// `pane.session_reset` is the engine saying the transcript is empty: nothing waits for a new
/// session, which may never open.
#[test]
fn a_conversation_started_over_is_gone_at_once() {
    let mut state = holding_a_message();

    let effects = state.apply(notification(
        EventName::PaneSessionReset,
        json!({"eventId": "9", "at": "now", "paneId": "a", "generation": 2}),
    ));
    assert!(state.agent("a").unwrap().messages().is_empty());
    let epoch = read_epoch(&effects);

    // A page of earlier messages asked for before the reset is of the dropped conversation.
    state.apply(Event::Transcript {
        pane_id: "a".into(),
        items: vec![said("0", "older question")],
        next_cursor: None,
        newest: false,
        epoch: 0,
    });
    assert!(state.agent("a").unwrap().messages().is_empty());
    state.apply(page(vec![said("3", "new question")], epoch));
    assert_eq!(state.agent("a").unwrap().messages().len(), 1);
}

#[test]
fn the_reply_to_a_reset_reads_the_conversation_that_replaced_it() {
    let mut state = holding_a_message();

    let effects = state.apply(Event::ConversationStartedOver {
        pane_id: "a".into(),
    });
    state.apply(page(Vec::new(), read_epoch(&effects)));
    assert!(state.agent("a").unwrap().messages().is_empty());
}

/// A reset made while the window was away sends no event: the snapshot's pane says the process
/// changed, and the page read for it is the conversation.
#[test]
fn a_reconnect_after_a_missed_reset_shows_only_the_new_conversation() {
    let mut state = holding_a_message();
    state.apply(notification(
        EventName::PaneSessionLost,
        json!({"eventId": "9", "at": "now", "paneId": "a", "reason": "the process ended",
               "recovery": "resumed"}),
    ));
    assert!(state.agent("a").unwrap().notice.is_some());
    state.apply(Event::Disconnected("away".into()));

    let mut restarted = pane("a", "w", "agent");
    restarted.generation += 1;
    let effects = state.apply(Event::Connected(Snapshot {
        panes: vec![restarted],
        ..Snapshot::default()
    }));
    state.apply(page(vec![said("3", "new question")], read_epoch(&effects)));

    let messages = state.agent("a").unwrap().messages();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].local_id, "new question");
    assert_eq!(state.agent("a").unwrap().notice, None);
}

/// The page a session start asks for is enough for a pane on screen.
#[test]
fn a_pane_on_screen_is_read_once_when_its_session_opens() {
    let mut state = holding_a_message();
    state.agents.get_mut("a").unwrap().set_shown(true);

    read_epoch(&state.apply(session_started()));

    assert!(state.refill_transcript("a").is_none());
}

/// A pane nothing follows asks again when it is shown, if the read that was to replace what it
/// holds failed.
#[test]
fn a_replacement_whose_read_failed_is_read_when_the_pane_is_shown() {
    let mut state = holding_a_message();
    state.apply(session_started());
    state.apply(Event::TranscriptFailed {
        pane_id: "a".into(),
    });

    state.agents.get_mut("a").unwrap().set_shown(true);
    let Some(Command::LoadTranscript { epoch, .. }) = state.refill_transcript("a") else {
        panic!("the replacement is read again");
    };
    state.apply(page(Vec::new(), epoch));
    assert!(state.agent("a").unwrap().messages().is_empty());
}

#[test]
fn a_started_session_ends_a_failed_sign_in() {
    let mut state = holding_a_message();
    state.apply(notification(
        EventName::PaneNeedsLogin,
        json!({"eventId": "1", "at": "now", "paneId": "a", "harness": "h",
               "authMethods": [{"id": "m", "name": "Account", "terminal": true}]}),
    ));
    state.apply(notification(
        EventName::PaneAuthFinished,
        json!({"eventId": "2", "at": "now", "paneId": "a", "ok": false, "reason": "Cancelled"}),
    ));
    state.apply(session_started());
    let cards = &state.agent("a").unwrap().cards;
    assert_eq!(cards.sign_in_failure, None);
    assert!(cards.auth_methods.is_empty());
}
