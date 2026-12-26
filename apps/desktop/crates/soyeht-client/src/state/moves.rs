//! What the window knows of the moves of this engine's sessions (contract 26, sections 9.3 and
//! 10): the moves that are not final, the phase of the one that runs, and the words the pane's
//! header, the record, the arrival and the banner of "A move didn't finish" say.

use super::State;
use crate::{
    r#move::words::{self, Names},
    timestamp,
};
use serde_json::Value;
use soyeht_protocol::{
    MoveContinuation, MoveInfo, MovePeer, MoveProgressEvent, MoveSide, MoveState, MoveUpdatedEvent,
    client_policy::{CAPS_HELD_MOVE_NOTES, MOVE_MEMORY_NATIVE, MOVE_MEMORY_PACKAGE},
    limits,
};
use std::collections::HashMap;

/// What the events of a move said besides its state: when the engine wrote the last one, as the
/// engine spells a time (the record says "Moved to {machine}, 5m ago" by it).
#[derive(Debug, Default)]
struct Note {
    at: Option<String>,
}

/// What the window keeps of a move that is not final.
#[derive(Debug, Clone)]
struct Open {
    move_id: String,
    side: MoveSide,
    state: MoveState,
    pane_id: Option<String>,
    peer: Option<MovePeer>,
}

impl From<MoveInfo> for Open {
    fn from(info: MoveInfo) -> Self {
        Self {
            move_id: info.move_id,
            side: info.side,
            state: info.state,
            pane_id: info.pane_id,
            peer: info.peer,
        }
    }
}

impl Moves {
    fn note(&self, move_id: &str) -> Option<&Note> {
        self.notes
            .iter()
            .find_map(|(id, note)| (id == move_id).then_some(note))
    }

    /// Lets go of the note of `move_id`, to be written again as the newest.
    fn forget_note(&mut self, move_id: &str) {
        self.notes.retain(|(id, _)| id != move_id);
    }
}

#[derive(Debug, Default)]
pub struct Moves {
    open: Vec<Open>,
    /// The newest note of each move this window saw change, oldest first, up to `caps.heldMoveNotes`.
    notes: Vec<(String, Note)>,
    progress: HashMap<String, MoveProgressEvent>,
    /// Choices remembered when a paused sheet closes, so Finish from the banner keeps them.
    choices: HashMap<String, crate::r#move::Choice>,
}

/// A move that waits for the person (section 10.5), for the banner of its pane and of its machine.
#[derive(Debug, Clone, PartialEq)]
pub struct Unfinished {
    pub move_id: String,
    pub pane_id: Option<String>,
    pub side: MoveSide,
    pub state: MoveState,
    /// The other computer, as it said it was.
    pub peer: Option<MovePeer>,
    /// "A move to {machine} didn't finish."
    pub text: String,
}

/// What an arrival says about itself (section 10.2).
#[derive(Debug, Clone, PartialEq)]
pub struct Arrival {
    pub peer: MovePeer,
    /// "Moved here from {machine}, {time}".
    pub marker: String,
    /// How the conversation continued, and what the target warned of.
    pub lines: Vec<String>,
}

/// The record a pane became (section 5.3).
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub move_id: String,
    pub peer: MovePeer,
    /// "Moved to {machine}, {time}".
    pub text: String,
}

/// How long ago the engine wrote `at`, as the person reads it.
fn ago(at: &str) -> Option<String> {
    Some(words::ago(
        timestamp::seconds_since_epoch(at)?,
        timestamp::now(),
    ))
}

fn is_final(state: &MoveState) -> bool {
    matches!(
        state,
        MoveState::Released | MoveState::Cancelled | MoveState::Started
    )
}

/// A move whose carrier has not finished with it: not the record a committed source is.
fn waits(info: &Open) -> bool {
    match info.side {
        MoveSide::Source => matches!(
            info.state,
            MoveState::Preparing | MoveState::Prepared | MoveState::Committing
        ),
        _ => !is_final(&info.state),
    }
}

impl State {
    /// The moves the snapshot lists as not final.
    pub(super) fn adopt_moves(&mut self, open: Vec<MoveInfo>) {
        self.moves.open = open.into_iter().map(Open::from).collect();
        self.moves.progress.clear();
    }

    pub(super) fn move_updated(&mut self, params: Value) -> serde_json::Result<()> {
        let event: MoveUpdatedEvent = serde_json::from_value(params)?;
        let held = &mut self.moves;
        held.forget_note(&event.move_id);
        held.notes.push((
            event.move_id.clone(),
            Note {
                at: Some(event.at.clone()),
            },
        ));
        if held.notes.len() > CAPS_HELD_MOVE_NOTES {
            held.notes.remove(0);
        }
        held.open.retain(|info| info.move_id != event.move_id);
        if event.state != MoveState::Preparing {
            held.progress.remove(&event.move_id);
        }
        if !is_final(&event.state) {
            held.open.push(Open {
                move_id: event.move_id,
                side: event.side,
                state: event.state,
                pane_id: event.pane_id,
                peer: event.peer,
            });
        } else {
            held.choices.remove(&event.move_id);
        }
        Ok(())
    }

    pub(super) fn move_progress(&mut self, params: Value) -> serde_json::Result<()> {
        let event: MoveProgressEvent = serde_json::from_value(params)?;
        self.moves.progress.insert(event.move_id.clone(), event);
        Ok(())
    }

    fn move_of(&self, pane_id: &str) -> Option<&soyeht_protocol::PaneMove> {
        self.pane(pane_id)?.r#move.as_ref()
    }

    /// Whether the pane's move runs on this side: the source is fenced or copying. The header's
    /// chip says it, and it is one of the two ways a pane is moving.
    fn copying(&self, pane_id: &str) -> bool {
        self.move_of(pane_id).is_some_and(|held| {
            matches!(
                held.state,
                MoveState::Preparing | MoveState::Prepared | MoveState::Committing
            )
        })
    }

    /// Whether a move of this pane waits for its carrier: the source copying, or a move the
    /// banner of section 10.5 would call unfinished (an arrival that has not started is one). The
    /// row "Move to..." of the pane's menu reads this; the chip reads [`Self::copying`].
    pub fn moving(&self, pane_id: &str) -> bool {
        self.copying(pane_id)
            || self
                .moves
                .open
                .iter()
                .any(|info| info.pane_id.as_deref() == Some(pane_id) && waits(info))
    }

    /// The phase a pane header's chip says while the pane's move runs (section 10.2): the engine's
    /// own phase when it has sent one, else the pane's phrase.
    pub fn move_chip(&self, pane_id: &str) -> Option<String> {
        let held = self.move_of(pane_id)?;
        if !self.copying(pane_id) {
            return None;
        }
        match self.moves.progress.get(&held.move_id) {
            Some(progress) if progress.phase == soyeht_protocol::MovePhase::Sending => {
                Some(words::sending(progress.done.into(), progress.total.into()))
            }
            Some(progress) => Some(words::phase(&progress.phase, &held.peer.name)),
            None => self.pane(pane_id).map(|pane| pane.phrase.clone()),
        }
    }

    /// What the record of a pane says, when the pane is one: its session moved and the pane keeps
    /// the transcript. The time is the one this window saw the move commit.
    pub fn move_record(&self, pane_id: &str) -> Option<Record> {
        let held = self
            .move_of(pane_id)
            .filter(|held| held.state == MoveState::Committed)?;
        let time = held
            .at
            .as_deref()
            .and_then(ago)
            .or_else(|| self.when(&held.move_id));
        Some(Record {
            move_id: held.move_id.clone(),
            peer: held.peer.clone(),
            text: words::record(&held.peer.name, time.as_deref()),
        })
    }

    /// When the source committed the move of a pane that is its record, by the source's clock.
    pub fn move_committed_at(&self, pane_id: &str) -> Option<f64> {
        let held = self.move_of(pane_id)?;
        timestamp::seconds_since_epoch(held.at.as_deref()?)
    }

    /// What the arrival of a pane says, when the pane is one: the engine keeps it on the pane
    /// when the agent starts (`Pane.arrival`), so a window that was not there draws the same card.
    /// `this_machine` is the name the warnings of the target call this computer.
    pub fn move_arrival(&self, pane_id: &str, this_machine: &str) -> Option<Arrival> {
        let held = self.pane(pane_id)?.arrival.as_ref()?;
        let mut lines = vec![match held.continuation {
            MoveContinuation::Native => MOVE_MEMORY_NATIVE.to_owned(),
            _ => words::fill(
                MOVE_MEMORY_PACKAGE,
                &[("count", &limits::HARNESS_CONTINUATION_MESSAGES.to_string())],
            ),
        }];
        let names = Names {
            machine: this_machine,
            ..Names::default()
        };
        lines.extend(
            held.warnings
                .iter()
                .flatten()
                .map(|warning| words::warning(warning, names))
                .filter(|line| !line.is_empty()),
        );
        let time = held.at.as_deref().and_then(ago);
        Some(Arrival {
            peer: held.peer.clone(),
            marker: words::arrived(&held.peer.name, time.as_deref()),
            lines,
        })
    }

    /// How long ago the engine last wrote this move, when this window saw it.
    fn when(&self, move_id: &str) -> Option<String> {
        ago(self.moves.note(move_id)?.at.as_deref()?)
    }

    /// Remembers the person's choices for an open move when its paused sheet closes, so Finish
    /// from the banner keeps the project, clone flag, trust decision, and run flags.
    pub fn remember_move_choice(&mut self, move_id: &str, choice: crate::r#move::Choice) {
        self.moves.choices.insert(move_id.to_owned(), choice);
    }

    /// The choices remembered for `move_id`, if a paused sheet closed with them.
    pub fn move_choice(&self, move_id: &str) -> Option<crate::r#move::Choice> {
        self.moves.choices.get(move_id).cloned()
    }

    /// The moves that wait for the person: the banner of their pane and of their machine. `driving`
    /// are the moves this window's own sheet runs (`Sheet::move_id`): they are in progress, not
    /// unfinished, so the banner does not show during a normal move. `here` is the name of the
    /// computer whose moves these are: on the target's side the peer is where the session comes
    /// from, and the text names the computer the move goes to (section 10.5).
    pub fn unfinished_moves(&self, driving: &[&str], here: &str) -> Vec<Unfinished> {
        self.moves
            .open
            .iter()
            .filter(|info| waits(info) && !driving.contains(&info.move_id.as_str()))
            .map(|info| Unfinished {
                move_id: info.move_id.clone(),
                pane_id: info.pane_id.clone(),
                side: info.side.clone(),
                state: info.state.clone(),
                peer: info.peer.clone(),
                text: words::unfinished(match info.side {
                    MoveSide::Target => here,
                    MoveSide::Source => info.peer.as_ref().map_or("", |peer| &peer.name),
                }),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
