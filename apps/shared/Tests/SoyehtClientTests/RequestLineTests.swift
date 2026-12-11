import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// What the wire saw: the requests sent and the deadlines started.
private final class Wire: @unchecked Sendable {
  private let lock = NSLock()
  private var sent: [String] = []
  private var armed = 0
  private var failures: [Error] = []
  var ids: [String] { lock.withLock { sent } }
  var deadlines: Int { lock.withLock { armed } }
  var errors: [Error] { lock.withLock { failures } }
  func send(_ id: String) { lock.withLock { sent.append(id) } }
  func arm() { lock.withLock { armed += 1 } }
  func fail(_ error: Error) { lock.withLock { failures.append(error) } }
}

private let never: @Sendable (RequestMethod, Double) async throws -> Void = { _, _ in
  try await Task.sleep(for: .seconds(3600))
}

@MainActor private func requests(
  _ count: Int, on channel: RequestChannel, _ wire: Wire, lane: RequestLane = .normal
) -> [Task<Void, Never>] {
  (0..<count).map { _ in
    Task { @MainActor in
      do {
        _ = try await channel.response(
          .paneQueueList, .object([:]), timeoutSeconds: 12, lane: lane,
          transmit: { id, _ in wire.send(id) },
          waitForTimeout: { method, seconds in
            wire.arm()
            try await never(method, seconds)
          })
      } catch {
        wire.fail(error)
      }
    }
  }
}

@MainActor private func wait(_ done: () -> Bool) async {
  for _ in 0..<2000 where !done() { try? await Task.sleep(for: .milliseconds(5)) }
}

@MainActor @Test func aRequestWaitingInTheLineHasNoDeadlineUntilItLeavesIt() async {
  let channel = RequestChannel()
  let wire = Wire()
  let tasks = requests(3, on: channel, wire)
  await wait { wire.ids.count == 2 && wire.deadlines == 2 }
  #expect(wire.ids.count == 2, "two requests are given to the engine")
  #expect(wire.deadlines == 2, "the third waits in the client's line, which times nothing out")
  channel.pending.answer(wire.ids[0])?.continuation.resume(
    returning: EngineResponse(value: .null, attachment: nil))
  await wait { wire.ids.count == 3 && wire.deadlines == 3 }
  #expect(wire.ids.count == 3 && wire.deadlines == 3, "its deadline starts as it is sent")
  channel.pending.failAll(ClientFailure.disconnected)
  for task in tasks { await task.value }
  #expect(wire.errors.count == 2 && wire.errors.allSatisfy { $0 is ClientFailure })
}

@MainActor @Test func aLineOfRequestsThatIsFullRefusesTheNextOneUnsentWithItsOwnKind() async {
  let channel = RequestChannel()
  let wire = Wire()
  let limit = ClientPolicy.capsRequestsInFlight + ClientPolicy.capsRequestsQueued
  let tasks = requests(limit + 1, on: channel, wire)
  await wait { wire.errors.count == 1 }
  guard case ClientFailure.requestLineFull(let method)? = wire.errors.first else {
    Issue.record("expected the line to refuse a request, got \(wire.errors)")
    return
  }
  #expect(method == RequestMethod.paneQueueList.rawValue)
  #expect(wire.ids.count == ClientPolicy.capsRequestsInFlight, "it was not sent")
  #expect(
    ClientFailure.requestLineFull(method).isTransient
      && !ClientFailure.requestLineFull(method).canRetry)
  channel.pending.failAll(ClientFailure.disconnected)
  for task in tasks { await task.value }
  #expect(wire.errors.count == limit + 1)
}

@MainActor @Test func aRequestOfTheSessionInThePriorityLaneIsSentWhileTheLineIsFull() async {
  let channel = RequestChannel()
  let wire = Wire()
  let limit = ClientPolicy.capsRequestsInFlight + ClientPolicy.capsRequestsQueued
  var tasks = requests(limit, on: channel, wire)
  await wait { wire.ids.count == ClientPolicy.capsRequestsInFlight }
  tasks += requests(1, on: channel, wire, lane: .priority)
  await wait { wire.ids.count == ClientPolicy.capsRequestsInFlight + 1 }
  #expect(wire.ids.count == ClientPolicy.capsRequestsInFlight + 1, "it skips the line")
  #expect(wire.errors.isEmpty, "and a full line does not fail it")
  channel.pending.failAll(ClientFailure.disconnected)
  for task in tasks { await task.value }
}
