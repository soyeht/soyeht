//! The last step, and the ways back: starting the target once the source has committed, taking up a
//! move that a client left, and releasing the source by force.

use super::{
    carrier::{Call, Choice, End},
    outcome::{Arrival, Cause, Outcome, Pause, Report},
    seen::Seen,
    steps::{
        Cancel, Next, Run, Step, Undo, cancel_request, cancelled, commit_stopped, started_arrival,
    },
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
            Err(Halt::Person) => return self.bring_back(run, cancelled(), true),
            // ignored: the source already committed, so an unexpected status error never says
            // "nothing was lost"; the person decides from the post-commit recovery options.
            Err(_) => return Next::End(Outcome::Paused(Pause::Nowhere)),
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
        let started = self.start_target(run, &seq);
        self.finish_start(run, started)
    }

    pub(super) fn wait_for_start(&self, run: &mut Run) -> Next {
        if self.is_forcing(&run.move_id) {
            return Next::End(forced());
        }
        self.tell(Report::Phase(MovePhase::Starting));
        let started = self.wait_started(run, false);
        self.finish_start(run, started)
    }

    fn finish_start(&self, run: &mut Run, started: Started) -> Next {
        match started {
            Started::Done(started) => Next::End(Outcome::Moved(Box::new(started_arrival(
                &run.arrival,
                *started,
            )))),
            Started::Arrived => {
                if run.start_retried {
                    Next::End(Outcome::Paused(Pause::Nowhere))
                } else {
                    run.start_retried = true;
                    Next::Go(Step::Start)
                }
            }
            Started::Person => self.bring_back(run, cancelled(), true),
            Started::Forced => Next::End(forced()),
            Started::Nowhere => Next::End(Outcome::Paused(Pause::Nowhere)),
        }
    }

    /// Sends `move.start` until the target answers, reading its status when an answer is lost, and
    /// waits for `started`.
    fn start_target(&self, run: &Run, seq: &str) -> Started {
        let idempotency_key = if run.start_retried {
            run.run_key("start.retry")
        } else {
            run.run_key("start")
        };
        let request = Request::MoveStart(soyeht_protocol::MoveStartParams {
            move_id: run.move_id.clone(),
            commit_seq: seq.to_owned(),
            r#continue: run.choice.continue_work,
            idempotency_key,
        });
        let target = self.party(End::Target).machine;
        let mut lost = false;
        loop {
            if self.is_forcing(&run.move_id) {
                return Started::Forced;
            }
            match target.call(&request) {
                Ok(_) => break,
                Err(error) if is_lost(&error) || super::steps::is_busy(&error) => {
                    if is_lost(&error) {
                        self.note_failure(End::Target);
                        if !lost {
                            self.tell(Report::Unreachable(End::Target));
                            lost = true;
                        }
                    } else if lost {
                        self.tell(Report::Reached(End::Target));
                        lost = false;
                    }
                    // The answer may be all that was lost, or another call is placing the session:
                    // the target says where the move is.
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
                    self.time.pause(super::wait::RETRY_PAUSE);
                }
                // ignored: whichever way the target refused or failed the start, nothing runs
                // until the person chooses, and what they are shown does not depend on which.
                Err(_) => return Started::Nowhere,
            }
        }
        self.wait_started(run, lost)
    }

    fn wait_started(&self, run: &Run, lost: bool) -> Started {
        if lost {
            self.tell(Report::Reached(End::Target));
        }
        let started = self.wait_for(End::Target, &run.move_id, |seen| match seen.state {
            Some(MoveState::Started) => Some(Started::Done(Box::new(seen.clone()))),
            // Only a current status read of `arrived` proves a regression from `starting`; an
            // older `move.updated(arrived)` from before `move.start` may still sit in the inbox.
            Some(MoveState::Arrived) if seen.from_status => Some(Started::Arrived),
            Some(MoveState::Cancelled) => Some(Started::Nowhere),
            _ => None,
        });
        match started {
            Ok(result) => result,
            Err(Halt::Failed(_)) => Started::Nowhere,
            Err(Halt::Person) => Started::Person,
        }
    }

    /// The target is cancelled and the source is left as it is: the move never committed.
    fn release_target(&self, run: &Run, outcome: Outcome) -> Next {
        let tries = Persist::Times(client_policy::MOVE_PART_RETRIES);
        match self.cancel(End::Target, run, tries) {
            Ok(Some(MoveState::Started)) => Next::End(self.arrived_started(run)),
            Ok(_) => Next::End(outcome),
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
            Decision::ForceAlone => self.force_source(move_id),
        }
    }

    /// Takes up a move a client left (section 10.5, "Finish"): it asks both engines where the move
    /// is and goes on from there.
    fn take_up(&self, move_id: &str, choice: &Choice) -> Outcome {
        let (mut run, source, target) = match self.open(move_id, choice, Reach::Wait) {
            Ok(open) => open,
            Err(outcome) => return outcome,
        };
        run.manifest = source
            .as_ref()
            .and_then(|info| info.manifest.clone())
            .or_else(|| self.source.machine.prepared_manifest(move_id));
        // A move whose source is back at `prepared` because a commit failed or the folder changed
        // is over while the target is still before `starting`: cancel both ends at once and offer
        // "Try again" without committing again.
        if !matches!(
            state_of(&target),
            Some(MoveState::Starting | MoveState::Started)
        ) && let Some(outcome) = source
            .as_ref()
            .filter(|info| info.state == MoveState::Prepared)
            .and_then(|info| commit_stopped(info.reason.as_deref()))
        {
            let undo = if target.as_ref().is_some_and(|info| !is_final(&info.state)) {
                Undo::Both
            } else {
                Undo::Source
            };
            return self.finish_release(&run, undo, outcome);
        }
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
        let next = match (state_of(&source), target) {
            (Some(MoveState::Committed), _) => self.bring_back(&run, cancelled(), true),
            (Some(MoveState::Committing), _) => self.bring_back(&run, cancelled(), false),
            (Some(state), target) if !is_final(&state) => {
                let undo = if target.is_some() {
                    Undo::Both
                } else {
                    Undo::Source
                };
                let outcome = cancelled();
                self.release(&run, undo, outcome)
            }
            (_, Some(target)) if !is_final(&target.state) => {
                let outcome = cancelled();
                self.release_target(&run, outcome)
            }
            (_, Some(target)) if target.state == MoveState::Started => {
                return Outcome::Moved(Box::new(started_arrival(&run.arrival, Seen::from(target))));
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
    /// which the person chooses.
    fn cancel_source(&self, move_id: &str, choice: &Choice) -> Result<Outcome, Outcome> {
        let source = self.read_source(move_id, Reach::Cancelling)?;
        match state_of(&source) {
            Some(MoveState::Committed) => return Err(Outcome::Paused(Pause::Nowhere)),
            Some(MoveState::Committing) => return Err(Outcome::Paused(Pause::Committing)),
            Some(state) if !is_final(&state) => {}
            _ => return Ok(cancelled()),
        }
        let run = Run::new(move_id.to_owned(), self.time.new_id(), choice);
        let tries = Persist::Times(client_policy::MOVE_PART_RETRIES);
        self.cancel(End::Source, &run, tries)
            .map(|_| cancelled())
            .map_err(|halt| self.unreleased(halt, false))
    }

    fn finish_release(&self, run: &Run, undo: Undo, outcome: Outcome) -> Outcome {
        match self.release(run, undo, outcome) {
            Next::End(outcome) => outcome,
            Next::Go(_) => Outcome::Paused(Pause::Cancelling),
        }
    }

    /// The person forces the source's release because the target cannot be asked (section 8.3). The
    /// carrier looks at the target first: a target that runs the session is not forced against, one
    /// that holds no move (it answers `not_found`) leaves only the force which waits for nothing of
    /// the carrier's, and one that holds the move or already cancelled it brings the session back
    /// with `targetCancelled` instead of forcing. A target that does not answer is waited for:
    /// `forceReleaseAfterMs` after the carrier first failed to reach it, or after its last failed
    /// try. The source engine refuses the force until its own lease has passed.
    fn force_release(&self, move_id: &str) -> Outcome {
        let gone = match self.status(End::Target, move_id, Persist::Probe) {
            Ok(None) => true,
            Ok(Some(info)) => match info.state {
                MoveState::Started => {
                    let started = started_arrival(&Arrival::default(), Seen::from(info));
                    return Outcome::Moved(Box::new(started));
                }
                MoveState::Released => true,
                // The target answers and holds the move (or already cancelled it): it is asked,
                // not forced against, and the source is released after its own answer (section 8.3,
                // "Bring it back").
                _ => return self.bring_back_unasked(move_id),
            },
            Err(Halt::Failed(error)) if is_lost(&error) => false,
            // ignored: the source already committed, so an unexpected error never says "nothing was
            // lost".
            Err(_) => return Outcome::Paused(Pause::Nowhere),
        };
        let waited = gone
            || self.last_failure(End::Target).is_some_and(|at| {
                self.time.now_ms().saturating_sub(at) >= client_policy::MOVE_FORCE_RELEASE_AFTER_MS
            });
        if !waited {
            return Outcome::Paused(Pause::TooSoon);
        }
        self.force_source(move_id)
    }

    /// The force itself, which only the source is asked: its engine refuses it until its lease has
    /// passed, and that is the whole guard when the window has no computer to ask at the other end.
    /// A source that does not take it still holds the move ([`Self::unreleased`]).
    fn force_source(&self, move_id: &str) -> Outcome {
        self.note_committed(move_id);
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
            Ok(_) => {
                self.clear_committed(move_id);
                forced()
            }
            Err(Halt::Failed(error)) => match self.refusal_of(End::Source, &error) {
                Some(Outcome::Refused(refused))
                    if refused
                        .findings
                        .iter()
                        .any(|finding| finding.reason == MoveRefusal::LeaseRunning) =>
                {
                    Outcome::Paused(Pause::TooSoon)
                }
                Some(outcome) => outcome,
                None => self.unreleased(Halt::Failed(error), true),
            },
            Err(halt) => self.unreleased(halt, true),
        }
    }

    /// "Bring it back" for a move this call did not run, from its id alone.
    fn bring_back_unasked(&self, move_id: &str) -> Outcome {
        let run = Run::new(move_id.to_owned(), self.time.new_id(), &Choice::default());
        match self.bring_back(&run, cancelled(), true) {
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
    /// move is where it was and still waits for them: the pause is the answer (section 10.5). So it
    /// is when the source does not answer a cancel.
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
        let source = self.read_source(move_id, reach)?;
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
                    // ignored: the source still holds the move, so nothing says "nothing was lost".
                    Err(_) => return Err(Outcome::Paused(Pause::Cancelling)),
                }
            }
            _ => match self.status(End::Target, move_id, Persist::Patient) {
                Ok(info) => info,
                Err(Halt::Person) => return Err(pause_while_reading(source.as_ref())),
                // ignored: the source has committed or may have, and the person decides.
                Err(_)
                    if matches!(
                        state_of(&source),
                        Some(MoveState::Committing | MoveState::Committed)
                    ) =>
                {
                    return Err(Outcome::Paused(Pause::Nowhere));
                }
                // ignored: the source still holds the move, which waits at its copy.
                Err(_) if before_commit => return Err(Outcome::Paused(Pause::Copying)),
                Err(halt) => return Err(self.ended_by(End::Target, halt, Cause::Cancelled)),
            },
        };
        let run = Run::new(move_id.to_owned(), self.time.new_id(), choice);
        Ok((run, source, target))
    }

    /// Where the source holds the move. A call that finishes the move waits for the answer until the
    /// person gives up, and the move waits at its copy (or nowhere if already known committed); one
    /// that cancels it asks for a request's time at most, and says that the source did not answer.
    fn read_source(&self, move_id: &str, reach: Reach) -> Result<Option<MoveInfo>, Outcome> {
        let persist = match reach {
            Reach::Wait => Persist::Patient,
            Reach::Cancelling => Persist::Bounded,
        };
        let committed = self.is_committed(move_id);
        self.status(End::Source, move_id, persist)
            .map_err(|halt| match (reach, halt) {
                (Reach::Wait, _) if committed => Outcome::Paused(Pause::Nowhere),
                (Reach::Wait, _) => Outcome::Paused(Pause::Copying),
                (Reach::Cancelling, Halt::Person) => {
                    Outcome::Paused(Pause::CancellingHere { committed })
                }
                (Reach::Cancelling, halt) => self.unreleased(halt, committed),
            })
    }
}

/// How an open move is read: both ends are waited for, or (when the person cancels) the source for as
/// long as any request may take, and the target of a move that has not committed for the carrier's
/// tries.
#[derive(Debug, Clone, Copy)]
enum Reach {
    Wait,
    Cancelling,
}

/// What the person's cancel of the reading of the target leaves, by what the source said: a move
/// held only prepared waits at its copy; one the source committed waits at the target that does not
/// answer; a source that holds nothing more (released, or it knows no such move) has nothing left to
/// wait for, and the move is cancelled, as the engines say.
fn pause_while_reading(source: Option<&MoveInfo>) -> Outcome {
    match source.map(|info| &info.state) {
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
    /// The target went back from `starting` to `arrived`, so the ordinary start step runs again.
    Arrived,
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
        (Some(Committed), Some(Arrived)) => Resume::Go(Step::Start),
        (Some(Committed), Some(Starting)) => Resume::Go(Step::WaitStarted),
        (Some(Committed), _) => Resume::Nowhere,
        (Some(Committing), _) => Resume::Go(Step::Commit),
        (Some(Preparing), None) => Resume::Go(Step::WaitPrepared),
        (Some(Prepared), None | Some(Receiving)) => Resume::Go(Step::Receive),
        (Some(Prepared), Some(Received)) => Resume::Go(Step::Materialize),
        (Some(Prepared), Some(Materializing)) => Resume::Go(Step::WaitMaterialized),
        (Some(Prepared), Some(Arrived)) => Resume::Go(Step::Commit),
        (Some(Prepared), Some(Starting)) => Resume::Nowhere,
        (Some(Prepared | Preparing), Some(Cancelled)) => Resume::Release(Undo::Source),
        (Some(Released) | None, Some(Cancelled)) | (None, None) => Resume::Nothing,
        (Some(Released) | None, Some(_)) => Resume::Release(Undo::Target),
        (Some(_), _) => Resume::Nothing,
    }
}
