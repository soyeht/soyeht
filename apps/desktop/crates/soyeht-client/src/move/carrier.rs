//! The carrier: who it talks to, what the person chose, and the calls that do not move anything.

use super::{
    machine::{Machine, Time},
    outcome::{Cause, Outcome, Refused, Report},
};
use crate::{Error, Result, snapshot::offers};
use serde::de::DeserializeOwned;
use serde_json::Value;
use soyeht_protocol::{
    EngineCapability, MoveCheckParams, MoveCheckResult, MoveFinding, MovePeer, MoveRefusal,
    MoveSide, MoveSummary, MoveTargetCheckParams, MoveTargetCheckResult, MoveWarning, Request,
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

/// The person's hand on a call of the carrier: "Cancel", at any time.
///
/// One `Control` and one [`Carrier`] belong to one call (`run`, or one `finish`): `cancel` is for
/// good, and every wait of the carrier that has no end of its own reads it. To go on after a cancel
/// (Finish, Try again, Cancel the move, Force), build a new `Control` and a new `Carrier`; the
/// engines hold the move, so nothing is lost with the old ones.
#[derive(Default)]
pub struct Control {
    cancelled: AtomicBool,
}

impl Control {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// What the person chose on the sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// The pane on the source.
    pub pane_id: String,
    /// The workspace of the target that holds the project.
    pub workspace_id: String,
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

pub struct Carrier<'a> {
    pub(super) source: Party<'a>,
    pub(super) target: Party<'a>,
    pub(super) time: &'a dyn Time,
    pub(super) control: &'a Control,
    pub(super) report: &'a (dyn Fn(Report) + Sync),
    /// When each engine last failed to answer, on the clock of `time`: the wait before the person
    /// may force a release counts from the target's.
    pub(super) failed_at: Mutex<[Option<u64>; 2]>,
    /// The move whose source the person is releasing by force: a run that is still sending
    /// `move.start` for it stops (section 8.3, "never sends `move.start` for that move").
    pub(super) forcing: Mutex<Option<String>>,
}

impl<'a> Carrier<'a> {
    pub fn new(
        source: Party<'a>,
        target: Party<'a>,
        time: &'a dyn Time,
        control: &'a Control,
        report: &'a (dyn Fn(Report) + Sync),
    ) -> Self {
        Self {
            source,
            target,
            time,
            control,
            report,
            failed_at: Mutex::new([None, None]),
            forcing: Mutex::new(None),
        }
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

    /// Step 1 of section 10.1: both engines offer the move, the source can be moved, and the
    /// target can receive it. A refusal ends it; nothing has been changed anywhere.
    pub fn check(&self, pane_id: &str) -> std::result::Result<Checked, Box<Outcome>> {
        for end in [End::Source, End::Target] {
            let capabilities = self.party(end).machine.capabilities();
            if !offers(&capabilities, EngineCapability::SessionMove) {
                return Err(Box::new(refused(end.side(), MoveRefusal::EngineTooOld)));
            }
        }
        let source: MoveCheckResult = self.ask_once(
            End::Source,
            Request::MoveCheck(MoveCheckParams {
                pane_id: pane_id.to_owned(),
            }),
        )?;
        let Some(summary) = source.summary.filter(|_| source.movable) else {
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
            }),
        )?;
        if !target.ready {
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
