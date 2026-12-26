//! What a run of the carrier ends in, and what it tells the person while it runs.

use super::carrier::End;
use soyeht_protocol::{MoveContinuation, MoveFinding, MovePhase, MoveSide, MoveWarning};

/// The pane the target made and what it says about itself (the words of section 10.2).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Arrival {
    pub pane_id: Option<String>,
    pub workspace_id: Option<String>,
    pub branch: Option<String>,
    pub warnings: Vec<MoveWarning>,
    /// `native` or `package`, as the target said when the agent started.
    pub continuation: Option<MoveContinuation>,
    /// Why the move is `package` when the harness could not resume its own session.
    pub reason: Option<String>,
}

/// Why a move stopped with the session still on the source.
#[derive(Debug, Clone, PartialEq)]
pub enum Cause {
    /// The source released itself with a reason that is not a refusal of the contract.
    Released(String),
    /// The folder changed between the capture and the commit; the person may try again.
    ChangedSinceCapture,
    /// An artifact still failed its hash after it was sent again.
    ArtifactHash,
    /// An engine failed a step with an error the move does not wait out.
    Failed(String),
    /// The source was not `committed` when the carrier was about to start the target.
    NotCommitted,
    /// The person cancelled.
    Cancelled,
    /// The source was released by force; a target that had started is still running there.
    Forced,
}

/// A refusal found before anything moved, or by a step: the findings the sheet shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Refused {
    pub side: MoveSide,
    pub findings: Vec<MoveFinding>,
}

/// A move that waits for the person.
#[derive(Debug, Clone, PartialEq)]
pub enum Pause {
    /// A part failed more often than `partRetries` allows. Both engines hold what they had:
    /// "Try again" is [`Carrier::finish`](super::Carrier::finish), "Cancel" is
    /// [`Carrier::cancel_move`](super::Carrier::cancel_move).
    Copying,
    /// The source committed and the target refused or lost the start. Nothing runs until the
    /// person chooses to bring the session back or to finish.
    Nowhere,
    /// The details of the move are gone (the manifest was not seen) and it cannot be finished; it
    /// can only be cancelled.
    CannotFinish,
    /// A forced release was asked for before `forceReleaseAfterMs` passed, or the source's lease
    /// still runs.
    TooSoon,
    /// An engine did not answer the cancel: the move is not undone there yet.
    Cancelling,
    /// The source did not answer the person's cancel: the session is not released there yet.
    /// `committed` says whether the move had already committed (offers release rather than cancel).
    CancellingHere { committed: bool },
    /// The source is still committing, so it did not take the cancel. After the target's own cancel
    /// the carrier waited for the commit first; a plain cancel the source answers `pane_busy` does
    /// not wait, and with no computer at the other end nothing is sent to a source that says
    /// `committing`. "Cancel the move" asks the source again.
    Committing,
}

/// How a run, a resume or a cancel ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The agent runs on the target, and the source is the record.
    Moved(Box<Arrival>),
    /// An engine refused, by a reason of the contract, before the session left: nothing changed.
    Refused(Refused),
    /// The session is where it was. `try_again` says that a new move may be offered.
    Stopped { cause: Cause, try_again: bool },
    /// The person decides what happens next.
    Paused(Pause),
}

/// What the carrier tells the person while it runs: the sheet draws it (section 10.2).
#[derive(Debug, Clone, PartialEq)]
pub enum Report {
    /// The id of the move a run began, which the person's "Try again" and "Cancel the move" name.
    Move(String),
    /// The phase of the move, in the words of `moveProgress<Phase>`.
    Phase(MovePhase),
    /// Bytes of parts sent of the bytes to send.
    Sent { done: u64, total: u64 },
    /// An engine does not answer; the carrier keeps asking.
    Unreachable(End),
    /// The engine answers again.
    Reached(End),
    /// An engine is finishing something the carrier waits for (a source that is still committing
    /// holds a cancel until the commit ends); the carrier keeps asking.
    Waiting(End),
}
