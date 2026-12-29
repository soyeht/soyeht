//! Messages other agents sent to a terminal pane (contract 29, R25): which message the strip
//! shows, its words, which buttons are offered, whether the pane counts in the needs-you list,
//! and how `pane.message` events update the pane's list.

use soyeht_protocol::{
    AgentMessageReason, Pane, PaneMode, TerminalMessageItem, TerminalMessageState,
};
use std::collections::HashMap;

/// Per-connection capability and in-flight/failure state for terminal message strip actions.
#[derive(Debug, Default)]
pub(crate) struct Track {
    pub(crate) offered: bool,
    in_flight: HashMap<String, Call>,
    /// What the last call of a pane failed with, and the message it was about.
    failures: HashMap<String, (String, String)>,
}

/// A Paste or Dismiss that runs.
#[derive(Debug)]
struct Call {
    ticket: u64,
    /// The message the strip showed when it began.
    message_id: String,
}

impl Track {
    pub(crate) fn adopt(&mut self, offered: bool) {
        self.offered = offered;
        self.in_flight.clear();
        self.failures.clear();
    }

    pub(crate) fn disconnected(&mut self) {
        self.in_flight.clear();
        self.failures.clear();
    }

    pub(crate) fn begin_call(&mut self, pane_id: &str, message_id: String, ticket: u64) {
        let call = Call { ticket, message_id };
        self.in_flight.insert(pane_id.to_owned(), call);
        self.failures.remove(pane_id);
    }

    /// Ends the pane's call when `ticket` is still the one running: a late answer of an older call
    /// changes nothing.
    pub(crate) fn settle(&mut self, pane_id: &str, ticket: u64, failure: Option<String>) {
        let running = self.in_flight.get(pane_id);
        if running.is_none_or(|call| call.ticket != ticket) {
            return;
        }
        let ended = self.in_flight.remove(pane_id);
        if let (Some(call), Some(failure)) = (ended, failure) {
            let about = (call.message_id, failure);
            self.failures.insert(pane_id.to_owned(), about);
        }
    }

    pub(crate) fn forget_pane(&mut self, pane_id: &str) {
        self.in_flight.remove(pane_id);
        self.failures.remove(pane_id);
    }

    pub(crate) fn clear_failure(&mut self, pane_id: &str) {
        self.failures.remove(pane_id);
    }

    pub(crate) fn is_busy(&self, pane_id: &str) -> bool {
        self.in_flight.contains_key(pane_id)
    }

    /// What the last call failed with, when it was about the message `message_id`.
    pub(crate) fn failure(&self, pane_id: &str, message_id: &str) -> Option<&str> {
        let (about, failure) = self.failures.get(pane_id)?;
        (about == message_id).then_some(failure.as_str())
    }
}

/// What the strip at the top of a terminal pane draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Strip {
    pub message_id: String,
    pub source_pane_id: String,
    pub sender_name: String,
    /// `"{name}: {preview}"` on one line.
    pub line: String,
    /// How many other messages follow the shown one.
    pub more: usize,
    /// Why the message waits, is held, or needs the person.
    pub reason: &'static str,
    pub needs_you: bool,
    pub can_paste: bool,
    pub can_dismiss: bool,
    /// Shown sender's name when that sender has more than one dismissible message.
    pub dismiss_all_from: Option<String>,
    /// True while the buttons rest: a Paste or Dismiss call is running for this pane, or the engine
    /// is out of reach.
    pub busy: bool,
    /// Failure text of the last failed call, until cleared.
    pub failure: Option<String>,
}

/// Whether `state` ends a message so the client drops it from the pane's list.
pub fn is_ended(state: &TerminalMessageState) -> bool {
    matches!(
        state,
        TerminalMessageState::Delivered
            | TerminalMessageState::Unconfirmed
            | TerminalMessageState::Dismissed
            | TerminalMessageState::Expired
            | TerminalMessageState::Closed
    )
}

/// Whether `item` is held for the person to paste by hand.
pub fn is_held(item: &TerminalMessageItem) -> bool {
    item.state == TerminalMessageState::Queued
        && matches!(
            item.reason,
            Some(
                AgentMessageReason::ByHand
                    | AgentMessageReason::Unverified
                    | AgentMessageReason::NoPaste
            )
        )
}

/// Whether `item` makes its pane count in the needs-you list and badge.
pub fn item_needs_you(item: &TerminalMessageItem) -> bool {
    item.state == TerminalMessageState::NeedsYou || is_held(item)
}

/// Whether `pane` has a `needs_you` or held terminal message.
pub fn pane_needs_you(pane: &Pane) -> bool {
    pane.mode == PaneMode::Terminal
        && pane
            .terminal_messages
            .as_deref()
            .unwrap_or_default()
            .iter()
            .any(item_needs_you)
}

/// Summary line for a terminal pane in the needs-you list when a message needs the person.
pub fn needs_you_summary(pane: &Pane) -> Option<String> {
    if pane.mode != PaneMode::Terminal {
        return None;
    }
    let messages = pane.terminal_messages.as_deref()?;
    let item = messages
        .iter()
        .find(|item| item.state == TerminalMessageState::NeedsYou)
        .or_else(|| messages.iter().find(|item| is_held(item)))?;
    Some(headline(item))
}

/// Whether `item` can be shown in the strip (`typing` and `typed` are already on their way).
fn is_shown(item: &TerminalMessageItem) -> bool {
    !matches!(
        item.state,
        TerminalMessageState::Typing | TerminalMessageState::Typed
    )
}

/// The single message the strip shows: first `needs_you`, else first held, else first shown.
pub fn select(messages: &[TerminalMessageItem]) -> Option<&TerminalMessageItem> {
    messages
        .iter()
        .find(|item| item.state == TerminalMessageState::NeedsYou)
        .or_else(|| messages.iter().find(|item| is_held(item)))
        .or_else(|| messages.iter().find(|item| is_shown(item)))
}

/// Whether Dismiss takes `item`.
pub fn can_dismiss(item: &TerminalMessageItem) -> bool {
    matches!(
        item.state,
        TerminalMessageState::Queued
            | TerminalMessageState::Pasted
            | TerminalMessageState::NeedsYou
    )
}

/// Whether Paste takes `item`.
pub fn can_paste(item: &TerminalMessageItem) -> bool {
    item.state == TerminalMessageState::Queued
        && item.reason != Some(AgentMessageReason::NotRunning)
}

/// The smaller line under the preview explaining why the message is here.
pub fn reason_text(item: &TerminalMessageItem) -> &'static str {
    match item.state {
        TerminalMessageState::Queued => match item.reason {
            Some(AgentMessageReason::Busy | AgentMessageReason::TurnEnd) => {
                "Waits for the turn to end"
            }
            Some(AgentMessageReason::Draft) => "Waits: the input line holds a draft",
            Some(AgentMessageReason::Question) => "Waits for your answer to the question",
            Some(AgentMessageReason::Starting) => "Waits for the program to start",
            Some(AgentMessageReason::Behind) => "Waits behind another message",
            Some(AgentMessageReason::NotRunning) => "Waits for the program to run again",
            Some(
                AgentMessageReason::ByHand
                | AgentMessageReason::Unverified
                | AgentMessageReason::NoPaste,
            ) => "Soyeht cannot type it here. Paste it, then press Enter.",
            None | Some(AgentMessageReason::Unknown) => "Waits",
        },
        TerminalMessageState::Pasted => "Pasted. Press Enter in the terminal to send it.",
        TerminalMessageState::NeedsYou => "It may still be in the input line. Check it there.",
        TerminalMessageState::Typing
        | TerminalMessageState::Typed
        | TerminalMessageState::Delivered
        | TerminalMessageState::Unconfirmed
        | TerminalMessageState::Dismissed
        | TerminalMessageState::Expired
        | TerminalMessageState::Closed
        | TerminalMessageState::Unknown => "Waits",
    }
}

/// Builds what the strip shows for `messages`, or `None` when none can be shown.
pub fn strip(messages: &[TerminalMessageItem], busy: bool, failure: Option<&str>) -> Option<Strip> {
    let item = select(messages)?;
    let shown = messages.iter().filter(|other| is_shown(other)).count();
    let from_sender = messages
        .iter()
        .filter(|other| other.source.pane_id == item.source.pane_id && can_dismiss(other))
        .count();
    Some(Strip {
        message_id: item.message_id.clone(),
        source_pane_id: item.source.pane_id.clone(),
        sender_name: item.source.name.clone(),
        line: headline(item),
        more: shown.saturating_sub(1),
        reason: reason_text(item),
        needs_you: item.state == TerminalMessageState::NeedsYou,
        can_paste: can_paste(item),
        can_dismiss: can_dismiss(item),
        dismiss_all_from: (from_sender > 1).then(|| item.source.name.clone()),
        busy,
        failure: failure.map(str::to_owned),
    })
}

/// Applies one `pane.message` event to `pane`.
pub(crate) fn apply_event(pane: &mut Pane, message: TerminalMessageItem) {
    if is_ended(&message.state) {
        if let Some(list) = pane.terminal_messages.as_mut() {
            list.retain(|item| item.message_id != message.message_id);
        }
        return;
    }
    let list = pane.terminal_messages.get_or_insert_with(Vec::new);
    match list
        .iter_mut()
        .find(|item| item.message_id == message.message_id)
    {
        Some(existing) => *existing = message,
        None => list.push(message),
    }
    // As the snapshot has them: the open ones first, each in the order of acceptance.
    list.sort_by_key(|item| item.state == TerminalMessageState::Pasted);
}

fn headline(item: &TerminalMessageItem) -> String {
    let preview = item.preview.replace(['\r', '\n'], " ");
    format!("{}: {preview}", item.source.name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Event, Snapshot, State,
        testing::{event, pane, pane_json, workspace},
    };
    use serde_json::json;
    use soyeht_protocol::{AgentMessageSource, EngineCapability, EventName, PaneState};

    fn item(
        id: &str,
        sender_id: &str,
        sender: &str,
        state: TerminalMessageState,
        reason: Option<AgentMessageReason>,
    ) -> TerminalMessageItem {
        TerminalMessageItem {
            message_id: id.to_owned(),
            prompt_id: format!("p-{id}"),
            source: AgentMessageSource {
                pane_id: sender_id.to_owned(),
                name: sender.to_owned(),
                harness: "worker-harness".to_owned(),
                kind: None,
                workspace_name: None,
            },
            state,
            reason,
            preview: format!("hello {id}"),
            accepted_at: "2026-12-28T00:00:00Z".to_owned(),
            attempts: 0,
        }
    }

    fn connected_with(capable: bool, messages: Option<Vec<TerminalMessageItem>>) -> State {
        let mut t = pane("t1", "w", "terminal");
        t.state = PaneState::Idle;
        t.terminal_messages = messages;
        let capabilities = if capable {
            vec![serde_json::to_value(EngineCapability::TerminalMessages).unwrap()]
        } else {
            Vec::new()
        };
        let mut state = State::default();
        state.apply(Event::Connected(Snapshot {
            workspaces: vec![workspace("w")],
            panes: vec![t],
            capabilities,
            ..Snapshot::default()
        }));
        state
    }

    #[test]
    fn event_adds_updates_and_drops_while_pane_update_keeps_and_snapshot_replaces() {
        let mut state = connected_with(true, None);
        assert!(state.terminal_message_strip("t1").is_none());

        let m1 = item(
            "m:1",
            "s1",
            "Chief",
            TerminalMessageState::Queued,
            Some(AgentMessageReason::Busy),
        );
        state.apply(event(
            EventName::PaneMessage,
            json!({"paneId": "t1", "message": m1}),
        ));
        let shown = state.terminal_message_strip("t1").unwrap();
        assert_eq!(shown.message_id, "m:1");
        assert_eq!(shown.reason, "Waits for the turn to end");

        // pane.updated without terminalMessages keeps the list.
        let mut updated = pane_json("t1", "w", "terminal");
        updated["name"] = json!("renamed");
        state.apply(event(
            EventName::PaneUpdated,
            json!({"eventId": "2", "at": "now", "pane": updated}),
        ));
        assert_eq!(
            state.terminal_message_strip("t1").unwrap().message_id,
            "m:1"
        );

        // pane.message updates an existing item in place.
        let m1_pasted = item("m:1", "s1", "Chief", TerminalMessageState::Pasted, None);
        state.apply(event(
            EventName::PaneMessage,
            json!({"paneId": "t1", "message": m1_pasted}),
        ));
        let shown = state.terminal_message_strip("t1").unwrap();
        assert_eq!(shown.more, 0);
        assert_eq!(
            shown.reason,
            "Pasted. Press Enter in the terminal to send it."
        );

        // One still open is shown before it, as the snapshot has them.
        let m2 = item("m:2", "s1", "Chief", TerminalMessageState::Queued, None);
        state.apply(event(
            EventName::PaneMessage,
            json!({"paneId": "t1", "message": m2}),
        ));
        assert_eq!(
            state.terminal_message_strip("t1").unwrap().message_id,
            "m:2"
        );

        // Ended states drop the item.
        for ended in [
            TerminalMessageState::Delivered,
            TerminalMessageState::Unconfirmed,
            TerminalMessageState::Dismissed,
            TerminalMessageState::Expired,
            TerminalMessageState::Closed,
        ] {
            let mut s = connected_with(
                true,
                Some(vec![item(
                    "m:1",
                    "s1",
                    "Chief",
                    TerminalMessageState::Queued,
                    None,
                )]),
            );
            let done = item("m:1", "s1", "Chief", ended, None);
            s.apply(event(
                EventName::PaneMessage,
                json!({"paneId": "t1", "message": done}),
            ));
            assert!(s.terminal_message_strip("t1").is_none());
        }

        // A new snapshot replaces the list.
        let mut fresh = pane("t1", "w", "terminal");
        fresh.terminal_messages = Some(vec![item(
            "m:2",
            "s2",
            "Worker",
            TerminalMessageState::Queued,
            Some(AgentMessageReason::Draft),
        )]);
        state.apply(Event::Connected(Snapshot {
            workspaces: vec![workspace("w")],
            panes: vec![fresh],
            capabilities: vec![serde_json::to_value(EngineCapability::TerminalMessages).unwrap()],
            ..Snapshot::default()
        }));
        let shown = state.terminal_message_strip("t1").unwrap();
        assert_eq!(shown.message_id, "m:2");
        assert_eq!(shown.more, 0);
    }

    #[test]
    fn without_capability_nothing_is_shown() {
        let state = connected_with(
            false,
            Some(vec![item(
                "m:1",
                "s1",
                "Chief",
                TerminalMessageState::NeedsYou,
                None,
            )]),
        );
        assert!(state.terminal_message_strip("t1").is_none());
    }

    /// The strip of one message gives `words` and offers Paste and Dismiss as `buttons` says.
    fn says(
        state: TerminalMessageState,
        reason: Option<AgentMessageReason>,
        words: &str,
        buttons: (bool, bool),
    ) {
        let told = format!("{state:?} {reason:?}");
        let shown = strip(&[item("m:x", "s1", "A", state, reason)], false, None).unwrap();
        assert_eq!(shown.reason, words, "{told}");
        assert_eq!((shown.can_paste, shown.can_dismiss), buttons, "{told}");
    }

    #[test]
    fn selection_priority_words_and_buttons_follow_every_state_and_reason() {
        let waiting = item(
            "m:1",
            "s1",
            "Alice",
            TerminalMessageState::Queued,
            Some(AgentMessageReason::Busy),
        );
        let held = item(
            "m:2",
            "s1",
            "Alice",
            TerminalMessageState::Queued,
            Some(AgentMessageReason::ByHand),
        );
        let needs = item("m:3", "s2", "Bob", TerminalMessageState::NeedsYou, None);

        // First needs_you beats held and waiting.
        let s = strip(&[waiting.clone(), held.clone(), needs.clone()], false, None).unwrap();
        assert_eq!(s.message_id, "m:3");
        assert_eq!(s.more, 2);
        assert!(!s.can_paste && s.can_dismiss && s.dismiss_all_from.is_none());

        // Without needs_you, first held beats waiting; same sender has 2 dismissible -> dismiss all.
        let s = strip(&[waiting, held], false, None).unwrap();
        assert_eq!(s.message_id, "m:2");
        assert_eq!(s.more, 1);
        assert!(s.can_paste && s.can_dismiss);
        assert_eq!(s.dismiss_all_from.as_deref(), Some("Alice"));

        use AgentMessageReason as R;
        use TerminalMessageState as S;
        let by_hand = "Soyeht cannot type it here. Paste it, then press Enter.";
        let queued = [
            (Some(R::Busy), "Waits for the turn to end"),
            (Some(R::TurnEnd), "Waits for the turn to end"),
            (Some(R::Draft), "Waits: the input line holds a draft"),
            (Some(R::Question), "Waits for your answer to the question"),
            (Some(R::Starting), "Waits for the program to start"),
            (Some(R::Behind), "Waits behind another message"),
            (Some(R::NotRunning), "Waits for the program to run again"),
            (Some(R::ByHand), by_hand),
            (Some(R::Unverified), by_hand),
            (Some(R::NoPaste), by_hand),
            (Some(R::Unknown), "Waits"),
            (None, "Waits"),
        ];
        for (reason, words) in queued {
            let paste = reason != Some(R::NotRunning);
            says(S::Queued, reason, words, (paste, true));
        }
        let pasted = "Pasted. Press Enter in the terminal to send it.";
        says(S::Pasted, None, pasted, (false, true));
        let check = "It may still be in the input line. Check it there.";
        says(S::NeedsYou, None, check, (false, true));
        says(S::Unknown, None, "Waits", (false, false));
    }

    #[test]
    fn typing_and_typed_messages_get_no_strip_and_do_not_count_in_more() {
        let typing = item("m:1", "s1", "Alice", TerminalMessageState::Typing, None);
        let typed = item("m:2", "s1", "Alice", TerminalMessageState::Typed, None);
        let waiting = item(
            "m:3",
            "s2",
            "Bob",
            TerminalMessageState::Queued,
            Some(AgentMessageReason::Busy),
        );
        let held = item(
            "m:4",
            "s2",
            "Bob",
            TerminalMessageState::Queued,
            Some(AgentMessageReason::ByHand),
        );
        assert!(strip(std::slice::from_ref(&typing), false, None).is_none());
        assert!(strip(std::slice::from_ref(&typed), false, None).is_none());
        assert!(strip(&[typing.clone(), typed.clone()], false, None).is_none());

        let one = strip(&[typing.clone(), waiting.clone()], false, None).unwrap();
        assert_eq!(one.message_id, "m:3");
        assert_eq!(one.more, 0);

        let two = strip(&[typing, typed, waiting, held], false, None).unwrap();
        assert_eq!(two.message_id, "m:4");
        assert_eq!(two.more, 1);
    }

    #[test]
    fn needs_you_and_held_messages_count_in_needs_you_while_waiting_does_not() {
        let waiting = connected_with(
            true,
            Some(vec![item(
                "m:1",
                "s1",
                "Chief",
                TerminalMessageState::Queued,
                Some(AgentMessageReason::Busy),
            )]),
        );
        assert_eq!(waiting.needs_you_count(), 0);
        assert!(waiting.needs_you_rows().is_empty());

        for msg in [
            item(
                "m:2",
                "s1",
                "Chief",
                TerminalMessageState::Queued,
                Some(AgentMessageReason::ByHand),
            ),
            item("m:3", "s1", "Chief", TerminalMessageState::NeedsYou, None),
        ] {
            let state = connected_with(true, Some(vec![msg]));
            assert_eq!(state.needs_you_count(), 1);
            let rows = state.needs_you_rows();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].pane_id, "t1");
            assert_eq!(rows[0].state, crate::needs_you::State::NeedsYou);
        }
    }

    #[test]
    fn paste_and_dismiss_commands_serialize_and_clear_busy_on_outcome() {
        use crate::commands::{Command, outcome, request};

        let paste = Command::PasteTerminalMessage {
            pane_id: "t1".into(),
            message_id: "m:F8C1".into(),
            ticket: 7,
        };
        let body = serde_json::to_value(request(&paste).unwrap()).unwrap();
        assert_eq!(body["method"], "pane.message.paste");
        assert_eq!(body["params"]["messageId"], "m:F8C1");
        let done = outcome(
            &paste,
            json!({
                "messageId": "m:F8C1",
                "state": "pasted",
                "acceptedBytes": 12,
                "complete": true
            }),
        )
        .unwrap()
        .unwrap();

        let dismiss = Command::DismissTerminalMessage {
            pane_id: "t1".into(),
            message_id: None,
            source_pane_id: Some("s1".into()),
            ticket: 8,
        };
        let body = serde_json::to_value(request(&dismiss).unwrap()).unwrap();
        assert_eq!(body["method"], "pane.message.dismiss");
        assert_eq!(body["params"]["sourcePaneId"], "s1");

        let mut state = connected_with(
            true,
            Some(vec![item(
                "m:F8C1",
                "s1",
                "Chief",
                TerminalMessageState::Queued,
                None,
            )]),
        );
        state.begin_terminal_message_call("t1", 7);
        assert!(state.terminal_message_strip("t1").unwrap().busy);
        state.apply(
            dismiss
                .failure(&crate::Error::Timeout("late".into()))
                .unwrap(),
        );
        let strip = state.terminal_message_strip("t1").unwrap();
        assert!(strip.busy, "the answer of another call ended this one");
        assert_eq!(strip.failure, None);
        state.apply(done);
        assert!(!state.terminal_message_strip("t1").unwrap().busy);

        // The message of a refused call ends, and the next one is not told of that refusal.
        state.begin_terminal_message_call("t1", 8);
        let refused = dismiss.failure(&crate::Error::Timeout("late".into()));
        state.apply(refused.unwrap());
        assert!(
            state
                .terminal_message_strip("t1")
                .unwrap()
                .failure
                .is_some()
        );
        for (id, now) in [
            ("m:NEXT", TerminalMessageState::Queued),
            ("m:F8C1", TerminalMessageState::Expired),
        ] {
            let message = item(id, "s1", "Chief", now, None);
            state.apply(event(
                EventName::PaneMessage,
                json!({"eventId": "1", "at": "now", "paneId": "t1", "message": message}),
            ));
        }
        let next = state.terminal_message_strip("t1").unwrap();
        assert_eq!((next.message_id.as_str(), next.failure), ("m:NEXT", None));

        // With the engine out of reach the strip stays and its buttons rest.
        assert!(!next.busy);
        state.apply(Event::Disconnected("gone".into()));
        assert!(state.terminal_message_strip("t1").unwrap().busy);
    }
}
