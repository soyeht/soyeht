import Foundation
import SoyehtProtocol

/// Where a move is, in the carrier's own order.
enum MoveStep: Sendable, Equatable {
  case prepare, waitPrepared, receive, copy, materialize, waitMaterialized, commit, start,
    waitStarted
}

enum MoveNext: Sendable {
  case go(MoveStep)
  case end(MoveOutcome)
}

/// How far a failed step got, which decides what is undone.
enum MoveUndo: Sendable, Equatable {
  /// Only the source holds the move (the target refused, or has nothing).
  case source
  /// Only the target holds it (the source is released already).
  case target
  /// Both hold it: the target is cancelled first, then the source.
  case both
}

/// What a `move.cancel` says besides the move.
enum MoveCancelKind: Sendable, Equatable {
  case plain
  /// The source is released after the target's own answer `cancelled` (section 8.3).
  case targetCancelled
  /// The source is released by force, whatever the target says.
  case force
}

/// What the carrier holds of one move while it drives it.
struct MoveRun: Sendable {
  var moveId: String
  /// Names this run of the move: what a run asks again, and an answer from an earlier run would be
  /// wrong for (`move.receive`, the parts), has a key that holds it.
  var nonce: String
  var choice: MoveChoice
  /// Whether the person's target and trust choices are known (from the sheet, or remembered when a
  /// paused sheet closed). A banner finish after a restart has neither.
  var choiceKnown: Bool
  var manifest: MoveManifest?
  var missing: [MoveMissing] = []
  var commitSeq: String?
  var arrival = MoveArrival()
  /// Whether this run has already retried `move.start` after the target returned from `starting`
  /// to `arrived`.
  var startRetried = false

  init(moveId: String, nonce: String, choice: MoveChoice) {
    self.moveId = moveId
    self.nonce = nonce
    self.choice = choice
    self.choiceKnown = !choice.workspaceId.isEmpty || choice.cloneProject
  }

  /// The key of a step that moves the move: the same move and the same step are the same request,
  /// in whatever run (contract 26, section 3, rule 5).
  func key(_ step: String) -> String { "\(moveId).\(step)" }

  /// The key of a request that a later run asks again and wants a new answer to: the engine
  /// answers a repeated key with its first answer (contract 08, R09).
  func runKey(_ step: String) -> String { "\(moveId).\(step).\(nonce)" }

  /// What `move.receive` is asked: the project the person chose, or the order to clone it.
  func receiveParams(_ manifest: MoveManifest, from peer: MovePeer, key: String)
    -> MoveReceiveParams
  {
    MoveReceiveParams(
      moveId: moveId, manifest: manifest, peer: peer,
      workspaceId: choice.cloneProject ? nil : choice.workspaceId,
      clone: choice.cloneProject ? true : nil,
      confirmSameRepository: choice.confirmSameRepository ? true : nil,
      idempotencyKey: runKey(key))
  }
}

/// What a commit ended in, as the source says it.
private enum MoveCommitted: Sendable {
  case committed(String?)
  case stopped(MoveOutcome)
  case released(MoveSeen)
}

/// When a source returned to `prepared` because a commit failed or the folder changed, the move is
/// over and the person may try again with a new move.
func moveCommitStopped(_ reason: String?) -> MoveOutcome? {
  switch reason {
  case MoveRefusal.changed_since_prepare.rawValue:
    return .stopped(cause: .changedSinceCapture, tryAgain: true)
  case "commit_failed":
    return .stopped(cause: .failed("commit_failed"), tryAgain: true)
  default: return nil
  }
}

extension MoveCall {
  /// Steps 3 to 8 of section 10.1 for a new move.
  func begin(_ choice: MoveChoice) async -> MoveOutcome {
    let run = MoveRun(moveId: time.newId(), nonce: time.newId(), choice: choice)
    report(.move(run.moveId))
    return await advance(run, .prepare)
  }

  func advance(_ start: MoveRun, _ first: MoveStep) async -> MoveOutcome {
    var run = start
    var step = first
    while true {
      let next: MoveNext
      switch step {
      case .prepare: next = await prepare(&run)
      case .waitPrepared: next = await waitPrepared(&run)
      case .receive: next = await receive(&run)
      case .copy: next = await copy(&run)
      case .materialize: next = await materialize(&run)
      case .waitMaterialized:
        report(.phase(.unpacking))
        next = await waitMaterialized(&run)
      case .commit: next = await commit(&run)
      case .start: next = await self.start(&run)
      case .waitStarted: next = await waitForStart(&run)
      }
      switch next {
      case .go(let following): step = following
      case .end(let outcome): return outcome
      }
    }
  }

  private func prepare(_ run: inout MoveRun) async -> MoveNext {
    if run.choice.stopTurn { report(.phase(.stopping)) }
    let params = MovePrepareParams(
      paneId: run.choice.paneId, moveId: run.moveId, peer: target.peer,
      stopTurn: run.choice.stopTurn ? true : nil, idempotencyKey: run.key("prepare"))
    let asked: Result<MovePrepareResult, MoveHalt> = await ask(
      .source, .movePrepare, params, .patient)
    if case .failure(let halt) = asked { return await prepareFailed(run, halt) }
    return await waitPrepared(&run)
  }

  func waitPrepared(_ run: inout MoveRun) async -> MoveNext {
    report(.phase(.packing))
    let moveId = run.moveId
    let seen = await waitFor(.source, moveId) { (seen: MoveSeen) -> MoveSeen? in
      switch seen.state {
      case .prepared, .committing, .committed, .released: seen
      default: nil
      }
    }
    switch seen {
    case .success(let seen):
      switch seen.state {
      case .prepared:
        run.manifest = seen.manifest ?? run.manifest
        return .go(.receive)
      case .committing: return .go(.commit)
      case .committed:
        carrier.noteCommitted(run.moveId)
        return .end(await settle(run.moveId, run.choice, .finish))
      default: return .end(moveOutcomeOfRelease(.source, seen))
      }
    case .failure(let halt): return await prepareFailed(run, halt)
    }
  }

  /// The source did not get to `prepared`. An engine's refusal means it holds no fence. Any other
  /// end (the person's cancel, an error that says nothing of what the source did) may have come
  /// after the fence, so the source is asked to release it (an engine that holds nothing of the
  /// move has nothing to release).
  private func prepareFailed(_ run: MoveRun, _ halt: MoveHalt) async -> MoveNext {
    switch halt {
    case .person: return await release(run, .source, moveCancelled())
    case .failed(let failure) where carrier.refusal(of: .source, failure) != nil:
      return .end(endedBy(.source, halt, .cancelled))
    default:
      return await release(run, .source, endedBy(.source, halt, .cancelled))
    }
  }

  private func receive(_ run: inout MoveRun) async -> MoveNext {
    guard run.choiceKnown else { return .end(.paused(.cannotFinish)) }
    if run.manifest == nil { run.manifest = source.machine.preparedManifest(moveId: run.moveId) }
    guard let manifest = run.manifest else { return .end(.paused(.cannotFinish)) }
    let params = run.receiveParams(manifest, from: source.peer, key: "receive")
    let asked: Result<MoveReceiveResult, MoveHalt> = await ask(
      .target, .moveReceive, params, .patient)
    switch asked {
    case .success(let received):
      run.missing = received.missing
      return .go(.copy)
    case .failure(let halt): return await undoOrFollowTarget(&run, halt)
    }
  }

  private func materialize(_ run: inout MoveRun) async -> MoveNext {
    // Without the person's choice, materialize would either trust a folder without them or cancel
    // a clone (sections 5.6 and 7.1).
    guard run.choiceKnown else { return .end(.paused(.cannotFinish)) }
    report(.phase(.unpacking))
    let params = MoveMaterializeParams(
      moveId: run.moveId, trustWorktree: run.choice.trustWorktree ? true : nil,
      idempotencyKey: run.key("materialize"))
    let asked: Result<MoveStateResult, MoveHalt> = await ask(
      .target, .moveMaterialize, params, .patient)
    if case .failure(let halt) = asked { return await undo(run, .target, halt) }
    return await waitMaterialized(&run)
  }

  func waitMaterialized(_ run: inout MoveRun) async -> MoveNext {
    let seen = await waitFor(.target, run.moveId) { (seen: MoveSeen) -> MoveSeen? in
      switch seen.state {
      case .arrived, .starting, .started, .cancelled: seen
      default: nil
      }
    }
    switch seen {
    case .success(let seen): return await afterMaterialize(&run, seen)
    case .failure(let halt): return await undo(run, .target, halt)
    }
  }

  func afterMaterialize(_ run: inout MoveRun, _ seen: MoveSeen) async -> MoveNext {
    switch seen.state {
    case .arrived:
      run.arrival = moveArrivalOf(seen)
      return .go(.commit)
    case .starting:
      run.arrival = moveArrivalOf(seen)
      return .go(.waitStarted)
    case .started: return .end(.moved(moveStartedArrival(run.arrival, seen)))
    // The target cancelled itself: only the source still holds the move.
    default: return await release(run, .source, moveOutcomeOfRelease(.target, seen))
    }
  }

  private func commit(_ run: inout MoveRun) async -> MoveNext {
    let params = MoveCommitParams(moveId: run.moveId, idempotencyKey: run.key("commit"))
    let asked: Result<MoveStateResult, MoveHalt> = await ask(
      .source, .moveCommit, params, .patient)
    var committed: Result<MoveCommitted, MoveHalt>
    switch asked {
    case .failure(let halt): committed = .failure(halt)
    case .success:
      committed = await waitFor(.source, run.moveId) { (seen: MoveSeen) -> MoveCommitted? in
        switch seen.state {
        case .committed: .committed(seen.commitSeq)
        case .prepared: moveCommitStopped(seen.reason).map(MoveCommitted.stopped)
        case .released: .released(seen)
        default: nil
        }
      }
    }
    switch committed {
    case .success(.committed(let seq)):
      carrier.noteCommitted(run.moveId)
      run.commitSeq = seq
      return .go(.start)
    case .success(.stopped(let outcome)):
      return await release(run, .both, outcome)
    case .success(.released(let seen)):
      return await release(run, .both, moveOutcomeOfRelease(.source, seen))
    // The commit may have happened without the carrier hearing: the target is cancelled first, and
    // its own answer is what lets the source be released (section 8.3).
    case .failure(.person): return await bringBack(run, moveCancelled(), committed: false)
    // The source refused the commit: it did not commit, and nothing is brought back.
    case .failure(.failed(let failure)) where carrier.refusal(of: .source, failure) != nil:
      return await undo(run, .source, .failed(failure))
    // Any other failure says nothing of whether the source committed.
    case .failure(let halt):
      return await bringBack(run, endedBy(.source, halt, .cancelled), committed: false)
    }
  }

  /// The person's "Bring it back", and the cancel of a commit that was not heard: the target is
  /// asked to cancel, and the source is released only after the target's own answer. `outcome` is
  /// how the move ends when both are done.
  func bringBack(_ run: MoveRun, _ outcome: MoveOutcome, committed: Bool) async -> MoveNext {
    let tries = MovePersist.times(UInt64(ClientPolicy.movePartRetries))
    let (method, params) = moveCancelRequest(run.moveId, .target, .plain)
    // A target that is still busy with the move (it answers `pane_busy` to a cancel) is waited for
    // like a source that is still committing.
    let answer: Result<MoveStateResult, MoveHalt> = await askThroughBusy(
      .target, method, params, tries)
    switch answer {
    case .success(let result):
      switch result.state {
      case .cancelled: break
      case .started: return .end(await arrivedStarted(run))
      default: return .end(.paused(.nowhere))
      }
    // The target holds nothing of the move (its data was removed): only a forced release is
    // left, and the person chooses it.
    case .failure(.failed(let failure)) where failure.isNotFound || failure.isLost:
      return .end(.paused(.nowhere))
    // Still busy after the wait: the target has not undone the move yet.
    case .failure(.failed(let failure)) where failure.isBusy: return .end(.paused(.cancelling))
    // After commit the source is a record, so an unexpected target error never says "nothing was
    // lost"; the person decides from the post-commit recovery options.
    case .failure: return .end(.paused(.nowhere))
    }
    let (releaseMethod, releaseParams) = moveCancelRequest(run.moveId, .source, .targetCancelled)
    // A source that is still `committing` waits for the commit before it takes the cancel
    // (section 8.1): it answers `pane_busy` until then.
    let released: Result<MoveStateResult, MoveHalt> = await askThroughBusy(
      .source, releaseMethod, releaseParams, tries)
    switch released {
    case .success:
      carrier.clearCommitted(run.moveId)
      return .end(outcome)
    case .failure(let halt): return .end(unreleased(halt, committed: committed))
    }
  }

  /// What the target says of a move it started, as an outcome.
  func arrivedStarted(_ run: MoveRun) async -> MoveOutcome {
    let looked = await status(
      .target, run.moveId, .times(UInt64(ClientPolicy.movePartRetries)))
    if case .success(.some(let info)) = looked {
      return .moved(moveStartedArrival(run.arrival, MoveSeen(info)))
    }
    return .moved(run.arrival)
  }

  /// Cancels what a failed step left, the target first, and ends with `outcome`. When the source
  /// is cancelled too (`undo == .both`), a target that does not answer or is busy (e.g. cloning)
  /// is given up on so the source is still released: the source never committed, so the target can
  /// never start the session, and the target's own cleanup drops what it holds. A source that does
  /// not answer its own cancel still holds the move (`unreleased`).
  func release(_ run: MoveRun, _ undo: MoveUndo, _ outcome: MoveOutcome) async -> MoveNext {
    let tries = MovePersist.times(UInt64(ClientPolicy.movePartRetries))
    if undo != .source {
      switch await cancel(.target, run, tries) {
      case .success(.started): return .end(await arrivedStarted(run))
      case .success: break
      // ignored: the target did not answer or is busy; the source is released alone.
      case .failure(.failed(let failure))
      where undo == .both && (failure.isLost || failure.isBusy):
        break
      case .failure(let halt):
        // When the source is still held, never say "nothing was lost" / "try again": a new move
        // would be refused until this one is cancelled.
        return .end(undo == .both ? .paused(.cancelling) : endedBy(.target, halt, .cancelled))
      }
    }
    if undo == .target { return .end(outcome) }
    switch await cancel(.source, run, tries) {
    case .success: return .end(outcome)
    case .failure(let halt): return .end(unreleased(halt, committed: false))
    }
  }

  /// How a cancel ends that the source did not take. The source still holds the move, so this never
  /// says "nothing was lost" / "try again": a busy source is still committing, and any other
  /// failure pauses so the person can cancel (or force, if committed) again.
  func unreleased(_ halt: MoveHalt, committed: Bool) -> MoveOutcome {
    switch halt {
    case .failed(let failure) where failure.isBusy: .paused(.committing)
    default: .paused(.cancellingHere(committed: committed))
    }
  }

  func cancel(_ end: MoveEnd, _ run: MoveRun, _ persist: MovePersist) async -> Result<
    MoveState?, MoveHalt
  > {
    let (method, params) = moveCancelRequest(run.moveId, end, .plain)
    let answer: Result<MoveStateResult, MoveHalt> = await ask(end, method, params, persist)
    switch answer {
    case .success(let result): return .success(result.state)
    // An engine that holds nothing of the move has nothing to cancel.
    case .failure(.failed(let failure)) where failure.isNotFound: return .success(nil)
    case .failure(let halt): return .failure(halt)
    }
  }

  /// A step failed with `halt` at `end`: undo what the move holds and say how it ended.
  func undo(_ run: MoveRun, _ end: MoveEnd, _ halt: MoveHalt) async -> MoveNext {
    var undo = MoveUndo.both
    // A target that refused holds no move: only the source is released.
    if case .failed(let failure) = halt, end == .target,
      carrier.refusal(of: end, failure) != nil
    {
      undo = .source
    }
    return await release(run, undo, endedBy(end, halt, .cancelled))
  }

  /// What a halt means as an outcome: the refusal an engine gave, the person's cancel as `person`,
  /// or the failure.
  func endedBy(_ end: MoveEnd, _ halt: MoveHalt, _ person: MoveCause) -> MoveOutcome {
    switch halt {
    case .person: return .stopped(cause: person, tryAgain: false)
    case .failed(let failure):
      return carrier.refusal(of: end, failure)
        ?? .stopped(cause: .failed(failure.kind), tryAgain: true)
    }
  }
}

/// A `move.cancel` for `end`. The key says which end and which kind, so a plain cancel and one that
/// says the target cancelled are not taken for the same request.
func moveCancelRequest(_ moveId: String, _ end: MoveEnd, _ kind: MoveCancelKind) -> (
  RequestMethod, MoveCancelParams
) {
  let step: String
  switch (end, kind) {
  case (_, .force): step = "force"
  case (.source, .targetCancelled): step = "cancel.source.after-target"
  case (.source, .plain): step = "cancel.source"
  case (.target, _): step = "cancel"
  }
  return (
    .moveCancel,
    MoveCancelParams(
      moveId: moveId, targetCancelled: kind == .targetCancelled ? true : nil,
      force: kind == .force ? true : nil, idempotencyKey: "\(moveId).\(step)")
  )
}

/// The person cancelled, and the session is where it was.
func moveCancelled() -> MoveOutcome { .stopped(cause: .cancelled, tryAgain: false) }

/// What a `released` or `cancelled` end says about why: a refusal of the contract, or words.
func moveOutcomeOfRelease(_ end: MoveEnd, _ seen: MoveSeen) -> MoveOutcome {
  if let reason = seen.refusal {
    if reason == .changed_since_prepare {
      return .stopped(cause: .changedSinceCapture, tryAgain: true)
    }
    return moveRefused(end.side, reason)
  }
  return .stopped(cause: .released(seen.reason ?? ""), tryAgain: false)
}

func moveArrivalOf(_ seen: MoveSeen) -> MoveArrival {
  var arrival = MoveArrival()
  arrival.paneId = seen.paneId
  arrival.workspaceId = seen.workspaceId
  arrival.branch = seen.branch
  arrival.warnings = seen.warnings
  arrival.continuation = seen.continuation
  return arrival
}

/// The arrival with what the target said when the agent started.
func moveStartedArrival(_ arrival: MoveArrival, _ started: MoveSeen) -> MoveArrival {
  var result = MoveArrival()
  result.paneId = started.paneId ?? arrival.paneId
  result.workspaceId = started.workspaceId ?? arrival.workspaceId
  result.branch = started.branch ?? arrival.branch
  result.warnings = arrival.warnings + started.warnings
  result.continuation = started.continuation
  result.reason = started.reason
  return result
}
