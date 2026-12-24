//! The rules of the popover that switches a pane's agent: when it closes by itself and what a
//! press may do. The Mac's are `HarnessPopoverSubject` and `PopoverPresses`.

use crate::{account::AccountAction, account::AccountActions, state::State};
use std::time::{Duration, Instant};

/// The longest a second click follows the first and is still its double click, as the desktop
/// systems set it by default. The window system does not tell the application its own setting.
pub const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// What a popover of the harness chip was opened on. Its rows keep their places while it is open:
/// an event that would add or remove one (the pane's agent changes, a sign-in completes) or that
/// starts a switch closes it instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
    harness: Option<String>,
    account: Vec<AccountAction>,
    switching: bool,
}

impl State {
    pub fn switch_subject(&self, pane_id: &str) -> Subject {
        let agent = self.pane(pane_id).and_then(|pane| pane.agent.as_ref());
        Subject {
            harness: agent.map(|agent| agent.harness.clone()),
            account: AccountActions::new(agent, None, true)
                .map(|actions| {
                    actions
                        .items()
                        .into_iter()
                        .map(|item| item.action)
                        .collect()
                })
                .unwrap_or_default(),
            switching: self.is_switching(pane_id),
        }
    }
}

/// The presses a popover has had, so that the second click of a double click never ends
/// something that has just come under the pointer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Presses {
    last: Option<Instant>,
}

impl Presses {
    /// A control of the popover was pressed.
    pub fn pressed(&mut self, at: Instant) {
        self.last = Some(at);
    }

    /// Whether a control that ends something acts on a press at `at`: not within a double click
    /// of another press.
    pub fn may_end(&mut self, at: Instant) -> bool {
        let free = self
            .last
            .is_none_or(|last| at.saturating_duration_since(last) >= DOUBLE_CLICK);
        self.pressed(at);
        free
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event, testing::state_with_agent as holding};
    use serde_json::json;

    #[test]
    fn a_popover_outlives_only_events_that_move_nothing() {
        let opened = holding(json!({})).switch_subject("a");
        let mut state = holding(json!({}));
        let pane = state.pane("a").unwrap().clone();
        assert_eq!(state.switch_subject("a"), opened);

        assert_ne!(
            holding(json!({"canSignOut": true})).switch_subject("a"),
            opened,
            "a sign-in completed: the account section would appear"
        );
        assert_ne!(
            holding(json!({"harness": "codex"})).switch_subject("a"),
            opened,
            "another agent"
        );
        state.apply(Event::Notification {
            name: soyeht_protocol::EventName::PaneHarnessSwitchStarted,
            params: json!({"eventId": "1", "at": "2026-10-01T00:00:00Z", "paneId": pane.pane_id,
                "fromHarness": "claude", "toHarness": "codex"}),
        });
        assert_ne!(state.switch_subject("a"), opened, "a switch starts");
    }

    #[test]
    fn the_second_click_of_a_double_click_ends_nothing() {
        let start = Instant::now();
        let mut presses = Presses::default();
        assert!(presses.may_end(start));
        presses.pressed(start + DOUBLE_CLICK * 4);
        assert!(!presses.may_end(start + DOUBLE_CLICK * 4 + DOUBLE_CLICK / 2));
        assert!(
            !presses.may_end(start + DOUBLE_CLICK * 5),
            "a press that was refused is a press too"
        );
        assert!(presses.may_end(start + DOUBLE_CLICK * 7));
    }
}
