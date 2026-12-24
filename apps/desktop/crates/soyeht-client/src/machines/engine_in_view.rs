//! What a window may say of the engine it shows while there is no pane to draw, and in the setup
//! part of Preferences (contract 22, section 7, point 7). It names the computer the words are about:
//! what this computer offers for its own engine is never shown for another machine. The rule is the
//! Mac's `EngineInView`; the cases of `contracts/vectors/engine-in-view.json` check both.

use super::Presence;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineInView {
    /// This computer's engine does not answer: how that stands, and this computer's diagnostics.
    ThisComputerDown,
    /// The saved machine in view is not connected, for whatever reason its presence gives. The
    /// words are that machine's, and nothing opens there.
    MachineAway,
    /// The engine answers, here or on a machine: a pane can be opened, and its own checklist is
    /// shown while something is missing there.
    Answers { needs_setup: bool },
}

impl EngineInView {
    /// `machine` is the saved machine in view; none is this computer.
    pub fn of(machine: Option<&Presence>, connected: bool, setup_complete: bool) -> Self {
        match machine {
            Some(machine) if !connected || !machine.is_connected() => Self::MachineAway,
            None if !connected => Self::ThisComputerDown,
            _ => Self::Answers {
                needs_setup: !setup_complete,
            },
        }
    }

    pub fn answers(self) -> bool {
        matches!(self, Self::Answers { .. })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{
        Snapshot,
        event::Event,
        machines::{Held, Reason, RouteEnd},
    };
    use serde_json::Value;

    const VECTORS: &str = include_str!("../../../../../../contracts/vectors/engine-in-view.json");

    /// The machine whose last event leaves it in the state the vectors call `name`.
    pub(in crate::machines) fn machine(name: &str) -> Presence {
        let ended = |reason| Event::RouteEnded(RouteEnd { reason, kind: None });
        let last = match name {
            "connecting" => return Presence::default(),
            "connected" => {
                let mut presence = Presence::default();
                presence.apply(&Event::Connected(Snapshot::default()));
                return presence;
            }
            "notReachable" => ended(Reason::Unreachable),
            "needsPerson" => ended(Reason::NeedsLogin),
            "revoked" => ended(Reason::Revoked),
            "sameEngine" => Event::Held(Held::SameEngine),
            "changed" => Event::Held(Held::Changed {
                recorded: "a".into(),
                answered: "b".into(),
            }),
            other => panic!("the vectors name a state this test does not know: {other}"),
        };
        let mut presence = Presence::default();
        presence.apply(&last);
        presence.apply(&Event::Disconnected("ended".into()));
        presence
    }

    #[test]
    fn every_shared_case_speaks_of_the_computer_in_view() {
        let vectors: Value = serde_json::from_str(VECTORS).unwrap();
        let cases = vectors["cases"].as_array().unwrap();
        assert!(cases.len() >= 18);
        for case in cases {
            let presence = case["machine"].as_str().map(machine);
            let shown = EngineInView::of(
                presence.as_ref(),
                case["connected"].as_bool().unwrap(),
                case["setupComplete"].as_bool().unwrap(),
            );
            let expected = &case["expected"];
            let wanted = match expected["shows"].as_str().unwrap() {
                "thisComputerDown" => EngineInView::ThisComputerDown,
                "machineAway" => EngineInView::MachineAway,
                "answers" => EngineInView::Answers {
                    needs_setup: expected["needsSetup"].as_bool().unwrap(),
                },
                other => panic!("{other}"),
            };
            assert_eq!(shown, wanted, "{}", case["name"]);
        }
    }
}
