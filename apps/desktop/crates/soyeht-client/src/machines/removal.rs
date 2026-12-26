//! What "Remove" does about a machine that a move may start from (contract 26, section 10.2). Its
//! engine holds the session, and nobody here could ask it once the machine is forgotten; a machine
//! that never comes back can still be removed. The rule is the Mac's `MachineRemoval`; the cases of
//! `contracts/vectors/machine-remove.json` check both.

use super::{Held, Presence, Reason, Status};
use soyeht_protocol::client_policy::{MACHINE_REMOVE_MOVE_AWAY, MACHINE_REMOVE_MOVE_OPEN};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalRule {
    /// The ordinary question.
    Ask,
    /// The machine is away: the question says that the move stays open there.
    AskWithWarning,
    /// The machine answers, so the move is finished or cancelled first.
    Refuse,
}

impl RemovalRule {
    /// `move_open` is whether a move that starts on the machine is not over and this window could
    /// finish or cancel it.
    pub fn of(machine: &Presence, move_open: bool) -> Self {
        if !move_open {
            return Self::Ask;
        }
        // While a press of "Try again" still shows, the status is `Connecting` whatever the machine
        // answered, so one that revoked this computer is asked about with the warning meanwhile.
        match machine.status() {
            Status::Connected => Self::Refuse,
            // Nothing could be decided there any more, or it is the engine of another entry.
            Status::Held(Held::Changed { .. } | Held::SameEngine) => Self::Ask,
            Status::Away(end) if end.reason == Reason::Revoked => Self::Ask,
            Status::Connecting | Status::Away(_) | Status::Down(_) => Self::AskWithWarning,
        }
    }

    /// The rule's name, as the shared cases spell it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::AskWithWarning => "askWithWarning",
            Self::Refuse => "refuse",
        }
    }

    /// What the person reads about the move once they pressed "Remove".
    pub fn note(self) -> Option<&'static str> {
        match self {
            Self::Ask => None,
            Self::AskWithWarning => Some(MACHINE_REMOVE_MOVE_AWAY),
            Self::Refuse => Some(MACHINE_REMOVE_MOVE_OPEN),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::engine_in_view::tests::machine;
    use serde_json::Value;

    const VECTORS: &str = include_str!("../../../../../../contracts/vectors/machine-remove.json");

    #[test]
    fn every_shared_case_of_a_removal_asks_or_refuses_as_it_says() {
        let vectors: Value = serde_json::from_str(VECTORS).unwrap();
        let cases = vectors["cases"].as_array().unwrap();
        assert!(cases.len() >= 9);
        for case in cases {
            let presence = machine(case["machine"].as_str().unwrap());
            let shown = RemovalRule::of(&presence, case["moveOpen"].as_bool().unwrap());
            assert_eq!(shown.name(), case["expected"], "{}", case["name"]);
        }
    }
}
