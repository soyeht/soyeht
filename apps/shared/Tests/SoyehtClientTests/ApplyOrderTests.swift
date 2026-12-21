#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import os
  import Testing

  @testable import SoyehtClient

  /// The client's apply loop, fed by hand: what a caller sees when its answer and the frames behind
  /// it are in the backlog together.
  @MainActor @Suite struct ApplyOrder {
    @MainActor private struct Setup {
      let client = EngineClient(socket: "")
      let server: FakeEngineServer
      let wire: Wire
      let queue = IncomingQueue()

      init() async throws {
        server = try FakeEngineServer(answer: { _ in nil })
        wire = try await server.openedWire()
        client.channel.attach(wire)
      }

      func stop() {
        wire.close()
        server.stop()
      }

      /// The id of the request the engine has read, and its answer taken as the reader takes it.
      func answered() async throws -> Incoming {
        while server.requests.isEmpty { try await Task.sleep(for: .milliseconds(5)) }
        let id = try #require(server.requests.first?.id)
        let entry = try #require(client.channel.pending.answer(id))
        return .reply(
          entry, .object(["jsonrpc": .string("2.0"), "id": .string(id), "result": .object([:])]))
      }

      /// An event the caller of an answer can tell apart: `reachability` is `nil` until it is applied.
      var reachabilityEvent: Incoming {
        .message(
          .object([
            "jsonrpc": .string("2.0"),
            "method": .string(EventName.engineReachabilityChanged.rawValue),
            "params": .object(["remote": .bool(true)]),
          ]))
      }

      /// A request is answered and an event follows its answer in the backlog; the apply loop
      /// (at `priority`) runs. Whether the caller, when it resumed, already saw the event.
      func callerSawTheEventBehindItsAnswer(priority: _Concurrency.TaskPriority?) async throws
        -> Bool
      {
        let client = client
        let caller = Task { @MainActor () -> Bool in
          _ = try await client.request(.usageList, .encoded(UsageListParams()))
          // What the answer and everything before it left.
          return client.reachability != nil
        }
        let reply = try await answered()
        #expect(queue.push(reply))
        #expect(queue.push(reachabilityEvent))
        let (queue, wire) = (queue, wire)
        let applier = Task(priority: priority) { @MainActor in
          await client.apply(queue, from: wire)
        }
        let saw = try await caller.value
        try await until { client.reachability != nil }
        queue.finish()
        await applier.value
        return saw
      }
    }

    @Test func aCallerResumesBeforeTheFramesBehindItsAnswerAreApplied() async throws {
      let setup = try await Setup()
      defer { setup.stop() }
      #expect(try await setup.callerSawTheEventBehindItsAnswer(priority: nil) == false)
    }

    /// The apply loop leaves an answer until its caller says it is back (`Acknowledgement`), and
    /// not for a turn of the scheduler: the caller here is a request built by hand, whose
    /// acknowledgement the test fires.
    @Test(.timeLimit(.minutes(10)))
    func theApplyLoopWaitsForTheCallerToBeBackBeforeItAppliesTheFrameBehind() async throws {
      let setup = try await Setup()
      defer { setup.stop() }
      let client = setup.client
      let acknowledged = Acknowledgement()
      let entry = EntryBox()
      let caller = Task {
        _ = try await withCheckedThrowingContinuation { continuation in
          entry.set(
            PendingRequests.Entry(
              method: .usageList, params: .object([:]), startedAtNs: 0,
              continuation: continuation, timeout: nil, delivery: .ordered, release: nil,
              acknowledged: acknowledged))
        }
      }
      let request = await entry.value()
      #expect(
        setup.queue.push(
          .reply(
            request,
            .object(["jsonrpc": .string("2.0"), "id": .string("a"), "result": .object([:])]))
        ))
      #expect(setup.queue.push(setup.reachabilityEvent))
      let (queue, wire) = (setup.queue, setup.wire)
      let applier = Task { @MainActor in await client.apply(queue, from: wire) }
      // The answer was applied and its caller resumed, and the event behind it waits.
      _ = try await caller.value
      try await Task.sleep(for: .milliseconds(100))
      #expect(client.reachability == nil)
      acknowledged.fire()
      try await until { client.reachability != nil }
      queue.finish()
      await applier.value
    }

    /// A caller on an actor that cannot run (here, one whose executor the test holds) does not
    /// hold the frames behind its answer: it cannot read main-actor state without a suspension, so
    /// the order means nothing to it.
    @Test func aCallerOnAnActorThatCannotRunDoesNotHoldTheFramesBehindItsAnswer() async throws {
      let setup = try await Setup()
      let client = setup.client
      let held = HeldCaller()
      let call = Task { try await held.call(client.channel) }
      defer {
        held.release()
        setup.stop()
      }
      let reply = try await setup.answered()
      held.hold()
      #expect(setup.queue.push(reply))
      #expect(setup.queue.push(setup.reachabilityEvent))
      let (queue, wire) = (setup.queue, setup.wire)
      let applier = Task { @MainActor in await client.apply(queue, from: wire) }
      // The event is applied while the caller's actor is held.
      try await until(seconds: 5) { client.reachability != nil }
      held.release()
      try await call.value
      queue.finish()
      await applier.value
    }

    @Test func anAnswerReadBeforeTheConnectionEndedStillEndsItsRequest() async throws {
      let setup = try await Setup()
      defer { setup.stop() }
      let client = setup.client
      let ended = Ended()
      Task { @MainActor in
        do { _ = try await client.request(.usageList, .encoded(UsageListParams())) } catch {
          ended.set(error)
        }
      }
      let reply = try await setup.answered()
      #expect(setup.queue.push(reply))
      // The client was stopped before the main actor reached the answer.
      client.channel.attach(nil)
      let applier = Task { @MainActor in await client.apply(setup.queue, from: setup.wire) }
      try await until { ended.error != nil }
      #expect(ended.error is ClientFailure)
      setup.queue.finish()
      await applier.value
    }
  }

  /// The request a test builds by hand, handed from the task that waits on it. The receiver waits on
  /// the state, with no deadline of its own: the task that sets it runs on the main actor, which
  /// other tests can hold for longer than any wall-clock bound a poll could carry.
  private final class EntryBox: @unchecked Sendable {
    private struct State {
      var stored: PendingRequests.Entry?
      var waiter: CheckedContinuation<PendingRequests.Entry, Never>?
    }

    private let lock = NSLock()
    private var state = State()

    func set(_ entry: PendingRequests.Entry) {
      let waiter = lock.withLock { () -> CheckedContinuation<PendingRequests.Entry, Never>? in
        defer { state.waiter = nil }
        if state.waiter == nil { state.stored = entry }
        return state.waiter
      }
      waiter?.resume(returning: entry)
    }

    func value() async -> PendingRequests.Entry {
      await withCheckedContinuation { continuation in
        let stored = lock.withLock { () -> PendingRequests.Entry? in
          if state.stored == nil { state.waiter = continuation }
          return state.stored
        }
        if let stored { continuation.resume(returning: stored) }
      }
    }
  }

  /// An actor whose executor is a queue the test suspends: it is held with no thread blocked.
  private actor HeldCaller {
    private let queue = DispatchSerialQueue(label: "held-caller")
    private let held = OSAllocatedUnfairLock(initialState: false)
    nonisolated var unownedExecutor: UnownedSerialExecutor { queue.asUnownedSerialExecutor() }

    func call(_ channel: RequestChannel) async throws {
      _ = try await channel.response(.usageList, .encoded(UsageListParams()), timeoutSeconds: 60)
    }

    nonisolated func hold() {
      if held.withLock({ state in
        defer { state = true }
        return !state
      }) {
        queue.suspend()
      }
    }

    nonisolated func release() {
      if held.withLock({ state in
        defer { state = false }
        return state
      }) {
        queue.resume()
      }
    }
  }

  private final class Ended: @unchecked Sendable {
    private let lock = NSLock()
    private var stored: Error?
    var error: Error? { lock.withLock { stored } }
    func set(_ error: Error) { lock.withLock { stored = error } }
  }
#endif
