//! A message one agent pane sends another, shown on both headers for a moment (ADR 0188). This is
//! the Mac's `AgentMessageFlowStore`: the `pane.queued` event of the recipient names the sender
//! and the recipient, the sender's header reads `→ <recipient>`, the recipient's reads
//! `← <sender>` and its pane is lit. The cases both clients pass are
//! `contracts/vectors/agent-message-flow.json`.

use crate::{cards::agent_message_name, timestamp};
use soyeht_protocol::{PaneQueuedEvent, client_policy::MESSAGE_FLOW_MS};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// What the chip says when the engine did not name the other pane.
const UNNAMED_PEER: &str = "agent";

/// How long a message stays on the headers, the same on every client.
const HOLD: Duration = Duration::from_millis(MESSAGE_FLOW_MS);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// This pane wrote the message: the chip points at the recipient.
    Sent,
    /// This pane received it: the chip points back at the sender and the pane is lit.
    Received,
}

/// One header's side of a message: the pane, which way the message went for it, and the other pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct End {
    pub pane_id: String,
    pub direction: Direction,
    pub peer: String,
}

impl End {
    /// The chip: an arrow away from this pane for the sender, towards it for the recipient.
    pub fn text(&self) -> String {
        match self.direction {
            Direction::Sent => format!("\u{2192} {}", self.peer),
            Direction::Received => format!("\u{2190} {}", self.peer),
        }
    }
}

/// The two ends of a message another pane sent, sender first, or none for an event that is not
/// one (a prompt of the person, a loop or a task, or a pane that wrote to itself).
fn ends_of(event: &PaneQueuedEvent) -> Option<[End; 2]> {
    let sender = event.agent_message.as_ref()?;
    if sender.pane_id == event.pane_id {
        return None;
    }
    let recipient = event
        .pane_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(UNNAMED_PEER);
    Some([
        End {
            pane_id: sender.pane_id.clone(),
            direction: Direction::Sent,
            peer: recipient.to_owned(),
        },
        End {
            pane_id: event.pane_id.clone(),
            direction: Direction::Received,
            peer: agent_message_name(sender).to_owned(),
        },
    ])
}

/// Whether an event published at `at` is happening now. The events are durable, so a reconnect
/// replays the ones that were missed: one as old as the chips stay is not news.
fn is_current(at: &str, now_seconds: f64) -> bool {
    timestamp::seconds_since_epoch(at)
        .is_some_and(|published| now_seconds - published < HOLD.as_secs_f64())
}

/// A message on a pane's header, until `until`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flow {
    pub end: End,
    until: Instant,
}

/// The message each pane sent or received a moment ago. A newer one replaces the older.
#[derive(Debug, Default)]
pub struct MessageFlows {
    flows: HashMap<String, Flow>,
}

impl MessageFlows {
    /// Shows the message `event` says, when it is one that is happening now. `now_seconds` is the
    /// wall clock the event's time is compared with; `now` is what the chips' end counts from.
    pub(crate) fn note(&mut self, event: &PaneQueuedEvent, now_seconds: f64, now: Instant) {
        let Some(ends) = ends_of(event) else {
            return;
        };
        if !is_current(&event.at, now_seconds) {
            return;
        }
        for end in ends {
            self.flows.insert(
                end.pane_id.clone(),
                Flow {
                    end,
                    until: now + HOLD,
                },
            );
        }
    }

    /// What the pane's header shows at `now`.
    pub fn get(&self, pane_id: &str, now: Instant) -> Option<&Flow> {
        self.flows.get(pane_id).filter(|flow| flow.until > now)
    }

    /// Drops what has ended. True while a header still shows a message or one has just gone, so
    /// the window repaints at the beat: an idle window never does.
    pub(crate) fn settle(&mut self, now: Instant) -> bool {
        let before = self.flows.len();
        self.flows.retain(|_, flow| flow.until > now);
        before > 0
    }

    pub(crate) fn forget(&mut self, pane_id: &str) {
        self.flows.remove(pane_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{cases, text};
    use serde_json::{Value, json};

    fn event(case: &Value, at: &str) -> PaneQueuedEvent {
        let mut params = case.clone();
        let fields = params.as_object_mut().unwrap();
        fields.insert("eventId".into(), json!("1"));
        fields.insert("at".into(), json!(at));
        fields.insert("n".into(), json!(1));
        fields.insert("promptIds".into(), json!([]));
        fields.insert("draft".into(), json!(false));
        serde_json::from_value(params).unwrap()
    }

    const NOW: &str = "2026-12-14T10:00:00Z";

    fn seconds(at: &str) -> f64 {
        timestamp::seconds_since_epoch(at).unwrap()
    }

    #[test]
    fn the_chips_of_a_message_are_the_shared_vector() {
        for case in cases("agent-message-flow", "ends") {
            let name = text(&case["name"]);
            let ends = ends_of(&event(&case["event"], NOW));
            if case["none"] == true {
                assert!(ends.is_none(), "{name}");
                continue;
            }
            let [sender, receiver] = ends.unwrap_or_else(|| panic!("{name}: no chips"));
            assert_eq!(sender.pane_id, text(&case["sender"]["paneId"]), "{name}");
            assert_eq!(sender.text(), text(&case["sender"]["text"]), "{name}");
            assert_eq!(
                receiver.pane_id,
                text(&case["receiver"]["paneId"]),
                "{name}"
            );
            assert_eq!(receiver.text(), text(&case["receiver"]["text"]), "{name}");
        }
    }

    #[test]
    fn an_event_is_news_only_while_the_chips_stay_as_the_shared_vector_says() {
        for case in cases("agent-message-flow", "freshness") {
            assert_eq!(
                is_current(text(&case["at"]), seconds(text(&case["now"]))),
                case["current"] == true,
                "{}",
                text(&case["name"])
            );
        }
    }

    #[test]
    fn a_message_shows_on_both_panes_until_it_ends_and_a_replay_shows_nothing() {
        let case = &cases("agent-message-flow", "ends")[0];
        let started = Instant::now();
        let mut flows = MessageFlows::default();

        flows.note(
            &event(&case["event"], "2026-12-14T09:00:00Z"),
            seconds(NOW),
            started,
        );
        assert!(flows.get("pane-a", started).is_none());

        flows.note(&event(&case["event"], NOW), seconds(NOW), started);
        let sent = flows.get("pane-a", started).unwrap();
        assert_eq!(sent.end.text(), "\u{2192} Builder");
        assert_eq!(
            flows.get("pane-b", started).unwrap().end.direction,
            Direction::Received
        );
        assert!(flows.get("pane-c", started).is_none());

        let almost = started + HOLD - Duration::from_millis(1);
        assert!(flows.get("pane-a", almost).is_some());
        let ended = started + HOLD;
        assert!(flows.get("pane-a", ended).is_none());

        // The window repaints at the beat while a flow is held, and once when it has ended.
        assert!(flows.settle(almost));
        assert!(flows.settle(ended));
        assert!(!flows.settle(ended));
    }

    #[test]
    fn a_newer_message_replaces_the_older_and_a_closed_pane_forgets_its_chip() {
        let case = &cases("agent-message-flow", "ends")[0];
        let started = Instant::now();
        let mut flows = MessageFlows::default();
        flows.note(&event(&case["event"], NOW), seconds(NOW), started);
        let later = started + Duration::from_secs(3);
        flows.note(&event(&case["event"], NOW), seconds(NOW), later);
        assert!(flows.get("pane-a", started + HOLD).is_some());
        flows.forget("pane-a");
        assert!(flows.get("pane-a", later).is_none());
        assert!(flows.get("pane-b", later).is_some());
    }
}
