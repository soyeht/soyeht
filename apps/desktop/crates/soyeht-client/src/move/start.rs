//! The last step, and the ways back: starting the target once the source has committed, taking up a
//! move that a client left, and releasing the source by force.

use super::{
    carrier::{Call, Choice, End},
    outcome::{Arrival, Cause, Outcome, Pause, Report},
    seen::Seen,
    steps::{Cancel, Next, Run, Step, Undo, cancel_request, cancelled, is_busy, started_arrival},
    wait::{Halt, Persist, is_lost},
};
use soyeht_protocol::{
    MoveInfo, MovePhase, MoveRefusal, MoveState, MoveStateResult, Request, client_policy,
};
use std::sync::PoisonError;

impl Call<'_, '_> {
    /// Step 7: the target starts, with the source's `commitSeq`. Before it, the carrier reads the
    /// source again and does not start the target unless the source is `committed`.
    pub(super) fn start(&self, run: &mut Run) -> Next {
        if self.is_forcing(&run.move_id) {
            return Next::End(forced());
        }
        let source = match self.status(End::Source, &run.move_id, Persist::Patient) {
            Ok(source) => source,
            Err(Halt::Person) => return self.bring_back(run, cancelled()),
            Err(halt) => return Next::End(self.ended_by(End::Source, halt, Cause::Cancelled)),
        };
        let Some(committed) = source.filter(|info| info.state == MoveState::Committed) else {
            // The source did not commit (or someone released it): the target never starts.
            let outcome = Outcome::Stopped {
                cause: Cause::NotCommitted,
                try_again: false,
            };
            return self.release_target(run, outcome);
        };
        // The source is committed, and either says no `commitSeq` or one other than the carrier
        // heard: it is not this move's commit that the carrier can start, and what the source holds
        // is not for the carrier to undo. The person decides (Bring it back, or force).
        let heard = run.commit_seq.as_ref();
        let Some(seq) = committed
            .commit_seq
            .filter(|seq| heard.is_none_or(|heard| heard == seq))
        else {
            return Next::End(Outcome::Paused(Pause::Nowhere));
        };
        self.tell(Report::Phase(MovePhase::Starting));
        match self.start_target(run, &seq) {
            Started::Done(started) => Next::End(Outcome::Moved(Box::new(started_arrival(
                &run.arrival,
                *started,
            )))),
            Started::Person => self.bring_back(run, cancelled()),
            Started::Forced => Next::End(forced()),
            Started::Nowhere => Next::End(Outcome::Paused(Pause::Nowhere)),
        }
    }

    /// Sends `move.start` until the target answers, reading its status when an answer is lost, and
    /// waits for `started`.
    fn start_target(&self, run: &Run, seq: &str) -> Started {
        let request = Request::MoveStart(soyeht_protocol::MoveStartParams {
            move_id: run.move_id.clone(),
            commit_seq: seq.to_owned(),
            r#continue: run.choice.continue_work,
            idempotency_key: run.key("start"),
        });
        let target = self.party(End::Target).machine;
        let mut lost = false;
        loop {
            if self.is_forcing(&run.move_id) {
                return Started::Forced;
            }
            match target.call(&request) {
                Ok(_) => break,
                Err(error) if is_lost(&error) => {
                    self.note_failure(End::Target);
                    if !lost {
                        self.tell(Report::Unreachable(End::Target));
                        lost = true;
                    }
                    // The answer may be all that was lost: the target says where the move is.
                    match self.status(End::Target, &run.move_id, Persist::Times(0)) {
                        Ok(Some(info)) if info.state == MoveState::Started => {
                            return Started::Done(Box::new(Seen::from(info)));
                        }
                        Ok(Some(info)) if info.state == MoveState::Starting => break,
                        // Someone brought the move back: the target will not start.
                        Ok(Some(info)) if info.state == MoveState::Cancelled => {
                            return Started::Nowhere;
                        }
                        Ok(_) | Err(Halt::Failed(_)) => {}
                        Err(Halt::Person) => return Started::Person,
                    }
                    if self.control.is_cancelled() {
                        return Started::Person;
                    }
                    if self.is_forcing(&run.move_id) {
                        return Started::Forced;
                    }
                    self.time.pause(std::time::Duration::from_secs(1));
                }
                // ignored: whichever way the target refused or failed the start, nothing runs
                // until the person chooses, and what they are shown does not depend on which.
                Err(_) => return Started::Nowhere,
            }
        }
        if lost {
            self.tell(Report::Reached(End::Target));
        }
        let started = self.wait_for(End::Target, &run.move_id, |seen| match seen.state {
            Some(MoveState::Started) => Some(Some(seen.clone())),
            Some(MoveState::Cancelled) => Some(None),
            _ => None,
        });
        match started {
            Ok(Some(started)) => Started::Done(Box::new(started)),
            Ok(None) | Err(Halt::Failed(_)) => Started::Nowhere,
            Err(Halt::Person) => Started::Person,
        }
    }

    /// The target is cancelled and the source is left as it is: the move never committed.
    fn release_target(&self, run: &Run, outcome: Outcome) -> Next {
        let tries = Persist::Times(client_policy::MOVE_PART_RETRIES);
        match self.cancel(End::Target, run, tries) {
            Ok(()) => Next::End(outcome),
            Err(halt) => Next::End(self.ended_by(End::Target, halt, Cause::Cancelled)),
        }
    }

    /// What the person chose for a move that is open and that this run does not drive (section 10.5)
    /// or that it paused: finish it, cancel it (before the commit) or bring it back (after), or
    /// force the source's release because the target cannot be asked.
    pub(super) fn settle(&self, move_id: &str, choice: &Choice, decision: Decision) -> Outcome {
        match decision {
            Decision::Finish => self.take_up(move_id, choice),
            Decision::Cancel => self.cancel_move(move_id, choice),
            Decision::Force => self.force_release(move_id),
            Decision::CancelAlone => self
                .cancel_source(move_id, choice)
                .unwrap_or_else(|paused| paused),
            Decision::ForceAlone => self
                .force_source(move_id)
                .unwrap_or_else(|halt| match halt {
                    Halt::Failed(error) if is_lost(&error) => {
                        Outcome::Paused(Pause::CancellingHere)
                    }
                    halt => self.ended_by(End::Source, halt, Cause::Cancelled),
                }),
        }
    }

    /// Takes up a move a client left (section 10.5, "Finish"): it asks both engines where the move
    /// is and goes on from there.
    fn take_up(&self, move_id: &str, choice: &Choice) -> Outcome {
        let (mut run, source, target) = match self.open(move_id, choice, Reach::Wait) {
            Ok(open) => open,
            Err(outcome) => return outcome,
        };
        run.manifest = self.source.machine.prepared_manifest(move_id);
        match resume_at(state_of(&source).as_ref(), state_of(&target).as_ref()) {
            Resume::Go(step) => {
                run.commit_seq = source.and_then(|info| info.commit_seq);
                self.advance(run, step)
            }
            Resume::Started => {
                let arrival = target
                    .map(Seen::from)
                    .map(|seen| started_arrival(&run.arrival, seen));
                Outcome::Moved(Box::new(arrival.unwrap_or(run.arrival)))
            }
            Resume::Release(undo) => {
                let outcome = cancelled();
                self.finish_release(&run, undo, outcome)
            }
            Resume::Nowhere => Outcome::Paused(Pause::Nowhere),
            Resume::Nothing => cancelled(),
        }
    }

    /// "Cancel the move" for a move that is open: before the commit both engines are cancelled; once
    /// the commit has begun, this is "Bring it back" (section 8.3), and a commit that is still
    /// running is waited for by the source's own cancel.
    fn cancel_move(&self, move_id: &str, choice: &Choice) -> Outcome {
        let (run, source, target) = match self.open(move_id, choice, Reach::Cancelling) {
            Ok(open) => open,
            Err(outcome) => return outcome,
        };
        let next = match (state_of(&source), state_of(&target)) {
            (Some(MoveState::Committed | MoveState::Committing), _) => {
                self.bring_back(&run, cancelled())
            }
            (Some(state), target) if !is_final(&state) => {
                let undo = if target.is_some() {
                    Undo::Both
                } else {
                    Undo::Source
                };
                let outcome = cancelled();
                self.release(&run, undo, outcome)
            }
            (_, Some(state)) if !is_final(&state) => {
                let outcome = cancelled();
                self.release_target(&run, outcome)
            }
            _ => Next::End(cancelled()),
        };
        match next {
            Next::End(outcome) => outcome,
            Next::Go(step) => self.advance(run, step),
        }
    }

    /// "Cancel the move" when the window has no computer to ask at the other end: only the source is
    /// asked. It is released while it has not committed; one that has can only be released by force,
    /// which the person chooses. A source that does not answer is asked for a request's time, and
    /// then the cancel is not done here yet.
    fn cancel_source(&self, move_id: &str, choice: &Choice) -> Result<Outcome, Outcome> {
        let source = match self.status(End::Source, move_id, Persist::Bounded) {
            Err(Halt::Failed(error)) if is_lost(&error) => {
                return Err(Outcome::Paused(Pause::CancellingHere));
            }
            status => self.heard(End::Source, status, None)?,
        };
        match state_of(&source) {
            Some(MoveState::Committed) => return Err(Outcome::Paused(Pause::Nowhere)),
            Some(MoveState::Committing) => return Err(Outcome::Paused(Pause::Committing)),
            Some(state) if !is_final(&state) => {}
            _ => return Ok(cancelled()),
        }
        let run = Run::new(move_id.to_owned(), self.time.new_id(), choice);
        let tries = Persist::Times(client_policy::MOVE_PART_RETRIES);
        self.cancel(End::Source, &run, tries)
            .map(|()| cancelled())
            .map_err(|halt| match halt {
                Halt::Failed(error) if is_lost(&error) => Outcome::Paused(Pause::CancellingHere),
                Halt::Failed(error) if is_busy(&error) => Outcome::Paused(Pause::Committing),
                halt => self.ended_by(End::Source, halt, Cause::Cancelled),
            })
    }

    fn finish_release(&self, run: &Run, undo: Undo, outcome: Outcome) -> Outcome {
        match self.release(run, undo, outcome) {
            Next::End(outcome) => outcome,
            Next::Go(_) => Outcome::Paused(Pause::Cancelling),
        }
    }

    /// The person forces the source's release because the target cannot be asked (section 8.3). The
    /// carrier looks at the target first: a target that runs the session is not forced against, and
    /// one that holds no move (it answers `not_found`, or the move is `cancelled` there) leaves only
    /// the force, which waits for nothing of the carrier's. A target that does not answer is waited
    /// for: `forceReleaseAfterMs` after the carrier first failed to reach it, or after its last
    /// failed try. The source engine refuses the force until its own lease has passed.
    fn force_release(&self, move_id: &str) -> Outcome {
        let gone = match self.status(End::Target, move_id, Persist::Probe) {
            Ok(None) => true,
            Ok(Some(info)) => match info.state {
                MoveState::Started => {
                    let started = started_arrival(&Arrival::default(), Seen::from(info));
                    return Outcome::Moved(Box::new(started));
                }
                MoveState::Cancelled | MoveState::Released => true,
                // The target answers and holds the move: it is asked, not forced against, and the
                // source is released after its own answer (section 8.3, "Bring it back").
                _ => return self.bring_back_unasked(move_id),
            },
            Err(Halt::Failed(error)) if is_lost(&error) => false,
            Err(halt) => return self.ended_by(End::Target, halt, Cause::Cancelled),
        };
        let waited = gone
            || self.last_failure(End::Target).is_some_and(|at| {
                self.time.now_ms().saturating_sub(at) >= client_policy::MOVE_FORCE_RELEASE_AFTER_MS
            });
        if !waited {
            return Outcome::Paused(Pause::TooSoon);
        }
        self.force_source(move_id)
            .unwrap_or_else(|halt| self.ended_by(End::Source, halt, Cause::Cancelled))
    }

    /// The force itself, which only the source is asked: its engine refuses it until its lease has
    /// passed, and that is the whole guard when the window has no computer to ask at the other end.
    fn force_source(&self, move_id: &str) -> Result<Outcome, Halt> {
        self.set_forcing(Some(move_id));
        let request = cancel_request(move_id, End::Source, Cancel::Force);
        let answer = self.ask::<MoveStateResult>(
            End::Source,
            &request,
            Persist::Times(client_policy::MOVE_PART_RETRIES),
        );
        if answer.is_err() {
            self.set_forcing(None);
        }
        match answer {
            Ok(_) => Ok(forced()),
            Err(Halt::Failed(error)) => match self.refusal_of(End::Source, &error) {
                Some(Outcome::Refused(refused))
                    if refused
                        .findings
                        .iter()
                        .any(|finding| finding.reason == MoveRefusal::LeaseRunning) =>
                {
                    Ok(Outcome::Paused(Pause::TooSoon))
                }
                Some(outcome) => Ok(outcome),
                None => Err(Halt::Failed(error)),
            },
            Err(halt) => Err(halt),
        }
    }

    /// "Bring it back" for a move this call did not run, from its id alone.
    fn bring_back_unasked(&self, move_id: &str) -> Outcome {
        let run = Run::new(move_id.to_owned(), self.time.new_id(), &Choice::default());
        match self.bring_back(&run, cancelled()) {
            Next::End(outcome) => outcome,
            Next::Go(_) => Outcome::Paused(Pause::Cancelling),
        }
    }

    fn set_forcing(&self, move_id: Option<&str>) {
        *self.forcing.lock().unwrap_or_else(PoisonError::into_inner) = move_id.map(str::to_owned);
    }

    pub(super) fn is_forcing(&self, move_id: &str) -> bool {
        self.forcing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_deref()
            == Some(move_id)
    }

    /// The move as the two engines say it: what the carrier holds of it, and each end's status.
    ///
    /// Reading changes nothing, so when the person cancels the call that waits for an answer, the
    /// move is where it was and still waits for them: the pause is the answer (section 10.5).
    ///
    /// A person who cancels a move the source still holds only prepared does not need the target:
    /// when it does not answer, it is taken for a target that holds nothing, and the source is
    /// released alone (section 8.3). The source never starts an uncommitted move.
    fn open(
        &self,
        move_id: &str,
        choice: &Choice,
        reach: Reach,
    ) -> Result<(Run, Option<MoveInfo>, Option<MoveInfo>), Outcome> {
        let source = self.read(End::Source, move_id, Persist::Patient, None)?;
        let held = Some(source.as_ref());
        let before_commit = matches!(
            state_of(&source),
            Some(MoveState::Preparing | MoveState::Prepared)
        );
        let target = match (reach, before_commit) {
            (Reach::Cancelling, true) => {
                let tries = Persist::Times(client_policy::MOVE_PART_RETRIES);
                // A bounded ask does not wait for the person, so its halt is never theirs.
                match self.status(End::Target, move_id, tries) {
                    Ok(info) => info,
                    Err(Halt::Failed(error)) if is_lost(&error) => None,
                    Err(halt) => return Err(self.ended_by(End::Target, halt, Cause::Cancelled)),
                }
            }
            _ => self.read(End::Target, move_id, Persist::Patient, held)?,
        };
        let run = Run::new(move_id.to_owned(), self.time.new_id(), choice);
        Ok((run, source, target))
    }

    fn read(
        &self,
        end: End,
        move_id: &str,
        persist: Persist,
        held: Option<Option<&MoveInfo>>,
    ) -> Result<Option<MoveInfo>, Outcome> {
        self.heard(end, self.status(end, move_id, persist), held)
    }

    /// What a status answer is: the move, or the pause or the end the failure makes.
    fn heard(
        &self,
        end: End,
        answer: Result<Option<MoveInfo>, Halt>,
        held: Option<Option<&MoveInfo>>,
    ) -> Result<Option<MoveInfo>, Outcome> {
        answer.map_err(|halt| match halt {
            Halt::Person => pause_while_reading(held),
            halt => self.ended_by(end, halt, Cause::Cancelled),
        })
    }
}

/// How an open move is read: the target is waited for, or (when the person cancels a move that has
/// not committed) given up on after the carrier's tries.
#[derive(Debug, Clone, Copy)]
enum Reach {
    Wait,
    Cancelling,
}

/// What the person's cancel of the reading of a move leaves, by what the source said: nothing was
/// read (the cancel came during the source's read) or a move held only prepared waits at its copy;
/// one the source committed waits at the target that does not answer; a source that holds nothing
/// more (released, or it knows no such move) has nothing left to wait for, and the move is
/// cancelled, as the engines say.
fn pause_while_reading(source: Option<Option<&MoveInfo>>) -> Outcome {
    let Some(read) = source else {
        return Outcome::Paused(Pause::Copying);
    };
    match read.map(|info| &info.state) {
        Some(MoveState::Preparing | MoveState::Prepared) => Outcome::Paused(Pause::Copying),
        Some(MoveState::Committing | MoveState::Committed) => Outcome::Paused(Pause::Nowhere),
        _ => cancelled(),
    }
}

/// What the person chooses for a move that is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// "Finish" and "Try again": go on from where the engines say the move is.
    Finish,
    /// "Cancel the move" before the commit, and "Bring it back" after it.
    Cancel,
    /// Release the source by force, because the target cannot be asked.
    Force,
    /// [`Self::Cancel`] when the window has no computer to ask at the other end: the source alone.
    CancelAlone,
    /// [`Self::Force`] when the window has no computer to ask: the target is not tried and the carrier
    /// waits for nothing, so the source's lease is the only guard.
    ForceAlone,
}

impl Decision {
    /// The same choice for a move whose other end the window has no way to.
    pub(super) fn alone(self) -> Self {
        match self {
            Self::Cancel => Self::CancelAlone,
            Self::Force => Self::ForceAlone,
            other => other,
        }
    }
}

fn state_of(info: &Option<MoveInfo>) -> Option<MoveState> {
    info.as_ref().map(|info| info.state.clone())
}

enum Started {
    Done(Box<Seen>),
    Person,
    /// The person is releasing the source by force: the target is not started.
    Forced,
    Nowhere,
}

fn forced() -> Outcome {
    Outcome::Stopped {
        cause: Cause::Forced,
        try_again: false,
    }
}

fn is_final(state: &MoveState) -> bool {
    matches!(
        state,
        MoveState::Released | MoveState::Started | MoveState::Cancelled
    )
}

/// What a move that two engines hold in these states needs next (section 8.3).
#[derive(Debug, PartialEq)]
pub(super) enum Resume {
    Go(Step),
    /// The target runs the agent: the move is done.
    Started,
    /// The move is over on one side and the other still holds it.
    Release(Undo),
    /// The source committed and the target cannot start: the person decides.
    Nowhere,
    /// Neither engine holds an open move.
    Nothing,
}

pub(super) fn resume_at(source: Option<&MoveState>, target: Option<&MoveState>) -> Resume {
    use MoveState::{
        Arrived, Cancelled, Committed, Committing, Materializing, Prepared, Preparing, Received,
        Receiving, Released, Started, Starting,
    };
    match (source, target) {
        (_, Some(Started)) => Resume::Started,
        (Some(Committed), Some(Arrived | Starting)) => Resume::Go(Step::Start),
        (Some(Committed), _) => Resume::Nowhere,
        (Some(Committing), _) => Resume::Go(Step::Commit),
        (Some(Preparing), None) => Resume::Go(Step::Prepare),
        (Some(Prepared), None | Some(Receiving)) => Resume::Go(Step::Receive),
        (Some(Prepared), Some(Received | Materializing)) => Resume::Go(Step::Materialize),
        (Some(Prepared), Some(Arrived)) => Resume::Go(Step::Commit),
        (Some(Prepared | Preparing), Some(Cancelled)) => Resume::Release(Undo::Source),
        (Some(Released) | None, Some(Cancelled)) | (None, None) => Resume::Nothing,
        (Some(Released) | None, Some(_)) => Resume::Release(Undo::Target),
        (Some(_), _) => Resume::Nothing,
    }
}
