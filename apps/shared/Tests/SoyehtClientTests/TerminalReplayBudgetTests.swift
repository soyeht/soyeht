import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The engine queues the pane's tail (`ProtocolLimits.tailBytes`) for a connection on every
/// subscribe from the tail, and closes a connection whose queue passes
/// `ProtocolLimits.connectionQueueBytes`. The model below holds that queue: a subscribe adds a
/// tail, and the tail leaves it when the client has read the replay's end, as the engine's writer
/// frees what it has put on the socket. It models neither live output nor a replay that never
/// ends: it says that the client sends no subscribe before the previous replay has ended, which
/// is what keeps the tails from adding up. The real engine is the end-to-end acceptance's.

@MainActor private final class EngineQueueModel {
  private(set) var replaysQueued = 0
  private(set) var peakReplays = 0
  var peakBytes: Int { peakReplays * ProtocolLimits.tailBytes }
  private(set) var subscribed: [String] = []
  private var references: [String: UInt32] = [:]
  unowned let client: EngineClient

  init(_ client: EngineClient) { self.client = client }

  /// The engine's answer to a subscribe: the stream, then the replay, which ends a moment later.
  func subscribe(_ paneId: String) throws -> JsonValue {
    subscribed.append(paneId)
    replaysQueued += 1
    peakReplays = max(peakReplays, replaysQueued)
    let streamId = "stream-\(paneId)"
    let reference = references[paneId] ?? UInt32(references.count + 1)
    references[paneId] = reference
    try client.terminalStreams.install(
      paneId: paneId,
      info: StreamInfo(
        streamId: streamId, paneId: paneId, generation: 1, firstRetainedOffset: "0",
        nextOffset: "0", binaryPaneRef: reference))
    try client.receive(
      message: notification(
        .streamReplayStart,
        StreamReplayStartEvent(
          streamId: streamId, generation: 1, fromOffset: "0", toOffset: "0", reset: true)))
    Task { @MainActor in
      for _ in 0..<5 { await Task.yield() }
      self.replaysQueued -= 1
      try? self.client.receive(
        message: self.notification(
          .streamReplayDone,
          StreamReplayDoneEvent(
            streamId: streamId, nextOffset: "0")))
    }
    return .object([:])
  }

  private func notification<T: Encodable>(_ event: EventName, _ params: T) throws -> JsonValue {
    .object([
      "jsonrpc": .string("2.0"), "method": .string(event.rawValue), "params": try .encoded(params),
    ])
  }
}

/// `count` terminals with a surface each: the first third in the workspace on screen, the rest in
/// another one. The first is selected.
@MainActor private func terminals(_ count: Int) throws -> (EngineClient, EngineQueueModel) {
  let client = EngineClient(socket: "/tmp/terminal-replay-budget.sock")
  for index in 0..<count {
    try client.applyPaneCreated(
      PaneCreatedEvent(
        eventId: String(index + 1), at: "2026-11-18T12:00:00Z",
        pane: PaneLayoutFixture.pane(
          "t\(index)", workspace: index < (count + 2) / 3 ? "on-screen" : "other",
          mode: .terminal)))
    client.claimTerminalOutput(paneId: "t\(index)", owner: client) { _, _ in }
  }
  client.select("t0")
  let model = EngineQueueModel(client)
  client.requestStub = { method, params in
    guard method == .paneStreamSubscribe, let paneId = params["paneId"].string else {
      return .object(["items": .array([])])
    }
    return try model.subscribe(paneId)
  }
  return (client, model)
}

@MainActor private func finish(_ model: EngineQueueModel, _ count: Int) async {
  for _ in 0..<2_000 where model.subscribed.count < count || model.replaysQueued > 0 {
    await Task.yield()
  }
}

@MainActor @Test func theTailsOfManyTerminalsAreNeverQueuedTogether() async throws {
  let count = 12
  let (client, model) = try terminals(count)
  // A busy host must not look like a silent engine: the wait is as long as the test needs.
  client.replayGate = TerminalReplayGate(timeout: .seconds(600))
  // The views of a grid mount while the connection settles and each asks for its screen.
  client.connected = true
  for index in 0..<count { client.refreshTerminal("t\(index)") }

  try await client.settleConnection(followsEveryTerminal: true)
  await finish(model, count)

  #expect(model.subscribed.sorted() == (0..<count).map { "t\($0)" }.sorted())
  #expect(model.peakReplays == 1)
  #expect(model.peakBytes == ProtocolLimits.tailBytes)
  #expect(model.peakBytes < ProtocolLimits.connectionQueueBytes)

  // The connection dropped and the session settles again: the same order, again one at a time.
  let first = model.subscribed
  client.stop()
  try await client.settleConnection(followsEveryTerminal: true)
  await finish(model, 2 * count)
  #expect(Array(model.subscribed.dropFirst(count)) == first)
  #expect(model.peakReplays == 1)
}

@MainActor @Test func aTerminalFirstShownAfterAReconnectGetsItsHistory() async throws {
  let client = EngineClient(socket: "/tmp/terminal-replay-budget.sock")
  for (id, workspace) in [("first", "w1"), ("later", "w2")] {
    try client.applyPaneCreated(
      PaneCreatedEvent(
        eventId: id, at: "2026-11-18T12:00:00Z",
        pane: PaneLayoutFixture.pane(id, workspace: workspace, mode: .terminal)))
  }
  client.select("first")
  client.claimTerminalOutput(paneId: "first", owner: client) { _, _ in }
  let model = EngineQueueModel(client)
  client.requestStub = { _, params in try model.subscribe(params["paneId"].string ?? "") }

  // The app was reopened: the workspace on screen has its surface, the other has none yet.
  try await client.settleConnection(followsEveryTerminal: true)
  await finish(model, 1)
  #expect(model.subscribed == ["first"])

  // The person opens the other workspace: its surface appears and asks for the screen.
  client.claimTerminalOutput(paneId: "later", owner: client) { _, _ in }
  client.refreshTerminal("later")
  await finish(model, 2)
  #expect(model.subscribed == ["first", "later"])
}

@MainActor @Test func aHolderOfAnEndedConnectionNeverTakesTheNewHoldersWait() async {
  let gate = TerminalReplayGate()
  let old = await gate.enter()
  gate.reset()
  let new = await gate.enter()
  var newEnded = false
  let waiting = Task { @MainActor in
    await gate.awaitReplayEnd(of: "b", turn: new ?? -1)
    newEnded = true
  }
  await Task.yield()

  // The old connection's subscriber comes back late: it neither waits nor disturbs the new wait.
  await gate.awaitReplayEnd(of: "a", turn: old ?? -1)
  gate.leave(old ?? -1)
  #expect(!newEnded)
  gate.replayEnded("b")
  await waiting.value
  #expect(newEnded)
}

@MainActor @Test func aSilentEngineHoldsTheOtherTerminalsBackOnlyForTheTimeout() async {
  let gate = TerminalReplayGate(timeout: .milliseconds(50))
  let turn = await gate.enter()
  await gate.awaitReplayEnd(of: "a", turn: turn ?? -1)  // No `stream.replay_done` ever comes.
  gate.leave(turn ?? -1)
  #expect(await gate.enter() != nil)
}

/// A clock the test moves: a wait ends when `advance` passes its end, never by itself.
private final class ManualReplayGateClock: ReplayGateClock, @unchecked Sendable {
  private struct Sleeper {
    let wakes: ContinuousClock.Instant
    let resume: CheckedContinuation<Void, Error>
  }

  private let lock = NSLock()
  private var instant = ContinuousClock.now
  private var sleepers: [UInt64: Sleeper] = [:]
  private var nextId: UInt64 = 0

  var now: ContinuousClock.Instant { lock.withLock { instant } }

  /// How many waits are in progress.
  var sleeping: Int { lock.withLock { sleepers.count } }

  func sleep(for duration: Duration) async throws {
    let id = lock.withLock { () -> UInt64 in
      nextId += 1
      return nextId
    }
    try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { (resume: CheckedContinuation<Void, Error>) in
        let cancelled = lock.withLock { () -> Bool in
          if Task.isCancelled { return true }
          sleepers[id] = Sleeper(wakes: instant + duration, resume: resume)
          return false
        }
        if cancelled { resume.resume(throwing: CancellationError()) }
      }
    } onCancel: {
      let sleeper = lock.withLock { sleepers.removeValue(forKey: id) }
      sleeper?.resume.resume(throwing: CancellationError())
    }
  }

  func advance(by duration: Duration) {
    let due = lock.withLock { () -> [Sleeper] in
      instant = instant + duration
      let ids = sleepers.filter { $0.value.wakes <= instant }.map(\.key)
      return ids.compactMap { sleepers.removeValue(forKey: $0) }
    }
    for sleeper in due { sleeper.resume.resume() }
  }
}

@MainActor @Test func aReplayThatKeepsArrivingIsNotGivenUpOnWhateverTheTotalTime() async {
  let clock = ManualReplayGateClock()
  let gate = TerminalReplayGate(timeout: .milliseconds(400), clock: clock)
  let turn = await gate.enter()
  var given = false
  let waiting = Task { @MainActor in
    await gate.awaitReplayEnd(of: "a", turn: turn ?? -1)
    given = true
  }
  // The wait has started when its timer is waiting for the timeout.
  while clock.sleeping < 1 { await Task.yield() }
  // Far longer than the timeout in all, but never silent for the timeout: the timer wakes at the
  // timeout, finds the replay sent something since, and waits again.
  for _ in 0..<10 {
    clock.advance(by: .milliseconds(100))
    while clock.sleeping < 1 && !given { await Task.yield() }
    gate.progress("a")
  }
  #expect(!given)
  // Silent now: the wait ends after the timeout.
  clock.advance(by: .milliseconds(400))
  await waiting.value
  #expect(given)
}

@MainActor @Test func aConnectionThatEndsReleasesEverySubscriberWaitingForATurn() async {
  let gate = TerminalReplayGate()
  _ = await gate.enter()
  let waiting = Task { @MainActor in await gate.enter() }
  await Task.yield()
  gate.reset()
  #expect(await waiting.value == nil)
}
