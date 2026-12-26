//! Asking an engine and waiting for it: a request that is sent again until it is answered, and a
//! wait for a state that reads the engine's events and, between them, its `move.status`.

use super::{
    carrier::{Call, End, decode},
    outcome::Report,
    seen::Seen,
};
use crate::Error;
use serde::de::DeserializeOwned;
use serde_json::Value;
use soyeht_protocol::{
    ErrorKind, MoveInfo, MoveState, MoveStatusParams, MoveStatusResult, Request, client_policy,
};
use std::time::Duration;

/// How long to wait for an event before reading the engine's status.
const UPDATE_WAIT: Duration = Duration::from_millis(client_policy::MOVE_UPDATE_WAIT_MS);
/// How long to wait before asking an engine again that did not answer.
pub(super) const RETRY_PAUSE: Duration = Duration::from_millis(client_policy::MOVE_RETRY_PAUSE_MS);

/// Why a step stopped.
#[derive(Debug)]
pub(super) enum Halt {
    /// The person cancelled.
    Person,
    /// An engine failed the step with an error that is not a lost connection.
    Failed(Error),
}

/// How long a request is sent again.
#[derive(Debug, Clone, Copy)]
pub(super) enum Persist {
    /// Until the person cancels.
    Patient,
    /// Until the person cancels or a request's own time (`requestTimeoutMs`) has passed since the
    /// first try, and then the failure is the answer: a read that a cancel waits for.
    Bounded,
    /// This many more times, and then the failure is the answer.
    Times(u64),
    /// Once, as a look at an engine: a failure to answer is the answer, and it does not move the
    /// time the carrier counts the engine's silence from (it starts it when none is known).
    Probe,
}

/// A connection that dropped or did not answer in time: the same request, with the same key, is
/// sent again.
pub(super) fn is_lost(error: &Error) -> bool {
    matches!(
        error,
        Error::Disconnected | Error::Timeout(_) | Error::Io(_) | Error::Busy
    )
}

impl Call<'_, '_> {
    /// Sends `request` to `end` and decodes the answer, asking again while the engine is out of
    /// reach.
    pub(super) fn ask<T: DeserializeOwned>(
        &self,
        end: End,
        request: &Request,
        persist: Persist,
    ) -> Result<T, Halt> {
        self.send(end, persist, || self.party(end).machine.call(request))
            .and_then(|value| decode(Ok(value)).map_err(Halt::Failed))
    }

    /// Like [`Self::ask`], and asks again while the engine answers `pane_busy`: the call waits for
    /// something the engine is finishing, as the cancel of a source that is still committing does.
    /// The wait is `x-clientPolicy.move.commitWaitMs`, and then the `pane_busy` is the answer. The
    /// person's cancel does not end it: the call is what the cancel asked for.
    pub(super) fn ask_through_busy<T: DeserializeOwned>(
        &self,
        end: End,
        request: &Request,
        persist: Persist,
    ) -> Result<T, Halt> {
        let began = self.time.now_ms();
        let mut waiting = false;
        loop {
            match self.ask(end, request, persist) {
                Err(Halt::Failed(error))
                    if super::steps::is_busy(&error)
                        && self.time.now_ms().saturating_sub(began)
                            < client_policy::MOVE_COMMIT_WAIT_MS =>
                {
                    // Said at every answer: a reconnect in between clears what was said.
                    self.tell(Report::Waiting(end));
                    waiting = true;
                    self.time.pause(RETRY_PAUSE);
                }
                answer => {
                    if waiting {
                        self.tell(Report::Reached(end));
                    }
                    return answer;
                }
            }
        }
    }

    /// Runs `attempt` until it answers, telling the person when the engine does not.
    pub(super) fn send(
        &self,
        end: End,
        persist: Persist,
        attempt: impl Fn() -> crate::Result<Value>,
    ) -> Result<Value, Halt> {
        let began = self.time.now_ms();
        let mut left = match persist {
            Persist::Patient | Persist::Bounded => None,
            Persist::Times(times) => Some(times),
            Persist::Probe => Some(0),
        };
        let mut lost = false;
        loop {
            if self.control.is_cancelled() && left.is_none() {
                return Err(Halt::Person);
            }
            match attempt() {
                Ok(value) => {
                    if lost {
                        self.tell(Report::Reached(end));
                    }
                    return Ok(value);
                }
                Err(error) if is_lost(&error) => {
                    match persist {
                        Persist::Probe => self.note_first_failure(end),
                        _ => self.note_failure(end),
                    }
                    if !lost {
                        self.tell(Report::Unreachable(end));
                        lost = true;
                    }
                    match left.as_mut() {
                        Some(0) => return Err(Halt::Failed(error)),
                        Some(times) => *times -= 1,
                        None if matches!(persist, Persist::Bounded)
                            && self.time.now_ms().saturating_sub(began)
                                >= client_policy::REQUEST_TIMEOUT_MS =>
                        {
                            return Err(Halt::Failed(error));
                        }
                        None => {}
                    }
                    self.time.pause(RETRY_PAUSE);
                }
                Err(error) => return Err(Halt::Failed(error)),
            }
        }
    }

    /// What `end` says of the move, or nothing when it holds no such move.
    pub(super) fn status(
        &self,
        end: End,
        move_id: &str,
        persist: Persist,
    ) -> Result<Option<MoveInfo>, Halt> {
        let request = Request::MoveStatus(MoveStatusParams {
            move_id: Some(move_id.to_owned()),
        });
        match self.ask::<MoveStatusResult>(end, &request, persist) {
            Ok(status) => {
                let found = status
                    .moves
                    .into_iter()
                    .find(|info| info.move_id == move_id);
                if end == End::Source
                    && let Some(info) = &found
                {
                    match info.state {
                        MoveState::Committed => self.note_committed(move_id),
                        MoveState::Released => self.clear_committed(move_id),
                        _ => {}
                    }
                }
                Ok(found)
            }
            Err(Halt::Failed(Error::Remote(remote))) if remote.data.kind == ErrorKind::NotFound => {
                Ok(None)
            }
            Err(halt) => Err(halt),
        }
    }

    /// Waits until `decide` accepts what `end` says of the move. An event is read as it arrives;
    /// when none comes, the engine's status is, so an event that was lost on a connection that
    /// dropped does not stop the move. If the engine answers that it no longer holds the move, the
    /// wait ends with a failure.
    pub(super) fn wait_for<T>(
        &self,
        end: End,
        move_id: &str,
        decide: impl Fn(&Seen) -> Option<T>,
    ) -> Result<T, Halt> {
        let machine = self.party(end).machine;
        loop {
            if self.control.is_cancelled() {
                return Err(Halt::Person);
            }
            while let Some(update) = machine.next_update(move_id, UPDATE_WAIT) {
                if let Some(found) = decide(&Seen::from(update)) {
                    return Ok(found);
                }
            }
            match self.status(end, move_id, Persist::Patient)? {
                Some(info) => {
                    if let Some(found) = decide(&Seen::from(info)) {
                        return Ok(found);
                    }
                }
                None => {
                    return Err(Halt::Failed(Error::Invalid(
                        "the engine does not hold this move",
                    )));
                }
            }
        }
    }
}
