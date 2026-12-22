//! What a session that opens does to the conversation a pane holds.

use super::tests::notification;
use crate::{Effect, Event, snapshot::Snapshot, state::State, testing::pane};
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

/// As on the Mac: the page read for a session that opened is the conversation, so one that
/// started over (`pane.session.reset`) is not drawn under the messages it dropped.
#[test]
fn a_session_that_opens_replaces_the_conversation_with_what_the_engine_keeps() {
    let mut state = State::default();
    state.apply(Event::Connected(Snapshot {
        panes: vec![pane("a", "w", "agent")],
        ..Snapshot::default()
    }));
    state.apply(page(vec![said("1", "old question")], 0));

    let effects = state.apply(notification(
        EventName::PaneSessionStarted,
        json!({"eventId": "9", "at": "now", "paneId": "a", "harness": "h", "version": "1",
               "sessionId": "s", "generation": 2, "options": []}),
    ));
    let epoch = effects
        .iter()
        .find_map(|effect| match effect {
            Effect::LoadTranscript { epoch, .. } => Some(*epoch),
            _ => None,
        })
        .expect("a session that opens is read");
    // Until the page lands the person goes on seeing what was there.
    assert_eq!(state.agent("a").unwrap().messages().len(), 1);

    state.apply(page(Vec::new(), epoch));
    assert!(state.agent("a").unwrap().messages().is_empty());
    // The next page adds to the conversation again.
    state.apply(page(vec![said("3", "new question")], epoch));
    state.apply(page(vec![said("4", "another")], epoch));
    assert_eq!(state.agent("a").unwrap().messages().len(), 2);
}
