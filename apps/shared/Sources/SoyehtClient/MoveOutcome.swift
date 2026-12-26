import Foundation
import SoyehtProtocol

/// The pane the target made and what it says about itself (the words of section 10.2).
public struct MoveArrival: Sendable {
  public var paneId: String?
  public var workspaceId: String?
  public var branch: String?
  public var warnings: [MoveWarning] = []
  /// `native` or `package`, as the target said when the agent started.
  public var continuation: MoveContinuation?
  /// Why the move is `package` when the harness could not resume its own session.
  public var reason: String?

  public init() {}
}

/// Why a move stopped with the session still on the source.
public enum MoveCause: Sendable, Equatable {
  /// The source released itself with a reason that is not a refusal of the contract.
  case released(String)
  /// The folder changed between the capture and the commit; the person may try again.
  case changedSinceCapture
  /// An artifact still failed its hash after it was sent again.
  case artifactHash
  /// An engine failed a step with an error the move does not wait out.
  case failed(String)
  /// The source was not `committed` when the carrier was about to start the target.
  case notCommitted
  /// The person cancelled.
  case cancelled
  /// The source was released by force; a target that had started is still running there.
  case forced
}

/// A refusal found before anything moved, or by a step: the findings the sheet shows.
public struct MoveRefused: Sendable {
  public var side: MoveSide
  public var findings: [MoveFinding]
}

/// A move that waits for the person.
public enum MovePause: Sendable, Equatable {
  /// A part failed more often than `partRetries` allows. Both engines hold what they had: "Try
  /// again" is `MoveCarrier.finish`, "Cancel" is the same call with `.cancel`.
  case copying
  /// The source committed and the target refused or lost the start. Nothing runs until the person
  /// chooses to bring the session back or to finish.
  case nowhere
  /// The details of the move are gone (the manifest was not seen) and it cannot be finished; it
  /// can only be cancelled.
  case cannotFinish
  /// A forced release was asked for before `forceReleaseAfterMs` passed, or the source's lease
  /// still runs.
  case tooSoon
  /// An engine did not answer the cancel: the move is not undone there yet.
  case cancelling
  /// The source did not answer the cancel: the move is not undone there yet. `committed` says
  /// whether the move had already committed (offers release rather than cancel).
  case cancellingHere(committed: Bool)
  /// The cancel of a source that was still committing waited as long as `commitWaitMs` and the
  /// commit did not end. The target is cancelled; "Cancel the move" asks the source again.
  case committing
}

/// How a run, a resume or a cancel ended.
public enum MoveOutcome: Sendable {
  /// The agent runs on the target, and the source is the record.
  case moved(MoveArrival)
  /// An engine refused, by a reason of the contract, before the session left: nothing changed.
  case refused(MoveRefused)
  /// The session is where it was. `tryAgain` says that a new move may be offered.
  case stopped(cause: MoveCause, tryAgain: Bool)
  /// The person decides what happens next.
  case paused(MovePause)
}

/// What the carrier tells the person while it runs: the sheet draws it (section 10.2).
public enum MoveReport: Sendable, Equatable {
  /// The move a run began, named before anything is asked of an engine: what "Try again" and
  /// "Finish" name when the run is paused.
  case move(String)
  /// The phase of the move, in the words of `moveProgress<Phase>`.
  case phase(MovePhase)
  /// Bytes of parts sent of the bytes to send.
  case sent(done: UInt64, total: UInt64)
  /// An engine does not answer; the carrier keeps asking.
  case unreachable(MoveEnd)
  /// The engine answers again.
  case reached(MoveEnd)
  /// An engine is finishing something the carrier waits for (a source that is still committing
  /// holds a cancel until the commit ends); the carrier keeps asking.
  case waiting(MoveEnd)
}

/// What the person chooses for a move that is open.
public enum MoveDecision: Sendable, Equatable {
  /// "Finish" and "Try again": go on from where the engines say the move is.
  case finish
  /// "Cancel the move" before the commit, and "Bring it back" after it.
  case cancel
  /// Release the source by force, because the target cannot be asked.
  case force
  /// `cancel` when the window has no computer to ask at the other end: the source alone.
  case cancelAlone
  /// `force` when the window has no computer to ask: the target is not tried and the carrier waits for
  /// nothing, so the source's lease is the only guard.
  case forceAlone

  /// The same choice for a move whose other end the window has no way to.
  var alone: MoveDecision {
    switch self {
    case .cancel: .cancelAlone
    case .force: .forceAlone
    default: self
    }
  }
}

/// What the person chose on the sheet.
public struct MoveChoice: Sendable, Equatable {
  /// The pane on the source.
  public var paneId = ""
  /// The workspace of the target that holds the project.
  public var workspaceId = ""
  /// "Clone it there": the target has no project of the repository, so it clones the origin and
  /// `workspaceId` is empty (contract 26, section 5.6).
  public var cloneProject = false
  /// "This is the same project", for a workspace over another origin.
  public var confirmSameRepository = false
  /// "This copy will be trusted on {machine}".
  public var trustWorktree = false
  /// "Stop the turn and move".
  public var stopTurn = false
  /// "After the move: continue the work", and not wait.
  public var continueWork = false

  public init() {}
}

/// What `check` found when nothing refuses: the facts the sheet shows. A running turn is the one
/// refusal the sheet can lift (it stops the turn and moves), so the facts come with it:
/// `stopTurn` of `move.prepare` is the person's answer.
public struct MoveChecked: Sendable {
  public var summary: MoveSummary
  public var warnings: [MoveWarning]
  public var target: MoveTargetCheckResult
}

/// What a source says of itself that its facts do not: the refusal of the contract a failure is.
func moveRefusal(of text: String?) -> MoveRefusal? {
  guard let text else { return nil }
  // A reason this build has never heard of is `.unknown`, shown with the general words.
  return MoveRefusal(rawValue: text)
}

/// What the carrier learns of one end of a move at a moment, whether an event told it or
/// `move.status` did.
struct MoveSeen: Sendable {
  var state: MoveState?
  var reason: String?
  var manifest: MoveManifest?
  var warnings: [MoveWarning] = []
  var continuation: MoveContinuation?
  var commitSeq: String?
  var paneId: String?
  var workspaceId: String?
  var branch: String?
  /// True when read from `move.status` (the engine's current state), false from a pushed event.
  var fromStatus: Bool

  init(_ update: MoveUpdatedEvent) {
    state = update.state
    reason = update.reason
    manifest = update.manifest
    warnings = update.warnings ?? []
    continuation = update.continuation
    commitSeq = update.commitSeq
    paneId = update.paneId
    workspaceId = update.workspaceId
    branch = update.branch
    fromStatus = false
  }

  init(_ info: MoveInfo) {
    state = info.state
    reason = info.reason
    manifest = info.manifest
    continuation = info.continuation
    commitSeq = info.commitSeq
    paneId = info.paneId
    workspaceId = info.workspaceId
    branch = info.branch
    fromStatus = true
  }

  /// The reason an engine gave for a release or a return to `prepared`, when it is one of the
  /// refusals of the contract.
  var refusal: MoveRefusal? { moveRefusal(of: reason) }
}
