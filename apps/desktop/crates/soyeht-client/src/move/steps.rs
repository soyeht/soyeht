//! The steps of section 10.1, in their order, and what each failure of section 8.3 does.

use super::{
    carrier::{Call, Choice, End, kind_of, refused},
    outcome::{Arrival, Cause, Outcome, Pause, Report},
    seen::Seen,
    wait::{Halt, Persist, is_lost},
};
use soyeht_protocol::{
    ErrorKind, MoveCancelParams, MoveCommitParams, MoveManifest, MoveMaterializeParams,
    MoveMissing, MovePhase, MovePrepareParams, MovePrepareResult, MoveReceiveParams,
    MoveReceiveResult, MoveRefusal, MoveState, MoveStateResult, Request, client_policy,
};

/// Where a move is, in the carrier's own order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Prepare,
    Receive,
    Copy,
    Materialize,
    Commit,
    Start,
}

pub(super) enum Next {
    Go(Step),
    End(Outcome),
}

/// What the carrier holds of one move while it drives it.
pub(super) struct Run {
    pub move_id: String,
    /// Names this run of the move: what a run asks again, and an answer from an earlier run would
    /// be wrong for (`move.receive`, the parts), has a key that holds it.
    pub nonce: String,
    pub choice: Choice,
    pub manifest: Option<MoveManifest>,
    pub missing: Vec<MoveMissing>,
    pub commit_seq: Option<String>,
    pub arrival: Arrival,
}

impl Run {
    pub fn new(move_id: String, nonce: String, choice: &Choice) -> Self {
        Self {
            move_id,
            nonce,
            choice: choice.clone(),
            manifest: None,
            missing: Vec::new(),
            commit_seq: None,
            arrival: Arrival::default(),
        }
    }

    /// The key of a step that moves the move: the same move and the same step are the same request,
    /// in whatever run (contract 26, section 3, rule 5).
    pub fn key(&self, step: &str) -> String {
        format!("{}.{step}", self.move_id)
    }

    /// The key of a request that a later run asks again and wants a new answer to: the engine
    /// answers a repeated key with its first answer (contract 08, R09).
    pub fn run_key(&self, step: &str) -> String {
        format!("{}.{step}.{}", self.move_id, self.nonce)
    }
}

/// How far a failed step got, which decides what is undone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Undo {
    /// Only the source holds the move (the target refused, or has nothing).
    Source,
    /// Only the target holds it (the source is released already).
    Target,
    /// Both hold it: the target is cancelled first, then the source.
    Both,
}

impl Call<'_, '_> {
    /// Steps 3 to 8 of section 10.1 for a new move.
    pub(super) fn begin(&self, choice: &Choice) -> Outcome {
        let run = Run::new(self.time.new_id(), self.time.new_id(), choice);
        self.tell(Report::Move(run.move_id.clone()));
        self.advance(run, Step::Prepare)
    }

    pub(super) fn advance(&self, mut run: Run, mut step: Step) -> Outcome {
        loop {
            let next = match step {
                Step::Prepare => self.prepare(&mut run),
                Step::Receive => self.receive(&mut run),
                Step::Copy => self.copy(&mut run),
                Step::Materialize => self.materialize(&mut run),
                Step::Commit => self.commit(&mut run),
                Step::Start => self.start(&mut run),
            };
            match next {
                Next::Go(next) => step = next,
                Next::End(outcome) => return outcome,
            }
        }
    }

    fn prepare(&self, run: &mut Run) -> Next {
        // The agent is stopped only when the person asked for the turn to be stopped.
        if run.choice.stop_turn {
            self.tell(Report::Phase(MovePhase::Stopping));
        }
        let request = Request::MovePrepare(MovePrepareParams {
            pane_id: run.choice.pane_id.clone(),
            move_id: run.move_id.clone(),
            peer: self.target.peer.clone(),
            stop_turn: run.choice.stop_turn.then_some(true),
            idempotency_key: run.key("prepare"),
        });
        if let Err(halt) = self.ask::<MovePrepareResult>(End::Source, &request, Persist::Patient) {
            return self.prepare_failed(run, halt);
        }
        self.tell(Report::Phase(MovePhase::Packing));
        let seen = self.wait_for(End::Source, &run.move_id, |seen| match seen.state {
            Some(MoveState::Prepared) => Some(Ok(seen.clone())),
            Some(MoveState::Released) => Some(Err(seen.clone())),
            _ => None,
        });
        match seen {
            Ok(Ok(prepared)) => {
                run.manifest = prepared.manifest.or_else(|| run.manifest.take());
                Next::Go(Step::Receive)
            }
            Ok(Err(released)) => Next::End(outcome_of_release(End::Source, &released)),
            Err(halt) => self.prepare_failed(run, halt),
        }
    }

    /// The source did not get to `prepared`. An engine's refusal means it holds no fence. Any other
    /// end (the person's cancel, an error that says nothing of what the source did) may have come
    /// after the fence, so the source is asked to release it (an engine that holds nothing of the
    /// move has nothing to release).
    fn prepare_failed(&self, run: &Run, halt: Halt) -> Next {
        match halt {
            Halt::Person => self.release(run, Undo::Source, cancelled()),
            Halt::Failed(error) if self.refusal_of(End::Source, &error).is_some() => {
                Next::End(self.ended_by(End::Source, Halt::Failed(error), Cause::Cancelled))
            }
            halt => {
                let outcome = self.ended_by(End::Source, halt, Cause::Cancelled);
                self.release(run, Undo::Source, outcome)
            }
        }
    }

    /// `move.receive` of the run's manifest into the project the person chose, or with `clone` when
    /// the person chose to clone it on the target (never both, section 5.6).
    pub(super) fn receive_request(
        &self,
        run: &Run,
        manifest: MoveManifest,
        idempotency_key: String,
    ) -> Request {
        Request::MoveReceive(MoveReceiveParams {
            move_id: run.move_id.clone(),
            manifest,
            peer: self.source.peer.clone(),
            workspace_id: (!run.choice.clone_project).then(|| run.choice.workspace_id.clone()),
            clone: run.choice.clone_project.then_some(true),
            confirm_same_repository: run.choice.confirm_same_repository.then_some(true),
            idempotency_key,
        })
    }

    fn receive(&self, run: &mut Run) -> Next {
        if run.manifest.is_none() {
            run.manifest = self.source.machine.prepared_manifest(&run.move_id);
        }
        let Some(manifest) = run.manifest.clone() else {
            return Next::End(Outcome::Paused(Pause::CannotFinish));
        };
        let request = self.receive_request(run, manifest, run.run_key("receive"));
        match self.ask::<MoveReceiveResult>(End::Target, &request, Persist::Patient) {
            Ok(received) => {
                run.missing = received.missing;
                Next::Go(Step::Copy)
            }
            Err(halt) => self.undo(run, End::Target, halt),
        }
    }

    fn materialize(&self, run: &mut Run) -> Next {
        self.tell(Report::Phase(MovePhase::Unpacking));
        let request = Request::MoveMaterialize(MoveMaterializeParams {
            move_id: run.move_id.clone(),
            trust_worktree: run.choice.trust_worktree.then_some(true),
            idempotency_key: run.key("materialize"),
        });
        if let Err(halt) = self.ask::<MoveStateResult>(End::Target, &request, Persist::Patient) {
            return self.undo(run, End::Target, halt);
        }
        let seen = self.wait_for(End::Target, &run.move_id, |seen| match seen.state {
            Some(MoveState::Arrived) => Some(Ok(seen.clone())),
            Some(MoveState::Cancelled) => Some(Err(seen.clone())),
            _ => None,
        });
        match seen {
            Ok(Ok(arrived)) => {
                run.arrival = arrival_of(arrived);
                Next::Go(Step::Commit)
            }
            // The target cancelled itself: only the source still holds the move.
            Ok(Err(cancelled)) => self.release(
                run,
                Undo::Source,
                outcome_of_release(End::Target, &cancelled),
            ),
            Err(halt) => self.undo(run, End::Target, halt),
        }
    }

    fn commit(&self, run: &mut Run) -> Next {
        let request = Request::MoveCommit(MoveCommitParams {
            move_id: run.move_id.clone(),
            idempotency_key: run.key("commit"),
        });
        let committed = self
            .ask::<MoveStateResult>(End::Source, &request, Persist::Patient)
            .and_then(|_| {
                self.wait_for(End::Source, &run.move_id, |seen| match seen.state {
                    Some(MoveState::Committed) => Some(Commit::Committed(seen.commit_seq.clone())),
                    Some(MoveState::Prepared)
                        if seen.refusal() == Some(MoveRefusal::ChangedSincePrepare) =>
                    {
                        Some(Commit::Changed)
                    }
                    Some(MoveState::Released) => {
                        Some(Commit::Released(outcome_of_release(End::Source, seen)))
                    }
                    _ => None,
                })
            });
        match committed {
            Ok(Commit::Committed(seq)) => {
                run.commit_seq = seq;
                Next::Go(Step::Start)
            }
            Ok(Commit::Changed) => self.release(
                run,
                Undo::Both,
                Outcome::Stopped {
                    cause: Cause::ChangedSinceCapture,
                    try_again: true,
                },
            ),
            Ok(Commit::Released(outcome)) => self.release(run, Undo::Both, outcome),
            // The commit may have happened without the carrier hearing: the target is cancelled
            // first, and its own answer is what lets the source be released (section 8.3).
            Err(Halt::Person) => self.bring_back(run, cancelled()),
            // The source refused the commit: it did not commit, and nothing is brought back.
            Err(Halt::Failed(error)) if self.refusal_of(End::Source, &error).is_some() => {
                self.undo(run, End::Source, Halt::Failed(error))
            }
            // Any other failure says nothing of whether the source committed.
            Err(halt) => {
                let outcome = self.ended_by(End::Source, halt, Cause::Cancelled);
                self.bring_back(run, outcome)
            }
        }
    }

    /// The person's "Bring it back", and the cancel of a commit that was not heard: the target is
    /// asked to cancel, and the source is released only after the target's own answer. `outcome` is
    /// how the move ends when both are done.
    pub(super) fn bring_back(&self, run: &Run, outcome: Outcome) -> Next {
        let request = cancel_request(&run.move_id, End::Target, Cancel::Plain);
        let tries = Persist::Times(client_policy::MOVE_PART_RETRIES);
        // A target that is still busy with the move (it answers `pane_busy` to a cancel) is waited
        // for like a source that is still committing.
        let answer = self.ask_through_busy::<MoveStateResult>(End::Target, &request, tries);
        match answer.map(|answer| answer.state) {
            Ok(MoveState::Cancelled) => {}
            Ok(MoveState::Started) => return Next::End(self.arrived_started(run)),
            Ok(_) => return Next::End(Outcome::Paused(Pause::Nowhere)),
            // The target holds nothing of the move (its data was removed): only a forced release
            // is left, and the person chooses it.
            Err(Halt::Failed(error)) if is_not_found(&error) => {
                return Next::End(Outcome::Paused(Pause::Nowhere));
            }
            Err(Halt::Failed(error)) if is_lost(&error) => {
                return Next::End(Outcome::Paused(Pause::Nowhere));
            }
            // Still busy after the wait: the target has not undone the move yet.
            Err(Halt::Failed(error)) if is_busy(&error) => {
                return Next::End(Outcome::Paused(Pause::Cancelling));
            }
            Err(halt) => return Next::End(self.ended_by(End::Target, halt, Cause::Cancelled)),
        }
        let released = cancel_request(&run.move_id, End::Source, Cancel::TargetCancelled);
        // A source that is still `committing` waits for the commit before it takes the cancel
        // (section 8.1): it answers `pane_busy` until then.
        match self.ask_through_busy::<MoveStateResult>(End::Source, &released, tries) {
            Ok(_) => Next::End(outcome),
            Err(halt) => Next::End(self.unreleased(halt)),
        }
    }

    /// What the target says of a move it started, as an outcome.
    fn arrived_started(&self, run: &Run) -> Outcome {
        match self.status(
            End::Target,
            &run.move_id,
            Persist::Times(client_policy::MOVE_PART_RETRIES),
        ) {
            Ok(Some(info)) => {
                Outcome::Moved(Box::new(started_arrival(&run.arrival, Seen::from(info))))
            }
            _ => Outcome::Moved(Box::new(run.arrival.clone())),
        }
    }

    /// Cancels what a failed step left, the target first, and ends with `outcome`. A target that
    /// does not answer its cancel is given up on when the source is cancelled too, as it is when
    /// the person cancels a move that has not committed (section 8.3): the source, which never
    /// started the move on the target, is released alone, so it is not left fenced; what the
    /// target holds ends with its own cleanup. A source that does not take its own cancel still
    /// holds the move ([`Self::unreleased`]).
    pub(super) fn release(&self, run: &Run, undo: Undo, outcome: Outcome) -> Next {
        let tries = Persist::Times(client_policy::MOVE_PART_RETRIES);
        if undo != Undo::Source
            && let Err(failure) = self.cancel(End::Target, run, tries)
            && !(undo == Undo::Both && matches!(&failure, Halt::Failed(error) if is_lost(error)))
        {
            return Next::End(self.ended_by(End::Target, failure, Cause::Cancelled));
        }
        if undo == Undo::Target {
            return Next::End(outcome);
        }
        match self.cancel(End::Source, run, tries) {
            Ok(()) => Next::End(outcome),
            Err(failure) => Next::End(self.unreleased(failure)),
        }
    }

    /// How a cancel ends that the source did not take. One that did not answer still holds the move,
    /// and so does one that is busy, where the commit began after it was read. The person is told and
    /// can cancel again: "Try again" would begin another move of a session that this one still holds.
    pub(super) fn unreleased(&self, halt: Halt) -> Outcome {
        match halt {
            Halt::Failed(error) if is_lost(&error) => Outcome::Paused(Pause::CancellingHere),
            Halt::Failed(error) if is_busy(&error) => Outcome::Paused(Pause::Committing),
            halt => self.ended_by(End::Source, halt, Cause::Cancelled),
        }
    }

    pub(super) fn cancel(&self, end: End, run: &Run, persist: Persist) -> Result<(), Halt> {
        let request = cancel_request(&run.move_id, end, Cancel::Plain);
        match self.ask::<MoveStateResult>(end, &request, persist) {
            Ok(_) => Ok(()),
            // An engine that holds nothing of the move has nothing to cancel.
            Err(Halt::Failed(error)) if is_not_found(&error) => Ok(()),
            Err(halt) => Err(halt),
        }
    }

    /// A step failed with `halt` at `end`: undo what the move holds and say how it ended.
    pub(super) fn undo(&self, run: &Run, end: End, halt: Halt) -> Next {
        let undo = match (&halt, end) {
            // A target that refused holds no move: only the source is released.
            (Halt::Failed(error), End::Target) if self.refusal_of(end, error).is_some() => {
                Undo::Source
            }
            _ => Undo::Both,
        };
        let outcome = self.ended_by(end, halt, Cause::Cancelled);
        self.release(run, undo, outcome)
    }

    /// What a halt means as an outcome: the refusal an engine gave, the person's cancel as
    /// `person`, or the failure.
    pub(super) fn ended_by(&self, end: End, halt: Halt, person: Cause) -> Outcome {
        match halt {
            Halt::Person => Outcome::Stopped {
                cause: person,
                try_again: false,
            },
            Halt::Failed(error) => {
                self.refusal_of(end, &error)
                    .unwrap_or_else(|| Outcome::Stopped {
                        cause: Cause::Failed(kind_of(&error)),
                        try_again: true,
                    })
            }
        }
    }
}

/// What a `move.cancel` says besides the move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cancel {
    Plain,
    /// The source is released after the target's own answer `cancelled` (section 8.3).
    TargetCancelled,
    /// The source is released by force, whatever the target says.
    Force,
}

/// A `move.cancel` for `end`. The key says which end and which kind, so a plain cancel and one that
/// says the target cancelled are not taken for the same request.
pub(super) fn cancel_request(move_id: &str, end: End, kind: Cancel) -> Request {
    let step = match (end, kind) {
        (_, Cancel::Force) => "force",
        (End::Source, Cancel::TargetCancelled) => "cancel.source.after-target",
        (End::Source, Cancel::Plain) => "cancel.source",
        (End::Target, _) => "cancel",
    };
    Request::MoveCancel(MoveCancelParams {
        move_id: move_id.to_owned(),
        target_cancelled: (kind == Cancel::TargetCancelled).then_some(true),
        force: (kind == Cancel::Force).then_some(true),
        idempotency_key: format!("{move_id}.{step}"),
    })
}

/// The person cancelled, and the session is where it was.
pub(super) fn cancelled() -> Outcome {
    Outcome::Stopped {
        cause: Cause::Cancelled,
        try_again: false,
    }
}

enum Commit {
    Committed(Option<String>),
    Changed,
    Released(Outcome),
}

pub(super) fn is_busy(error: &crate::Error) -> bool {
    matches!(error, crate::Error::Remote(remote) if remote.data.kind == ErrorKind::PaneBusy)
}

fn is_not_found(error: &crate::Error) -> bool {
    matches!(error, crate::Error::Remote(remote) if remote.data.kind == ErrorKind::NotFound)
}

/// What a `released` or `cancelled` end says about why: a refusal of the contract, or words.
pub(super) fn outcome_of_release(end: End, seen: &Seen) -> Outcome {
    match (seen.refusal(), &seen.reason) {
        (Some(MoveRefusal::ChangedSincePrepare), _) => Outcome::Stopped {
            cause: Cause::ChangedSinceCapture,
            try_again: true,
        },
        (Some(reason), _) => refused(end.side(), reason),
        (None, Some(reason)) => Outcome::Stopped {
            cause: Cause::Released(reason.clone()),
            try_again: false,
        },
        (None, None) => Outcome::Stopped {
            cause: Cause::Released(String::new()),
            try_again: false,
        },
    }
}

pub(super) fn arrival_of(seen: Seen) -> Arrival {
    Arrival {
        pane_id: seen.pane_id,
        workspace_id: seen.workspace_id,
        branch: seen.branch,
        warnings: seen.warnings,
        continuation: seen.continuation,
        reason: None,
    }
}

/// The arrival with what the target said when the agent started.
pub(super) fn started_arrival(arrival: &Arrival, started: Seen) -> Arrival {
    Arrival {
        pane_id: started.pane_id.or_else(|| arrival.pane_id.clone()),
        workspace_id: started
            .workspace_id
            .or_else(|| arrival.workspace_id.clone()),
        branch: started.branch.or_else(|| arrival.branch.clone()),
        warnings: [arrival.warnings.clone(), started.warnings].concat(),
        continuation: started.continuation,
        reason: started.reason,
    }
}
