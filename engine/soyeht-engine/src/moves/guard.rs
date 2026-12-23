//! What a fenced pane answers (contract 26, section 8.1, the table of calls on a fenced pane).
//!
//! The pane carries its move (`Pane.move`) from `preparing` until the move is `released`, and a
//! record carries it after `committed`; the answers read it, so they hold after a restart too.

use crate::errors::{self, Result};
use soyeht_protocol::{MoveState, Pane, PaneMove, method};

/// A move that fences its pane. An arrival (`arrived`) is not one: the person may close its pane or
/// its workspace, and the move can still be cancelled, because everything it made is recorded on
/// its row (contract 26, section 9.2).
fn open(held: &PaneMove) -> bool {
    matches!(
        held.state,
        MoveState::Preparing | MoveState::Prepared | MoveState::Committing
    )
}

fn machine(held: &PaneMove) -> &str {
    &held.peer.name
}

/// `pane.prompt`, `pane.input`, `pane.config.set` and `pane.draft` on a pane a move holds.
pub(crate) fn refuse_busy(pane: &Pane) -> Result<()> {
    refuse_close(pane)?;
    match &pane.r#move {
        Some(held) if held.state == MoveState::Committed => Err(errors::pane_busy(format!(
            "This session moved to {}.",
            machine(held)
        ))),
        Some(held) if held.state == MoveState::Arrived => Err(errors::pane_busy(format!(
            "This session is arriving from {}.",
            machine(held)
        ))),
        _ => Ok(()),
    }
}

/// The agent methods that change a pane's work, on a pane a move holds: `refuse_busy` for them,
/// nothing for the others.
pub(crate) fn refuse_busy_for(method: &str, pane: &Pane) -> Result<()> {
    if matches!(
        method,
        method::PANE_PROMPT
            | method::PANE_CONFIG_SET
            | method::PANE_DRAFT
            | method::PANE_QUEUE_REMOVE
            | method::PANE_QUEUE_RESUME
    ) {
        return refuse_busy(pane);
    }
    Ok(())
}

/// `pane.close` while the move is open. On a record it is an ordinary close of the record.
pub(crate) fn refuse_close(pane: &Pane) -> Result<()> {
    match &pane.r#move {
        Some(held) if open(held) => Err(errors::pane_busy(format!(
            "This session is moving to {}.",
            machine(held)
        ))),
        _ => Ok(()),
    }
}

/// `agent.message` to a pane a move holds: the sender is told which one it is.
pub(crate) fn refuse_message(pane: &Pane) -> Result<()> {
    match &pane.r#move {
        Some(held) if open(held) => Err(errors::pane_busy(format!(
            "{} is moving to another computer",
            pane.name
        ))),
        Some(held) if held.state == MoveState::Committed => Err(errors::pane_busy(format!(
            "{} moved to another computer",
            pane.name
        ))),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_protocol::MovePeer;

    fn pane_in(state: MoveState) -> Pane {
        let mut pane = crate::model::new_pane(
            soyeht_protocol::PaneMode::Agent,
            "workspace",
            "Worker",
            "/work",
        );
        pane.r#move = Some(PaneMove {
            move_id: "m1".into(),
            state,
            peer: MovePeer {
                engine_id: "e".into(),
                name: "Studio".into(),
            },
            at: None,
            warnings: None,
        });
        pane
    }

    #[test]
    fn a_pane_the_move_holds_answers_in_its_words_and_a_free_one_answers_nothing() {
        let free = crate::model::new_pane(
            soyeht_protocol::PaneMode::Agent,
            "workspace",
            "Worker",
            "/work",
        );
        assert!(refuse_busy(&free).is_ok() && refuse_close(&free).is_ok());
        for state in [
            MoveState::Preparing,
            MoveState::Prepared,
            MoveState::Committing,
        ] {
            let pane = pane_in(state);
            assert_eq!(
                refuse_busy(&pane).unwrap_err().to_string(),
                "This session is moving to Studio."
            );
            assert!(refuse_close(&pane).is_err());
            assert_eq!(
                refuse_message(&pane).unwrap_err().to_string(),
                "Worker is moving to another computer"
            );
        }
        let record = pane_in(MoveState::Committed);
        assert_eq!(
            refuse_busy(&record).unwrap_err().to_string(),
            "This session moved to Studio."
        );
        assert!(refuse_close(&record).is_ok());
        assert!(refuse_message(&record).is_err());
    }
}
