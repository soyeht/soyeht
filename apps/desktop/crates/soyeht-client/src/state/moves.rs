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
    MoveWarning,
    client_policy::{MOVE_MEMORY_NATIVE, MOVE_MEMORY_PACKAGE},
    limits,
};
use std::collections::HashMap;

/// What the events of a move said besides its state. An event that says nothing of a field keeps
/// what an earlier one said: the target's `arrived` carries the warnings, and its `started` the
/// continuation.
#[derive(Debug, Default)]
struct Note {
    /// When the engine wrote the last one, as the engine spells a time.
    at: Option<String>,
    continuation: Option<MoveContinuation>,
    warnings: Vec<MoveWarning>,
    /// The pane a session arrived in and where it came from: the target's `started` event says it
    /// and is the only place that does, because the engine clears `Pane.move` when the agent starts
    /// (section 7.2). The transcript keeps its own line, "Moved here from {machine}".
    arrival: Option<(String, MovePeer)>,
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

/// How many moves' notes a window keeps: the oldest is let go of past it, as the Mac's
/// `MoveOpenMoves.heldNotes` does.
const HELD_NOTES: usize = 32;

impl Moves {
    fn note(&self, move_id: &str) -> Option<&Note> {
        self.notes
            .iter()
            .find_map(|(id, note)| (id == move_id).then_some(note))
    }

    /// The note of `move_id`, taken out to be written again as the newest.
    fn take_note(&mut self, move_id: &str) -> Note {
        self.notes
            .iter()
            .position(|(id, _)| id == move_id)
            .map(|index| self.notes.remove(index).1)
            .unwrap_or_default()
    }
}

#[derive(Debug, Default)]
pub struct Moves {
    open: Vec<Open>,
    /// The newest note of each move this window saw change, oldest first, up to [`HELD_NOTES`].
    notes: Vec<(String, Note)>,
    progress: HashMap<String, MoveProgressEvent>,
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
    pub peer: MovePeer,
    /// "Moved to {machine}, {time}".
    pub text: String,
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
        let before = held.take_note(&event.move_id);
        let arrival = match (&event.side, &event.state, &event.pane_id, &event.peer) {
            (MoveSide::Target, MoveState::Started, Some(pane), Some(peer)) => {
                Some((pane.clone(), peer.clone()))
            }
            _ => before.arrival,
        };
        held.notes.push((
            event.move_id.clone(),
            Note {
                at: Some(event.at.clone()),
                continuation: event.continuation.clone().or(before.continuation),
                warnings: event.warnings.clone().unwrap_or(before.warnings),
                arrival,
            },
        ));
        if held.notes.len() > HELD_NOTES {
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
        let time = self.when(&held.move_id);
        Some(Record {
            peer: held.peer.clone(),
            text: words::record(&held.peer.name, time.as_deref()),
        })
    }

    /// What the arrival of a pane says, when the pane is one. `this_machine` is the name the
    /// warnings of the target call this computer.
    pub fn move_arrival(&self, pane_id: &str, this_machine: &str) -> Option<Arrival> {
        let (move_id, note, peer) = self.moves.notes.iter().find_map(|(move_id, note)| {
            let (pane, peer) = note.arrival.as_ref()?;
            (pane == pane_id).then_some((move_id, note, peer))
        })?;
        let mut lines = Vec::new();
        match note.continuation.as_ref() {
            Some(MoveContinuation::Native) => lines.push(MOVE_MEMORY_NATIVE.to_owned()),
            Some(_) => lines.push(words::fill(
                MOVE_MEMORY_PACKAGE,
                &[("count", &limits::HARNESS_CONTINUATION_MESSAGES.to_string())],
            )),
            None => {}
        }
        let names = Names {
            machine: this_machine,
            harness: "",
        };
        lines.extend(
            note.warnings
                .iter()
                .map(|warning| words::warning(warning, names))
                .filter(|line| !line.is_empty()),
        );
        Some(Arrival {
            peer: peer.clone(),
            marker: words::arrived(&peer.name, self.when(move_id).as_deref()),
            lines,
        })
    }

    /// How long ago the engine last wrote this move, when this window saw it.
    fn when(&self, move_id: &str) -> Option<String> {
        let at = self.moves.note(move_id)?.at.as_deref()?;
        Some(words::ago(
            timestamp::seconds_since_epoch(at)?,
            timestamp::now(),
        ))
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
