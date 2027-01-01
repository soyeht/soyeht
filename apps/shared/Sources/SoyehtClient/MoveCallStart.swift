import Foundation
import SoyehtProtocol

/// What starting the target ended in.
private enum MoveStarted: Sendable {
  case done(MoveSeen)
  /// The target went back from `starting` to `arrived`, so the ordinary start step runs again.
  case arrived
  case person
  /// The person is releasing the source by force: the target is not started.
  case forced
  case nowhere
}

/// What a move that two engines hold in these states needs next (section 8.3).
enum MoveResume: Sendable, Equatable {
  case go(MoveStep)
  /// The target runs the agent: the move is done.
  case started
  /// The move is over on one side and the other still holds it.
  case release(MoveUndo)
  /// The source committed and the target cannot start: the person decides.
  case nowhere
  /// Neither engine holds an open move.
  case nothing
}

func moveResumeAt(source: MoveState?, target: MoveState?) -> MoveResume {
  switch (source, target) {
  case (_, .started): return .started
  case (.committed, .arrived): return .go(.start)
  case (.committed, .starting): return .go(.waitStarted)
  case (.committed, _): return .nowhere
  case (.committing, _): return .go(.commit)
  case (.preparing, nil): return .go(.waitPrepared)
  case (.prepared, nil), (.prepared, .receiving): return .go(.receive)
  case (.prepared, .received): return .go(.materialize)
  case (.prepared, .materializing): return .go(.waitMaterialized)
  case (.prepared, .arrived): return .go(.commit)
  case (.prepared, .starting): return .nowhere
  case (.prepared, .cancelled), (.preparing, .cancelled): return .release(.source)
  case (.released, .cancelled), (nil, .cancelled), (nil, nil): return .nothing
  case (.released, .some), (nil, .some): return .release(.target)
  default: return .nothing
  }
}

private func forced() -> MoveOutcome { .stopped(cause: .forced, tryAgain: false) }

private func isFinal(_ state: MoveState) -> Bool {
  state == .released || state == .started || state == .cancelled
}

extension MoveCall {
  /// Step 7: the target starts, with the source's `commitSeq`. Before it, the carrier reads the
  /// source again and does not start the target unless the source is `committed`.
  func start(_ run: inout MoveRun) async -> MoveNext {
    if carrier.isForcing(run.moveId) { return .end(forced()) }
    let looked: Result<MoveInfo?, MoveHalt> = await status(.source, run.moveId, .patient)
    let info: MoveInfo?
    switch looked {
    case .success(let found): info = found
    case .failure(.person): return await bringBack(run, moveCancelled(), committed: true)
    // The source already committed, so an unexpected status error never says "nothing was lost".
    case .failure: return .end(.paused(.nowhere))
    }
    // The source did not commit (or someone released it): the target never starts.
    guard let committed = info, committed.state == .committed else {
      return await releaseTarget(run, .stopped(cause: .notCommitted, tryAgain: false))
    }
    // The source is committed, and either says no `commitSeq` or one other than the carrier
    // heard: it is not this move's commit that the carrier can start, and what the source holds is
    // not for the carrier to undo. The person decides (Bring it back, or force).
    guard let seq = committed.commitSeq, run.commitSeq.map({ $0 == seq }) ?? true else {
      return .end(.paused(.nowhere))
    }
    report(.phase(.starting))
    return await finishStart(&run, await startTarget(run, seq))
  }

  func waitForStart(_ run: inout MoveRun) async -> MoveNext {
    if carrier.isForcing(run.moveId) { return .end(forced()) }
    report(.phase(.starting))
    return await finishStart(&run, await waitStarted(run, lost: false))
  }

  private func finishStart(_ run: inout MoveRun, _ started: MoveStarted) async -> MoveNext {
    switch started {
    case .done(let seen): return .end(.moved(moveStartedArrival(run.arrival, seen)))
    case .arrived:
      if run.startRetried { return .end(.paused(.nowhere)) }
      run.startRetried = true
      return .go(.start)
    case .person: return await bringBack(run, moveCancelled(), committed: true)
    case .forced: return .end(forced())
    case .nowhere: return .end(.paused(.nowhere))
    }
  }

  /// Sends `move.start` until the target answers, reading its status when an answer is lost, and
  /// waits for `started`.
  private func startTarget(_ run: MoveRun, _ seq: String) async -> MoveStarted {
    let idempotencyKey = run.startRetried ? run.runKey("start.retry") : run.runKey("start")
    let params = MoveStartParams(
      moveId: run.moveId, commitSeq: seq, continue: run.choice.continueWork,
      idempotencyKey: idempotencyKey)
    let value: JsonValue
    do { value = try JsonValue.encoded(params) } catch { return .nowhere }
    let machine = target.machine
    var lost = false
    while true {
      if carrier.isForcing(run.moveId) { return .forced }
      do {
        _ = try await machine.call(.moveStart, value)
        break
      } catch {
        let failure = moveFailure(of: error)
        // Whichever way the target refused or failed the start, nothing runs until the person
        // chooses, and what they are shown does not depend on which.
        guard failure.isLost || failure.isBusy else { return .nowhere }
        if failure.isLost {
          carrier.noteFailure(.target)
          if !lost {
            report(.unreachable(.target))
            lost = true
          }
        } else if lost {
          report(.reached(.target))
          lost = false
        }
        // The answer may be all that was lost, or another call is placing the session:
        // the target says where the move is.
        switch await status(.target, run.moveId, .times(0)) {
        case .success(.some(let info)) where info.state == .started: return .done(MoveSeen(info))
        case .success(.some(let info)) where info.state == .starting:
          return await waitStarted(run, lost: lost)
        // Someone brought the move back: the target will not start.
        case .success(.some(let info)) where info.state == .cancelled: return .nowhere
        case .failure(.person): return .person
        default: break
        }
        if control.isCancelled { return .person }
        if carrier.isForcing(run.moveId) { return .forced }
        await time.pause(moveRetryPause)
      }
    }
    return await waitStarted(run, lost: lost)
  }

  private func waitStarted(_ run: MoveRun, lost: Bool) async -> MoveStarted {
    if lost { report(.reached(.target)) }
    let started = await waitFor(.target, run.moveId) { (seen: MoveSeen) -> MoveStarted? in
      switch seen.state {
      case .started: .done(seen)
      // Only a current status read of `arrived` proves a regression from `starting`; an older
      // `move.updated(arrived)` from before `move.start` may still sit in the inbox.
      case .arrived where seen.fromStatus: .arrived
      case .cancelled: .nowhere
      default: nil
      }
    }
    switch started {
    case .success(let result): return result
    case .failure(.failed): return .nowhere
    case .failure(.person): return .person
    }
  }

  /// The target is cancelled and the source is left as it is: the move never committed.
  private func releaseTarget(_ run: MoveRun, _ outcome: MoveOutcome) async -> MoveNext {
    let tries = MovePersist.times(UInt64(ClientPolicy.movePartRetries))
    switch await cancel(.target, run, tries) {
    case .success(.started): return .end(await arrivedStarted(run))
    case .success: return .end(outcome)
    case .failure(let halt): return .end(endedBy(.target, halt, .cancelled))
    }
  }

  /// What the person chose for a move that is open and that this run does not drive (section 10.5)
  /// or that it paused: finish it, cancel it (before the commit) or bring it back (after), or force
  /// the source's release because the target cannot be asked.
  func settle(_ moveId: String, _ choice: MoveChoice, _ decision: MoveDecision) async
    -> MoveOutcome
  {
    switch decision {
    case .finish: await takeUp(moveId, choice)
    case .cancel: await cancelMove(moveId, choice)
    case .force: await forceRelease(moveId)
    case .cancelAlone: await cancelSource(moveId, choice)
    case .forceAlone: await forceSource(moveId)
    }
  }

  /// Takes up a move a client left (section 10.5, "Finish"): it asks both engines where the move is
  /// and goes on from there.
  private func takeUp(_ moveId: String, _ choice: MoveChoice) async -> MoveOutcome {
    await open(moveId, choice, reach: .wait) { opened, source, target in
      var run = opened
      run.manifest = source?.manifest ?? self.source.machine.preparedManifest(moveId: moveId)
      // A move whose source is back at `prepared` because a commit failed or the folder changed is
      // over while the target is still before `starting`: cancel both ends at once and offer
      // "Try again" without committing again.
      if target?.state != .starting, target?.state != .started, source?.state == .prepared,
        let outcome = moveCommitStopped(source?.reason)
      {
        let undo: MoveUndo = target.map { !isFinal($0.state) } == true ? .both : .source
        return await finishRelease(run, undo, outcome)
      }
      switch moveResumeAt(source: source?.state, target: target?.state) {
      case .go(let step):
        run.commitSeq = source?.commitSeq
        return await advance(run, step)
      case .started:
        guard let target else { return .moved(run.arrival) }
        return .moved(moveStartedArrival(run.arrival, MoveSeen(target)))
      case .release(let undo): return await finishRelease(run, undo, moveCancelled())
      case .nowhere: return .paused(.nowhere)
      case .nothing: return moveCancelled()
      }
    }
  }

  /// "Cancel the move" for a move that is open: before the commit both engines are cancelled; once
  /// the commit has begun, this is "Bring it back" (section 8.3), and a commit that is still
  /// running is waited for by the source's own cancel.
  private func cancelMove(_ moveId: String, _ choice: MoveChoice) async -> MoveOutcome {
    await open(moveId, choice, reach: .cancelling) { run, source, target in
      let next: MoveNext
      if source?.state == .committed {
        next = await bringBack(run, moveCancelled(), committed: true)
      } else if source?.state == .committing {
        next = await bringBack(run, moveCancelled(), committed: false)
      } else if let state = source?.state, !isFinal(state) {
        next = await release(run, target != nil ? .both : .source, moveCancelled())
      } else if let state = target?.state, !isFinal(state) {
        next = await releaseTarget(run, moveCancelled())
      } else if let target, target.state == .started {
        next = .end(.moved(moveStartedArrival(run.arrival, MoveSeen(target))))
      } else {
        next = .end(moveCancelled())
      }
      switch next {
      case .end(let outcome): return outcome
      case .go(let step): return await advance(run, step)
      }
    }
  }

  /// "Cancel the move" when the window has no computer to ask at the other end: only the source is
  /// asked. It is released while it has not committed; one that has can only be released by force,
  /// which the person chooses.
  private func cancelSource(_ moveId: String, _ choice: MoveChoice) async -> MoveOutcome {
    let source: MoveInfo?
    switch await status(.source, moveId, MoveReach.cancelling.source) {
    case .success(let info): source = info
    case .failure(let halt): return unread(halt, .cancelling, moveId: moveId)
    }
    switch source?.state {
    case .committed: return .paused(.nowhere)
    case .committing: return .paused(.committing)
    case .some(let state) where !isFinal(state): break
    default: return moveCancelled()
    }
    let run = MoveRun(moveId: moveId, nonce: time.newId(), choice: choice)
    switch await cancel(.source, run, .times(UInt64(ClientPolicy.movePartRetries))) {
    case .success: return moveCancelled()
    case .failure(let halt): return unreleased(halt, committed: false)
    }
  }

  private func finishRelease(_ run: MoveRun, _ undo: MoveUndo, _ outcome: MoveOutcome) async
    -> MoveOutcome
  {
    switch await release(run, undo, outcome) {
    case .end(let outcome): outcome
    case .go: .paused(.cancelling)
    }
  }

  /// The person forces the source's release because the target cannot be asked (section 8.3). The
  /// carrier looks at the target first: a target that runs the session is not forced against, one
  /// that holds no move (it answers `not_found`) leaves only the force which waits for nothing of
  /// the carrier's, and one that holds the move or already cancelled it brings the session back
  /// with `targetCancelled` instead of forcing. A target that does not answer is waited for:
  /// `forceReleaseAfterMs` after the carrier first failed to reach it, or after its last failed
  /// try. The source engine refuses the force until its own lease has passed.
  private func forceRelease(_ moveId: String) async -> MoveOutcome {
    let gone: Bool
    switch await status(.target, moveId, .probe) {
    case .success(nil): gone = true
    case .success(.some(let info)):
      switch info.state {
      case .started:
        return .moved(moveStartedArrival(MoveArrival(), MoveSeen(info)))
      case .released: gone = true
      // The target answers and holds the move (or already cancelled it): it is asked, not forced
      // against, and the source is released after its own answer (section 8.3, "Bring it back").
      default: return await bringBackUnasked(moveId)
      }
    case .failure(.failed(let failure)) where failure.isLost: gone = false
    // The source already committed, so an unexpected error never says "nothing was lost".
    case .failure: return .paused(.nowhere)
    }
    let after = UInt64(ClientPolicy.moveForceReleaseAfterMs)
    let waited =
      gone
      || (carrier.lastFailure(.target).map { moveElapsed(since: $0, now: time.nowMs()) >= after }
        ?? false)
    return waited ? await forceSource(moveId) : .paused(.tooSoon)
  }

  /// The force itself, which only the source is asked: its engine refuses it until its lease has
  /// passed, and that is the whole guard when the window has no computer to ask at the other end. A
  /// source that does not take it still holds the move (`unreleased`).
  private func forceSource(_ moveId: String) async -> MoveOutcome {
    carrier.noteCommitted(moveId)
    carrier.setForcing(moveId)
    let (method, params) = moveCancelRequest(moveId, .source, .force)
    let answer: Result<MoveStateResult, MoveHalt> = await ask(
      .source, method, params, .times(UInt64(ClientPolicy.movePartRetries)))
    if case .failure = answer { carrier.setForcing(nil) }
    switch answer {
    case .success:
      carrier.clearCommitted(moveId)
      return forced()
    case .failure(.failed(let failure)):
      switch carrier.refusal(of: .source, failure) {
      case .some(.refused(let refused))
      where refused.findings.contains { $0.reason == .lease_running }:
        return .paused(.tooSoon)
      case .some(let outcome): return outcome
      case .none: return unreleased(.failed(failure), committed: true)
      }
    case .failure(let halt): return unreleased(halt, committed: true)
    }
  }

  /// "Bring it back" for a move this call did not run, from its id alone.
  private func bringBackUnasked(_ moveId: String) async -> MoveOutcome {
    let run = MoveRun(moveId: moveId, nonce: time.newId(), choice: MoveChoice())
    switch await bringBack(run, moveCancelled(), committed: true) {
    case .end(let outcome): return outcome
    case .go: return .paused(.cancelling)
    }
  }

  /// How an open move is read: both ends are waited for, or (when the person cancels) the source for
  /// as long as any request may take, and the target of a move that has not committed for the
  /// carrier's tries.
  enum MoveReach {
    case wait, cancelling

    /// How long the source is asked where the move is. A person who cancels is told that it does not
    /// answer, and is not left waiting for it.
    var source: MovePersist {
      self == .wait ? .patient : .within(UInt64(ClientPolicy.requestTimeoutMs))
    }
  }

  /// Reads the move as the two engines say it (what the carrier holds of it, and each end's status)
  /// and goes on with it, or ends with the reason it could not be read.
  ///
  /// Reading changes nothing, so when the person cancels the call that waits for an answer, the
  /// move is where it was and still waits for them: the pause is the answer (section 10.5). So it is
  /// when the source does not answer a cancel.
  ///
  /// A person who cancels a move the source still holds only prepared does not need the target:
  /// when it does not answer, it is taken for a target that holds nothing, and the source is
  /// released alone (section 8.3). The source never starts an uncommitted move.
  private func open(
    _ moveId: String, _ choice: MoveChoice, reach: MoveReach,
    then next: (MoveRun, MoveInfo?, MoveInfo?) async -> MoveOutcome
  ) async -> MoveOutcome {
    let source: MoveInfo?
    switch await status(.source, moveId, reach.source) {
    case .success(let info): source = info
    case .failure(let halt): return unread(halt, reach, moveId: moveId)
    }
    let beforeCommit = source?.state == .preparing || source?.state == .prepared
    let bounded = reach == .cancelling && beforeCommit
    let tries = MovePersist.times(UInt64(ClientPolicy.movePartRetries))
    let target: MoveInfo?
    switch await status(.target, moveId, bounded ? tries : .patient) {
    case .success(let info): target = info
    case .failure(.failed(let failure)) where bounded && failure.isLost: target = nil
    // Source is still held at preparing/prepared: never say "nothing was lost".
    case .failure where bounded: return .paused(.cancelling)
    // A bounded ask does not wait for the person, so its halt is never theirs.
    case .failure(.person): return pauseWhileReading(source)
    case .failure where source?.state == .committed || source?.state == .committing:
      return .paused(.nowhere)
    case .failure where beforeCommit: return .paused(.copying)
    case .failure(let halt): return endedBy(.target, halt, .cancelled)
    }
    return await next(
      MoveRun(moveId: moveId, nonce: time.newId(), choice: choice), source, target)
  }

  /// How a call ends that could not read where the source holds the move. One that finishes the move
  /// waits for the source until the person gives up, and the move waits at its copy (or nowhere if
  /// already known committed); one that cancels it says that the source did not answer.
  private func unread(_ halt: MoveHalt, _ reach: MoveReach, moveId: String) -> MoveOutcome {
    let committed = carrier.isCommitted(moveId)
    if reach == .wait { return .paused(committed ? .nowhere : .copying) }
    switch halt {
    case .person: return .paused(.cancellingHere(committed: committed))
    case .failed: return unreleased(halt, committed: committed)
    }
  }

  /// What the person's cancel of the reading of the target leaves, by what the source said: a move
  /// held only prepared waits at its copy; one the source committed waits at the target that does
  /// not answer; a source that holds nothing more (released, or it knows no such move) has nothing
  /// left to wait for, and the move is cancelled, as the engines say.
  private func pauseWhileReading(_ source: MoveInfo?) -> MoveOutcome {
    switch source?.state {
    case .preparing, .prepared: return .paused(.copying)
    case .committing, .committed: return .paused(.nowhere)
    default: return moveCancelled()
    }
  }
}

/// Milliseconds from `since` to `now` on the carrier's clock; a clock that read earlier counts none.
func moveElapsed(since: UInt64, now: UInt64) -> UInt64 { now > since ? now - since : 0 }
