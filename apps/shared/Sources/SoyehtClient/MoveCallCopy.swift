import CryptoKit
import Foundation
import SoyehtProtocol
import os

/// A part is a piece of binary data: the engine reads its type from nothing else.
private let partMime = "application/octet-stream"
/// A part that failed is asked for again after this.
private let partPause = Duration.milliseconds(ClientPolicy.movePartPauseMs)
/// How often the whole of an artifact is sent again after the target found it wrong.
private let artifactRounds = 2

/// Why the parts could not all be copied.
private enum MoveCopyFailure: Error, Sendable {
  /// A part failed more often than `partRetries` allows.
  case exhausted
  /// The person cancelled, or an engine failed the move.
  case halt(MoveHalt)
}

/// The parts of one round, shared by the workers that copy them.
private final class MoveWork: Sendable {
  struct State {
    var queue: [(kind: MoveArtifactKind, index: UInt32)]
    var failure: MoveCopyFailure?
    var done: UInt64 = 0
    /// When the last count was reported, on the clock of `MoveTime`.
    var reported: UInt64?
  }

  let run: MoveRun
  /// Which time the artifact is sent: a part sent again is a new request.
  let round: Int
  let manifest: MoveManifest
  let total: UInt64
  let state: OSAllocatedUnfairLock<State>

  init(run: MoveRun, round: Int, manifest: MoveManifest, missing: [MoveMissing]) {
    self.run = run
    self.round = round
    self.manifest = manifest
    let queue = missing.flatMap { lacking in lacking.indexes.map { (lacking.artifact, $0) } }
    total = queue.reduce(0) { $0 + (partBytes(manifest, $1.0, $1.1) ?? 0) }
    state = OSAllocatedUnfairLock(
      initialState: State(queue: queue.map { (kind: $0.0, index: $0.1) }))
  }

  var failure: MoveCopyFailure? { state.withLock { $0.failure } }
}

/// A failed attempt at a part, and which engine it failed at.
private struct MoveAttempt: Error {
  let end: MoveEnd
  let failure: MoveMachineFailure
}

extension MoveCall {
  /// Step 4 of section 10.1: the parts the target lacks, read from the source and written to the
  /// target, `partsInFlight` at a time, each one tried again as often as `partRetries` allows. Then
  /// the target is asked what it still lacks. An artifact the target found wrong is sent again once;
  /// a second failure cancels both ends.
  func copy(_ run: inout MoveRun) async -> MoveNext {
    guard let manifest = run.manifest else { return .end(.paused(.cannotFinish)) }
    var missing = run.missing
    run.missing = []
    for round in 0..<artifactRounds {
      if missing.isEmpty { return .go(.materialize) }
      if let failure = await copyRound(run, round, manifest, missing) {
        switch failure {
        case .exhausted: return .end(.paused(.copying))
        case .halt(let halt): return await undoOrFollowTarget(&run, halt)
        }
      }
      switch await lacks(run, manifest, round) {
      case .success(let lacking): missing = lacking
      case .failure(let halt): return await undoOrFollowTarget(&run, halt)
      }
    }
    if missing.isEmpty { return .go(.materialize) }
    return await release(run, .both, .stopped(cause: .artifactHash, tryAgain: true))
  }

  /// Follows a target another window already advanced past `receiving` on `invalid_params`,
  /// otherwise undoes the failed step.
  func undoOrFollowTarget(_ run: inout MoveRun, _ halt: MoveHalt) async -> MoveNext {
    if case .failed(let machineFailure) = halt, machineFailure.isInvalidParams,
      let next = await targetAdvanced(&run)
    {
      return next
    }
    return await undo(run, .target, halt)
  }

  /// Checks whether the target moved past `receiving` (another window finished copying) so this
  /// run follows it instead of cancelling it.
  private func targetAdvanced(_ run: inout MoveRun) async -> MoveNext? {
    guard case .success(.some(let info)) = await status(.target, run.moveId, .times(0)) else {
      return nil
    }
    switch info.state {
    case .received: return .go(.materialize)
    case .materializing: return .go(.waitMaterialized)
    case .arrived, .starting, .started, .cancelled:
      return await afterMaterialize(&run, MoveSeen(info))
    default: return nil
    }
  }

  /// What the target lacks, from `move.receive`, which it answers again with the same manifest.
  private func lacks(_ run: MoveRun, _ manifest: MoveManifest, _ round: Int) async -> Result<
    [MoveMissing], MoveHalt
  > {
    let params = run.receiveParams(manifest, from: source.peer, key: "receive.\(round)")
    let received: Result<MoveReceiveResult, MoveHalt> = await ask(
      .target, .moveReceive, params, .patient)
    return received.map(\.missing)
  }

  private func copyRound(
    _ run: MoveRun, _ round: Int, _ manifest: MoveManifest, _ missing: [MoveMissing]
  ) async -> MoveCopyFailure? {
    report(.phase(.sending))
    let work = MoveWork(run: run, round: round, manifest: manifest, missing: missing)
    let workers = max(1, ClientPolicy.movePartsInFlight)
    // A cancel, or a part that failed for good, ends the requests of the other parts with it.
    await control.run {
      await withTaskGroup(of: Void.self) { group in
        for _ in 0..<workers { group.addTask { await self.work(work) } }
        for await _ in group where work.failure != nil { group.cancelAll() }
      }
    }
    return work.failure
  }

  /// One of the parts in flight: takes the next part until none is left or one failed.
  private func work(_ work: MoveWork) async {
    while true {
      let next = work.state.withLock { state -> (kind: MoveArtifactKind, index: UInt32)? in
        guard state.failure == nil, !state.queue.isEmpty else { return nil }
        return state.queue.removeFirst()
      }
      guard let next else { return }
      switch await copyPart(work, next.kind, next.index) {
      case .success(let bytes): sent(work, bytes)
      case .failure(let failure):
        work.state.withLock { if $0.failure == nil { $0.failure = failure } }
        return
      }
    }
  }

  /// Tells the person how much has gone, at most every `progressMs` and when it is all.
  private func sent(_ work: MoveWork, _ bytes: UInt64) {
    let now = time.nowMs()
    let told: (done: UInt64, total: UInt64)? = work.state.withLock { state in
      state.done += bytes
      let due =
        state.reported.map {
          moveElapsed(since: $0, now: now) >= UInt64(ClientPolicy.moveProgressMs)
        }
        ?? true
      guard due || state.done >= work.total else { return nil }
      state.reported = now
      return (state.done, work.total)
    }
    if let told { report(.sent(done: told.done, total: told.total)) }
  }

  /// One part, read and written, tried again `partRetries` times when it fails.
  private func copyPart(_ work: MoveWork, _ kind: MoveArtifactKind, _ index: UInt32) async
    -> Result<UInt64, MoveCopyFailure>
  {
    for attempt in 0...ClientPolicy.movePartRetries {
      if control.isCancelled { return .failure(.halt(.person)) }
      switch await attemptPart(work, kind, index, attempt) {
      case .success(let bytes): return .success(bytes)
      // A part that did not come across whole, or a connection that dropped, is asked for again.
      case .failure where control.isCancelled: return .failure(.halt(.person))
      case .failure where work.failure != nil: return .failure(.exhausted)
      case .failure(let failed) where isRetryable(failed.failure):
        if failed.failure.isLost { carrier.noteFailure(failed.end) }
        if attempt < ClientPolicy.movePartRetries {
          let pause =
            failed.failure.isLost
            ? Duration.milliseconds(ClientPolicy.reconnectDelayMs) * (1 << min(attempt, 30))
            : partPause
          await time.pause(pause)
        }
      case .failure(let failed): return .failure(.halt(.failed(failed.failure)))
      }
    }
    return .failure(.exhausted)
  }

  private func attemptPart(
    _ work: MoveWork, _ kind: MoveArtifactKind, _ index: UInt32, _ attempt: Int
  ) async -> Result<UInt64, MoveAttempt> {
    let label = kind.rawValue
    let get: JsonValue
    do {
      get = try JsonValue.encoded(
        MovePartGetParams(moveId: work.run.moveId, artifact: kind, index: index))
    } catch { return .failure(MoveAttempt(end: .source, failure: .malformed("the request"))) }
    let result: JsonValue
    let bytes: Data
    do {
      (result, bytes) = try await source.machine.download(.movePartGet, get)
    } catch { return .failure(MoveAttempt(end: .source, failure: moveFailure(of: error))) }
    let part: MovePart
    do { part = try result.decoded(MovePart.self) } catch {
      return .failure(MoveAttempt(end: .source, failure: .malformed("the part")))
    }
    guard let expected = partHash(work.manifest, kind, index) else {
      return .failure(
        MoveAttempt(end: .source, failure: .invalid("the manifest does not list this part")))
    }
    guard part.index == index, hashOf(bytes) == expected, part.sha256 == expected else {
      return .failure(
        MoveAttempt(end: .source, failure: .invalid("a part that does not match its hash")))
    }
    // The key names the run, the round and the attempt, so that no two requests with different
    // content share one (contract 08, R09); the attachment is named by the key for the same
    // reason: the same attempt, sent again, is the same request.
    let key = work.run.runKey("put.\(work.round).\(label).\(index).\(attempt)")
    let params = MovePartPutParams(
      moveId: work.run.moveId, artifact: kind, index: index, sha256: expected,
      data: AttachmentRef(
        attachmentId: idOf(key), mimeType: partMime, name: "\(label)-\(index)",
        bytes: String(bytes.count)),
      idempotencyKey: key)
    do {
      _ = try await target.machine.upload(.movePartPut, try JsonValue.encoded(params), bytes: bytes)
    } catch { return .failure(MoveAttempt(end: .target, failure: moveFailure(of: error))) }
    return .success(UInt64(bytes.count))
  }
}

/// A failure of one attempt at a part that another attempt may not have. An engine that no longer
/// holds the move (`not_found`: it cancelled the move itself, or finished it) or rejects the
/// parameters (`invalid_params`: for example, the move has left `receiving`) ends the copy.
private func isRetryable(_ failure: MoveMachineFailure) -> Bool {
  switch failure {
  case .remote: !failure.isNotFound && !failure.isInvalidParams
  case .lost, .invalid: true
  case .malformed: false
  }
}

/// A UUID that is the same for the same key.
private func idOf(_ key: String) -> String {
  let digest = Array(SHA256.hash(data: Data(key.utf8)).prefix(16))
  return UUID(
    uuid: (
      digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
      digest[8], digest[9], digest[10], digest[11], digest[12], digest[13], digest[14], digest[15]
    )
  ).uuidString.lowercased()
}

private func hashOf(_ bytes: Data) -> String {
  SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
}

private func artifact(_ manifest: MoveManifest, _ kind: MoveArtifactKind) -> MoveArtifact? {
  manifest.artifacts.first { $0.kind == kind }
}

private func partHash(_ manifest: MoveManifest, _ kind: MoveArtifactKind, _ index: UInt32)
  -> String?
{
  guard let hashes = artifact(manifest, kind)?.partHashes, Int(index) < hashes.count else {
    return nil
  }
  return hashes[Int(index)]
}

/// The size of one part of an artifact: the part size, and the rest for the last.
private func partBytes(_ manifest: MoveManifest, _ kind: MoveArtifactKind, _ index: UInt32)
  -> UInt64?
{
  guard let artifact = artifact(manifest, kind), let bytes = UInt64(artifact.bytes) else {
    return nil
  }
  let part = UInt64(ProtocolLimits.movePartBytes)
  let before = UInt64(index) * part
  return min(bytes > before ? bytes - before : 0, part)
}
