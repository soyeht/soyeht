import Foundation
import SoyehtProtocol
import os

/// The carrier of a move (contract 26, section 10.1): the client that holds a connection to two
/// engines and moves one agent session from one to the other. The engines do not know each other;
/// this type reads from one and writes to the other with the methods of the `move` family, and keeps
/// the order that makes it safe: the source stops, the target holds an arrival that is not running,
/// the source commits, and only then does the target start.
///
/// It drives two [`MoveMachine`]s, the engine handles of contract 22, and a [`MoveTime`] that tells
/// the time and waits, so the whole of it runs on scripted engines and a virtual clock. The order
/// and the failures of section 8.3 are `contracts/vectors/move.json`, which the Rust carrier of the
/// Windows and Linux app passes too. Every step is idempotent by `moveId` and its own key, so a step
/// that was answered badly is sent again and [`finish`](MoveCarrier.finish) can take up a move from
/// what the two engines say, whoever started it.
///
/// **Cancelling.** A call is cancelled through its [`MoveControl`], the person's hand on it, and
/// never by cancelling the `Task` that runs it: a cancelled task would cut the waits that undo what
/// the call began (`move.cancel` after a person's cancel) short, and the engines would be left
/// holding the move.
///
/// **Lifecycle.** One carrier serves one move, for as long as the sheet or the banner of that move
/// is open: what it learned of the engines (when the target last failed to answer, which the wait
/// before a forced release counts from) and that the person is forcing the source's release (which
/// stops a run that is still starting the target) belong to it, so they outlive every call. Each
/// call (`run`, and each `finish`: Finish, Try again, Cancel the move, Force) takes its own
/// [`MoveControl`], the person's "Cancel" of that call, which is for good: after a cancel the next
/// call gets a new control on the same carrier. A call may be made while another runs (a force
/// while `run` is sending `move.start`), and the engines hold the move, so nothing is lost with
/// either. A request a later call asks again and wants a new answer to (the question of what the
/// target lacks, the parts) has a key of its run; the steps that move the move have the key of the
/// move, whatever call sends them.
public final class MoveCarrier: Sendable {
  let source: MoveParty
  let target: MoveParty
  let time: any MoveTime
  /// What the person is told, with the control of the call that tells it.
  let report: @Sendable (MoveControl, MoveReport) -> Void

  /// What the carrier learned of the engines, and what the person is doing to the source.
  private struct Learned {
    /// When each engine last failed to answer, on the clock of `time`: the wait before the person
    /// may force a release counts from the target's.
    var failedAt: [UInt64?] = [nil, nil]
    /// The move whose source the person is releasing by force: a run that is still sending
    /// `move.start` for it stops (section 8.3, "never sends `move.start` for that move").
    var forcing: String?
    /// The move whose source this carrier has observed as `committed` (and not yet `released`).
    var committed: String?
  }
  private let learned = OSAllocatedUnfairLock(initialState: Learned())

  public init(
    source: MoveParty, target: MoveParty, time: any MoveTime,
    report: @escaping @Sendable (MoveControl, MoveReport) -> Void
  ) {
    self.source = source
    self.target = target
    self.time = time
    self.report = report
  }

  /// A carrier whose reports do not say which call made them.
  public convenience init(
    source: MoveParty, target: MoveParty, time: any MoveTime,
    report: @escaping @Sendable (MoveReport) -> Void
  ) {
    self.init(source: source, target: target, time: time) { _, told in report(told) }
  }

  func party(_ end: MoveEnd) -> MoveParty { end == .source ? source : target }

  func noteFailure(_ end: MoveEnd) {
    let now = time.nowMs()
    learned.withLock { $0.failedAt[end.rawValue] = now }
  }

  /// A failure that the carrier looked for: it starts the wait when none is known and does not move
  /// it when one is, so asking again never makes the wait longer.
  func noteFirstFailure(_ end: MoveEnd) {
    let now = time.nowMs()
    learned.withLock { if $0.failedAt[end.rawValue] == nil { $0.failedAt[end.rawValue] = now } }
  }

  func lastFailure(_ end: MoveEnd) -> UInt64? { learned.withLock { $0.failedAt[end.rawValue] } }

  func setForcing(_ moveId: String?) { learned.withLock { $0.forcing = moveId } }

  func isForcing(_ moveId: String) -> Bool { learned.withLock { $0.forcing == moveId } }

  func noteCommitted(_ moveId: String) { learned.withLock { $0.committed = moveId } }

  func clearCommitted(_ moveId: String) {
    learned.withLock { if $0.committed == moveId { $0.committed = nil } }
  }

  func isCommitted(_ moveId: String) -> Bool { learned.withLock { $0.committed == moveId } }

  /// Steps 3 to 8 of section 10.1 for a new move, until it ends or the person cancels `control`.
  public func run(_ control: MoveControl, _ choice: MoveChoice) async -> MoveOutcome {
    await MoveCall(carrier: self, control: control).begin(choice)
  }

  /// What the person chose for a move that is open and that no call of this carrier is driving
  /// (section 10.5), or that one paused: finish it, cancel it (before the commit) or bring it back
  /// (after), or force the source's release because the target cannot be asked. It may be called
  /// while `run` is, on this carrier: a force stops that run's start of the target.
  public func finish(
    _ control: MoveControl, moveId: String, choice: MoveChoice, decision: MoveDecision
  ) async -> MoveOutcome {
    await MoveCall(carrier: self, control: control).settle(moveId, choice, decision)
  }

  /// Step 1 of section 10.1: both engines offer the move, the source can be moved, and the target
  /// can receive it. A refusal ends it; nothing has been changed anywhere.
  public func check(paneId: String) async -> MoveCheck {
    for end in [MoveEnd.source, .target] {
      // One that has not answered yet is asked, and does not answer.
      guard let offered = await party(end).machine.capabilities,
        !offered.contains(EngineCapability.session_move.rawValue)
      else { continue }
      return .stopped(moveRefused(end.side, .engine_too_old))
    }
    let source: MoveCheckResult
    let sourceAsked: MoveAsked<MoveCheckResult> = await askOnce(
      .source, .moveCheck, MoveCheckParams(paneId: paneId))
    switch sourceAsked {
    case .answer(let answer): source = answer
    case .stopped(let outcome): return .stopped(outcome)
    }
    // A turn that runs is the one refusal the sheet can lift (it stops the turn and moves), so its
    // facts are shown with it: `stopTurn` of `move.prepare` is the person's answer.
    let onlyTheTurn =
      !source.refusals.isEmpty && source.refusals.allSatisfy { $0.reason == .turn_running }
    guard let summary = source.summary, source.movable || onlyTheTurn else {
      return .stopped(.refused(MoveRefused(side: .source, findings: source.refusals)))
    }
    let params = MoveTargetCheckParams(
      repoKey: summary.repoKey, origin: summary.origin ?? "", harness: summary.harness,
      estimatedBytes: summary.estimatedBytes)
    let target: MoveTargetCheckResult
    let targetAsked: MoveAsked<MoveTargetCheckResult> = await askOnce(
      .target, .moveTargetCheck, params)
    switch targetAsked {
    case .answer(let answer): target = answer
    case .stopped(let outcome): return .stopped(outcome)
    }
    // A target with no project of the repository that can clone it is not the end: the sheet
    // offers "Clone it there" (section 5.6). Any other refusal is.
    guard target.ready || Self.clonable(target) else {
      return .stopped(.refused(MoveRefused(side: .target, findings: target.refusals)))
    }
    return .checked(MoveChecked(summary: summary, warnings: source.warnings, target: target))
  }

  /// "Push the branch" (section 8.4): the source pushes the pane's branch to its origin with the
  /// person's own credentials, so that the bundle shrinks. It is a call of its own, not a step of a
  /// move; a refusal ends it, and the person asks the check again.
  public func push(paneId: String) async -> Result<MovePushResult, MovePushFailure> {
    let asked: MoveAsked<MovePushResult> = await askOnce(
      .source, .movePush, MovePushParams(paneId: paneId, idempotencyKey: time.newId()))
    switch asked {
    case .answer(let pushed): return .success(pushed)
    case .stopped(let outcome): return .failure(MovePushFailure(outcome))
    }
  }

  /// The target can clone the project and that is the only thing it lacks.
  private static func clonable(_ target: MoveTargetCheckResult) -> Bool {
    target.cloneable == true && !target.refusals.isEmpty
      && target.refusals.allSatisfy { $0.reason == .repository_not_found }
  }

  /// A question that is asked once: the sheet shows the failure and the person asks again.
  private func askOnce<T: Decodable, P: Encodable>(
    _ end: MoveEnd, _ method: RequestMethod, _ params: P
  ) async -> MoveAsked<T> {
    do {
      let value = try await party(end).machine.call(method, try JsonValue.encoded(params))
      return .answer(try value.decoded(T.self))
    } catch {
      let failure = moveFailure(of: error)
      return .stopped(
        refusal(of: end, failure) ?? .stopped(cause: .failed(failure.kind), tryAgain: true))
    }
  }

  /// The refusal an engine's error is, when it is one.
  func refusal(of end: MoveEnd, _ failure: MoveMachineFailure) -> MoveOutcome? {
    guard case .remote(let remote) = failure, let reason = remote.data.moveReason else {
      return nil
    }
    return moveRefused(remote.data.side ?? end.side, reason)
  }
}

/// What a question asked once got: the answer, or how it ended.
private enum MoveAsked<T: Sendable>: Sendable {
  case answer(T)
  case stopped(MoveOutcome)
}

/// Why a call of its own (`push`) did not work: the outcome the sheet shows.
public struct MovePushFailure: Error, Sendable {
  public let outcome: MoveOutcome

  init(_ outcome: MoveOutcome) { self.outcome = outcome }
}

/// What `MoveCarrier.check` found.
public enum MoveCheck: Sendable {
  /// Nothing refuses: the facts the sheet shows.
  case checked(MoveChecked)
  /// An engine refused, or did not answer.
  case stopped(MoveOutcome)
}

func moveRefused(_ side: MoveSide, _ reason: MoveRefusal) -> MoveOutcome {
  .refused(MoveRefused(side: side, findings: [MoveFinding(reason: reason)]))
}

/// What an error says of itself: a failure of the call, as the carrier tells them apart.
func moveFailure(of error: any Error) -> MoveMachineFailure {
  if let failure = error as? MoveMachineFailure { return failure }
  if error is DecodingError || error is EncodingError { return .malformed("the answer") }
  return .malformed(String(describing: type(of: error)))
}
