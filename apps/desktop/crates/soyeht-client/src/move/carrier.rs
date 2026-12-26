//! The carrier: who it talks to, what the person chose, and the calls that do not move anything.

use super::{
    machine::{Machine, Time, offers_session_move},
    outcome::{Cause, Outcome, Refused, Report},
    start::Decision,
};
use crate::{Error, Result};
use serde::de::DeserializeOwned;
use serde_json::Value;
use soyeht_protocol::{
    MoveCheckParams, MoveCheckResult, MoveFinding, MovePeer, MovePushParams, MovePushResult,
    MoveRefusal, MoveSide, MoveSummary, MoveTargetCheckParams, MoveTargetCheckResult, MoveWarning,
    Request,
};
use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

/// Which engine of the move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Source = 0,
    Target = 1,
}

impl End {
    /// The same end as the protocol names it.
    pub fn side(self) -> MoveSide {
        match self {
            Self::Source => MoveSide::Source,
            Self::Target => MoveSide::Target,
        }
    }
}

/// One end of a move: the engine, and who the carrier says it is to the other end (contract 26,
/// section 9.2: the `peer` of `move.prepare` and `move.receive`; each engine takes it as a claim).
pub struct Party<'a> {
    pub machine: &'a dyn Machine,
    pub peer: MovePeer,
}

/// The person's hand on one call of the carrier: "Cancel", at any time.
///
/// A `Control` belongs to one call (`run`, or one `finish`): `cancel` is for good, and every wait of
/// the call that has no end of its own reads it. To go on after a cancel (Finish, Try again, Cancel
/// the move, Force), pass a new `Control` to the next call. The [`Carrier`] is what outlives them.
#[derive(Default)]
pub struct Control {
    cancelled: AtomicBool,
    /// Which call of its caller this is, when the caller numbers them: what a report says, so that
    /// every thread of the call tells it as the call's own, whichever thread that is.
    number: Option<u64>,
}

impl Control {
    /// The hand on the call that the caller numbers `number`.
    pub fn numbered(number: u64) -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            number: Some(number),
        }
    }

    /// The number the caller gave the call, when it did.
    pub fn number(&self) -> Option<u64> {
        self.number
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// What the person chose on the sheet.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Choice {
    /// The pane on the source.
    pub pane_id: String,
    /// The workspace of the target that holds the project.
    pub workspace_id: String,
    /// "Clone it there": the target has no project of the repository, so it clones the origin and
    /// `workspace_id` is empty (contract 26, section 5.6).
    pub clone_project: bool,
    /// "This is the same project", for a workspace over another origin.
    pub confirm_same_repository: bool,
    /// "This copy will be trusted on {machine}".
    pub trust_worktree: bool,
    /// "Stop the turn and move".
    pub stop_turn: bool,
    /// "After the move: continue the work", and not wait.
    pub continue_work: bool,
}

/// What `check` found when nothing refuses: the facts the sheet shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub summary: MoveSummary,
    pub warnings: Vec<MoveWarning>,
    pub target: MoveTargetCheckResult,
}

/// The carrier of one move, for as long as the sheet or the banner of that move is open: what it
/// learned of the engines (when the target last failed to answer) and that the person is
/// releasing the source by force outlive each call, so a call made while another runs sees them.
/// Every call that can wait takes its own [`Control`].
pub struct Carrier<'a> {
    pub(super) source: Party<'a>,
    pub(super) target: Party<'a>,
    pub(super) time: &'a dyn Time,
    /// What the person is told, with the control of the call that tells it.
    pub(super) report: &'a (dyn Fn(&Control, Report) + Sync),
    /// When each engine last failed to answer, on the clock of `time`: the wait before the person
    /// may force a release counts from the target's.
    pub(super) failed_at: Mutex<[Option<u64>; 2]>,
    /// The move whose source the person is releasing by force: a run that is still sending
    /// `move.start` for it stops (section 8.3, "never sends `move.start` for that move").
    pub(super) forcing: Mutex<Option<String>>,
    /// The move whose source this carrier has observed as `committed` (and not yet `released`).
    pub(super) committed: Mutex<Option<String>>,
}

/// One call of the carrier: the carrier, and the person's hand on this call.
pub(super) struct Call<'c, 'a> {
    carrier: &'c Carrier<'a>,
    pub(super) control: &'c Control,
}

impl<'c, 'a> Call<'c, 'a> {
    pub(super) fn new(carrier: &'c Carrier<'a>, control: &'c Control) -> Self {
        Self { carrier, control }
    }

    /// Tells the person something of this call, whichever thread of it that is.
    pub(super) fn tell(&self, report: Report) {
        (self.carrier.report)(self.control, report);
    }
}

impl<'a> std::ops::Deref for Call<'_, 'a> {
    type Target = Carrier<'a>;

    fn deref(&self) -> &Carrier<'a> {
        self.carrier
    }
}

impl<'a> Carrier<'a> {
    pub fn new(
        source: Party<'a>,
        target: Party<'a>,
        time: &'a dyn Time,
        report: &'a (dyn Fn(&Control, Report) + Sync),
    ) -> Self {
        Self {
            source,
            target,
            time,
            report,
            failed_at: Mutex::new([None, None]),
            forcing: Mutex::new(None),
            committed: Mutex::new(None),
        }
    }

    pub(super) fn note_committed(&self, move_id: &str) {
        *self
            .committed
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(move_id.to_owned());
    }

    pub(super) fn clear_committed(&self, move_id: &str) {
        let mut committed = self
            .committed
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if committed.as_deref() == Some(move_id) {
            *committed = None;
        }
    }

    pub(super) fn is_committed(&self, move_id: &str) -> bool {
        self.committed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_deref()
            == Some(move_id)
    }

    pub(super) fn party(&self, end: End) -> &Party<'a> {
        match end {
            End::Source => &self.source,
            End::Target => &self.target,
        }
    }

    pub(super) fn note_failure(&self, end: End) {
        let mut failed = self
            .failed_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        failed[end as usize] = Some(self.time.now_ms());
    }

    /// A failure that the carrier looked for: it starts the wait when none is known and does not
    /// move it when one is, so asking again never makes the wait longer.
    pub(super) fn note_first_failure(&self, end: End) {
        let mut failed = self
            .failed_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        failed[end as usize].get_or_insert_with(|| self.time.now_ms());
    }

    pub(super) fn last_failure(&self, end: End) -> Option<u64> {
        self.failed_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner)[end as usize]
    }

    /// Steps 3 to 8 of section 10.1 for a new move, until it ends or the person cancels `control`.
    pub fn run(&self, control: &Control, choice: &Choice) -> Outcome {
        Call::new(self, control).begin(choice)
    }

    /// What the person chose for a move that is open and that no call of this carrier is driving
    /// (section 10.5), or that one paused: finish it, cancel it (before the commit) or bring it
    /// back (after), or force the source's release because the target cannot be asked. It may be
    /// called while `run` is, on this carrier: a force stops that run's start of the target.
    pub fn finish(
        &self,
        control: &Control,
        move_id: &str,
        choice: &Choice,
        decision: Decision,
    ) -> Outcome {
        Call::new(self, control).settle(move_id, choice, decision)
    }

    /// Step 1 of section 10.1: both engines offer the move, the source can be moved, and the
    /// target can receive it. A refusal ends it; nothing has been changed anywhere.
    pub fn check(&self, pane_id: &str) -> std::result::Result<Checked, Box<Outcome>> {
        for end in [End::Source, End::Target] {
            // One that has not answered yet is asked, and does not answer.
            if offers_session_move(self.party(end).machine) == Some(false) {
                return Err(Box::new(refused(end.side(), MoveRefusal::EngineTooOld)));
            }
        }
        let source: MoveCheckResult = self.ask_once(
            End::Source,
            Request::MoveCheck(MoveCheckParams {
                pane_id: pane_id.to_owned(),
            }),
        )?;
        // A turn that runs is the one refusal the sheet can lift (it stops the turn and moves), so
        // its facts are shown with it: `stopTurn` of `move.prepare` is the person's answer.
        let only_the_turn = !source.refusals.is_empty()
            && source
                .refusals
                .iter()
                .all(|finding| finding.reason == MoveRefusal::TurnRunning);
        let Some(summary) = source.summary.filter(|_| source.movable || only_the_turn) else {
            return Err(Box::new(Outcome::Refused(Refused {
                side: MoveSide::Source,
                findings: source.refusals,
            })));
        };
        let target: MoveTargetCheckResult = self.ask_once(
            End::Target,
            Request::MoveTargetCheck(MoveTargetCheckParams {
                repo_key: summary.repo_key.clone(),
                origin: summary.origin.clone().unwrap_or_default(),
                harness: summary.harness.clone(),
                estimated_bytes: summary.estimated_bytes.clone(),
                // The desktop does not yet ask the target about a branch it would take.
                branch: None,
                head: None,
                move_id: None,
                source_engine_id: None,
            }),
        )?;
        // A target with no project of the repository that can clone it is not the end: the sheet
        // offers "Clone it there" (section 5.6). Any other refusal is.
        if !target.ready && !clonable(&target) {
            return Err(Box::new(Outcome::Refused(Refused {
                side: MoveSide::Target,
                findings: target.refusals,
            })));
        }
        Ok(Checked {
            summary,
            warnings: source.warnings,
            target,
        })
    }

    /// "Push the branch" (section 8.4): the source pushes the pane's branch to its origin with the
    /// person's own credentials, so that the bundle shrinks. It is a call of its own, not a step of
    /// a move; a refusal ends it, and the person asks the check again.
    pub fn push(&self, pane_id: &str) -> std::result::Result<MovePushResult, Box<Outcome>> {
        self.ask_once(
            End::Source,
            Request::MovePush(MovePushParams {
                pane_id: pane_id.to_owned(),
                idempotency_key: self.time.new_id(),
            }),
        )
    }

    /// A question that is asked once: the sheet shows the failure and the person asks again.
    fn ask_once<T: DeserializeOwned>(
        &self,
        end: End,
        request: Request,
    ) -> std::result::Result<T, Box<Outcome>> {
        decode(self.party(end).machine.call(&request)).map_err(|error| {
            Box::new(
                self.refusal_of(end, &error)
                    .unwrap_or_else(|| Outcome::Stopped {
                        cause: Cause::Failed(kind_of(&error)),
                        try_again: true,
                    }),
            )
        })
    }

    /// The refusal an engine's error is, when it is one.
    pub(super) fn refusal_of(&self, end: End, error: &Error) -> Option<Outcome> {
        let Error::Remote(remote) = error else {
            return None;
        };
        let reason = remote.data.move_reason.clone()?;
        Some(refused(
            remote.data.side.clone().unwrap_or(end.side()),
            reason,
        ))
    }
}

/// The target can clone the project and that is the only thing it lacks.
fn clonable(target: &MoveTargetCheckResult) -> bool {
    target.cloneable == Some(true)
        && !target.refusals.is_empty()
        && target
            .refusals
            .iter()
            .all(|finding| finding.reason == MoveRefusal::RepositoryNotFound)
}

pub(super) fn refused(side: MoveSide, reason: MoveRefusal) -> Outcome {
    Outcome::Refused(Refused {
        side,
        findings: vec![MoveFinding {
            reason,
            subject: None,
            size: None,
            limit: None,
        }],
    })
}

pub(super) fn decode<T: DeserializeOwned>(answer: Result<Value>) -> Result<T> {
    Ok(serde_json::from_value(answer?)?)
}

/// What an error says of itself, for a person's log and a vector: the protocol's kind of an
/// engine's refusal, else the class of the failure.
pub(super) fn kind_of(error: &Error) -> String {
    soyeht_platform::log::Failure::failure_kind(error)
}
