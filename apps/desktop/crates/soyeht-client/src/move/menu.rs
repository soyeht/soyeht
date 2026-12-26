//! The row "Move to..." of a pane's menu (contract 26, section 10.2): whether it works, and when it
//! does not, the sentence that says why. It is a value the views only draw. The rule is the `menu`
//! section of `contracts/vectors/move.json`, which the Mac passes too.

use super::words::fill;
use soyeht_protocol::client_policy::{
    MOVE_REFUSAL_ALREADY_MOVED, MOVE_REFUSAL_ALREADY_MOVING, MOVE_REFUSAL_NOT_AN_AGENT_PANE,
};

/// What the window knows about a pane and the computers it could move it to.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    /// The pane is an agent's, not a terminal.
    pub agent: bool,
    /// The computer the pane's session already moved to: the pane is its record.
    pub moved_to: Option<&'a str>,
    /// A move of this session is open.
    pub moving: bool,
    /// Why no session of this machine can move to another computer now, when none can.
    pub obstacle: Option<&'a str>,
    pub connected: bool,
}

/// The state of the row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Enabled,
    /// Dimmed, with the reason when there is one.
    Disabled(Option<String>),
}

pub fn entry(facts: Facts<'_>) -> Entry {
    let why = |text: &str| Entry::Disabled(Some(text.to_owned()));
    if !facts.agent {
        return why(MOVE_REFUSAL_NOT_AN_AGENT_PANE);
    }
    if let Some(machine) = facts.moved_to {
        return why(&fill(MOVE_REFUSAL_ALREADY_MOVED, &[("machine", machine)]));
    }
    if facts.moving {
        return why(MOVE_REFUSAL_ALREADY_MOVING);
    }
    if let Some(obstacle) = facts.obstacle {
        return why(obstacle);
    }
    if facts.connected {
        Entry::Enabled
    } else {
        Entry::Disabled(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_protocol::client_policy::MOVE_NO_COMPUTERS;

    fn facts() -> Facts<'static> {
        Facts {
            agent: true,
            moved_to: None,
            moving: false,
            obstacle: None,
            connected: true,
        }
    }

    #[test]
    fn an_agent_with_another_computer_can_move() {
        assert_eq!(entry(facts()), Entry::Enabled);
    }

    #[test]
    fn a_terminal_says_the_conversation_belongs_to_its_program() {
        let terminal = Facts {
            agent: false,
            ..facts()
        };
        assert_eq!(
            entry(terminal),
            Entry::Disabled(Some(MOVE_REFUSAL_NOT_AN_AGENT_PANE.to_owned()))
        );
    }

    #[test]
    fn a_record_says_where_it_moved() {
        let record = Facts {
            moved_to: Some("Studio"),
            ..facts()
        };
        assert_eq!(
            entry(record),
            Entry::Disabled(Some("This session already moved to Studio.".to_owned()))
        );
    }

    #[test]
    fn a_session_that_is_moving_is_not_moved_again() {
        let moving = Facts {
            moving: true,
            ..facts()
        };
        assert_eq!(
            entry(moving),
            Entry::Disabled(Some(MOVE_REFUSAL_ALREADY_MOVING.to_owned()))
        );
    }

    #[test]
    fn with_no_computer_to_go_to_it_says_why() {
        let alone = Facts {
            obstacle: Some(MOVE_NO_COMPUTERS),
            ..facts()
        };
        assert_eq!(
            entry(alone),
            Entry::Disabled(Some(MOVE_NO_COMPUTERS.to_owned()))
        );
    }

    #[test]
    fn without_a_connection_the_row_is_dimmed_and_says_nothing() {
        let offline = Facts {
            connected: false,
            ..facts()
        };
        assert_eq!(entry(offline), Entry::Disabled(None));
    }
}
