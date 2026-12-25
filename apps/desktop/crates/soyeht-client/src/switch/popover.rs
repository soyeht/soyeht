//! The rules of the popover that switches a pane's agent: when it closes by itself and what a
//! press may do. The Mac's are `HarnessPopoverSubject` and `PopoverPress`.

use crate::{account::AccountAction, account::AccountActions, state::State};

/// What a popover of the harness chip was opened on. Its rows keep their places while it is open:
/// an event that would add or remove one (the pane's agent changes, a sign-in completes) or that
/// starts a switch closes it instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
    harness: Option<String>,
    account: Vec<AccountAction>,
    switching: bool,
    /// Tells a switch that started and ended between two looks from none.
    switches_started: u32,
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
            switches_started: self.agent(pane_id).map_or(0, |view| view.switches_started),
        }
    }
}

/// Whether a control of the popover that ends something acts on a press: not on the second
/// click of a double click, which lands on whatever has just come under the pointer. `clicks`
/// counts the clicks in a row, as the event tells it; a press from the keyboard is none.
pub fn may_end(clicks: usize) -> bool {
    clicks <= 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Event,
        testing::{cases, state_with_agent as holding, text},
    };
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
        state.apply(Event::Notification {
            name: soyeht_protocol::EventName::PaneHarnessSwitchFailed,
            params: json!({"eventId": "2", "at": "2026-10-01T00:00:01Z", "paneId": pane.pane_id,
                "fromHarness": "claude", "toHarness": "codex", "reason": "no",
                "restored": true}),
        });
        assert_ne!(
            state.switch_subject("a"),
            opened,
            "a switch that started and failed at once"
        );
    }

    #[test]
    fn the_second_click_of_a_double_click_ends_nothing() {
        for case in cases("harness-switch", "endingPress") {
            let clicks = usize::try_from(case["clicks"].as_u64().unwrap()).unwrap();
            assert_eq!(
                may_end(clicks),
                case["acts"].as_bool().unwrap(),
                "{}",
                text(&case["name"])
            );
        }
    }
}
