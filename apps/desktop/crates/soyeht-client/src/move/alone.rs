//! A move whose other computer is not a machine of the window (contract 26, sections 8.3 and 10.5):
//! what its pane offers, by one rule the banner and the record share, when a source whose lease runs
//! lets go of the session, and the end of the move that nobody can ask.

use super::{Action, Machine, words::fill};
use crate::{Error, Result, attachments::Upload, usage::duration_text};
use serde_json::Value;
use soyeht_protocol::{
    MoveManifest, MoveSide, MoveState, MoveUpdatedEvent, Request, client_policy::MOVE_RELEASE_IN,
    limits::MOVE_LEASE_SEC,
};
use std::time::Duration;

/// What the pane of a move that waits for the person offers. `reaches` says that its other end is a
/// machine of the window, and `answers` that the end in view, which holds the pane, does.
///
/// With no computer to ask, a move that did not commit is cancelled on the source alone, and one that
/// did is released by force. A source that is committing is read again by the cancel, which sends
/// nothing while it still is: its engine ends that state by itself.
pub fn offers(
    side: &MoveSide,
    state: &MoveState,
    reaches: bool,
    answers: bool,
) -> &'static [Action] {
    if *side != MoveSide::Source {
        return &[];
    }
    match (state, reaches) {
        (MoveState::Committed, true) => &[Action::CancelMove],
        (_, true) => &[Action::Finish, Action::CancelMove],
        _ if !answers => &[],
        (MoveState::Committed, false) => &[Action::Force],
        (MoveState::Preparing | MoveState::Prepared | MoveState::Committing, false) => {
            &[Action::CancelMove]
        }
        _ => &[],
    }
}

/// When a source that committed at `at` and refused a release lets go of the session, as the person
/// reads it at `now`, both in seconds since the epoch: whole minutes, never less than are left. With
/// no `at`, or with two clocks that disagree, it is the whole lease, after which no refusal is left.
pub(super) fn releases_in(at: Option<f64>, now: f64, source: &str) -> String {
    let lease = MOVE_LEASE_SEC as f64;
    let left = at.map(|at| at + lease - now);
    let left = left.filter(|left| *left > 0.0 && *left <= lease);
    let minutes = (left.unwrap_or(lease) / 60.0).ceil() as u64;
    let duration = duration_text(minutes * 60);
    fill(
        MOVE_RELEASE_IN,
        &[("source", source), ("duration", &duration)],
    )
}

/// The other end of a move, when the window has no way to it: no request reaches it. It holds the
/// `capabilities` the engine offered, none when it never said.
pub(super) struct Unreachable(pub(super) Option<Vec<Value>>);

impl Machine for Unreachable {
    fn call(&self, _: &Request) -> Result<Value> {
        Err(Error::Disconnected)
    }
    fn upload(&self, _: &Request, _: &Upload) -> Result<Value> {
        Err(Error::Disconnected)
    }
    fn download(&self, _: &Request) -> Result<(Value, Vec<u8>)> {
        Err(Error::Disconnected)
    }
    fn capabilities(&self) -> Option<Vec<Value>> {
        self.0.clone()
    }
    fn next_update(&self, _: &str, _: Duration) -> Option<MoveUpdatedEvent> {
        None
    }
    fn prepared_manifest(&self, _: &str) -> Option<MoveManifest> {
        None
    }
}

#[cfg(test)]
pub(super) mod tests;
