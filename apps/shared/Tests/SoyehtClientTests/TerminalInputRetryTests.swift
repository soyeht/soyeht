import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// `contracts/vectors/input-retry.json`: what a client does when the terminal takes none of a
/// piece of input. The desktop client passes the same waits.
private actor Sends {
  private(set) var pieces: [Data] = []
  private(set) var waits: [Int] = []
  private(set) var failures: [Error] = []
  func piece(_ data: Data) { pieces.append(data) }
  func waited(_ duration: Duration) {
    let parts = duration.components
    waits.append(Int(parts.seconds * 1000 + parts.attoseconds / 1_000_000_000_000_000))
  }
  func failed(_ error: Error) { failures.append(error) }
}

private func vector() throws -> JsonValue {
  let vector = try ContractVector.load("input-retry")
  try ContractVector.expectKeys(
    vector,
    ["description", "waitsMs", "stallMs", "requestsBeforeGivingUp", "moreThanSentIsInvalid"],
    "input-retry")
  return vector
}

private func wait(for input: TerminalInputQueue, until done: @escaping @Sendable () async -> Bool)
  async throws
{
  while true {
    if input.isIdle, await done() { return }
    try await Task.sleep(for: .milliseconds(2))
  }
}

@Test func aTerminalThatTakesNothingIsRetriedOnTheSharedWaitsThenReportedAndTheRestIsNotSent()
  async throws
{
  let vector = try vector()
  let log = Sends()
  let gate = HeldGate()
  let input = TerminalInputQueue(
    limitBytes: 1 << 20, chunkBytes: 8,
    pause: { await log.waited($0) },
    send: { _, chunk in
      await log.piece(chunk)
      await gate.wait()
      return 0
    },
    failed: { error in Task { await log.failed(error) } })
  #expect(input.enqueue(Data("pasted".utf8), paneId: "p"))
  // Typed later, behind the stuck piece: it is not sent either, and nothing says it was.
  #expect(input.enqueue(Data("later".utf8), paneId: "p"))
  // The first send answers now that both are queued.
  await gate.open()
  try await wait(for: input) { await !log.failures.isEmpty }
  let waits = try #require(vector["waitsMs"].array).compactMap(\.int)
  #expect(await log.waits == waits)
  #expect(await log.pieces.count == vector["requestsBeforeGivingUp"].int)
  // The same piece every time: nothing moved on, and what was typed later was not sent.
  #expect(Set(await log.pieces) == [Data("pasted".utf8)])
  #expect(waits.reduce(0, +) >= vector["stallMs"].int ?? .max)
  #expect(ClientPolicy.terminalInputStallMs == vector["stallMs"].int)
  let failure = try #require(await log.failures.first as? ClientFailure)
  guard case .terminalNotTakingInput(let paneId) = failure, paneId == "p" else {
    Issue.record("Wrong failure: \(failure)")
    return
  }
  #expect(failure.localizedDescription == ClientPolicy.terminalNotTakingInput)
}

@Test func aPieceTakenAfterAWaitGoesOnInOrderWithTheWaitsStartedOver() async throws {
  let log = Sends()
  let answers = Answers([0, 0, 4, 0, 2, 2])
  let input = TerminalInputQueue(
    limitBytes: 1 << 20, chunkBytes: 4,
    pause: { await log.waited($0) },
    send: { _, chunk in
      await log.piece(chunk)
      return answers.next()
    },
    failed: { error in Issue.record("Input failed: \(error.localizedDescription)") })
  #expect(input.enqueue(Data("abcdefgh".utf8), paneId: "p"))
  try await wait(for: input) { await log.pieces.count >= 6 }
  let sent = await log.pieces.map { String(decoding: $0, as: UTF8.self) }
  #expect(sent == ["abcd", "abcd", "abcd", "efgh", "efgh", "gh"])
  // Two zeros, then a piece taken (the waits start over), then one zero.
  #expect(await log.waits == [50, 100, 50])
}

@Test func moreBytesThanWereSentIsAnInvalidAnswerAndIsNotRetried() async throws {
  let log = Sends()
  let input = TerminalInputQueue(
    limitBytes: 1 << 20, chunkBytes: 8,
    pause: { _ in Issue.record("waited") },
    send: { _, chunk in
      await log.piece(chunk)
      return chunk.count + 1
    },
    failed: { error in Task { await log.failed(error) } })
  #expect(input.enqueue(Data("ab".utf8), paneId: "p"))
  try await wait(for: input) { await !log.failures.isEmpty }
  #expect(await log.pieces.count == 1)
  let failure = try #require(await log.failures.first as? ClientFailure)
  guard case .invalidFrame = failure else {
    Issue.record("Wrong failure: \(failure)")
    return
  }
}

/// What happened, in the order it happened, across panes.
private actor Events {
  private(set) var all: [String] = []
  func add(_ event: String) { all.append(event) }
  func has(_ event: String) -> Bool { all.contains(event) }
}

@Test func aStalledPaneDropsItsQueuedInputOnceWhileAnotherPaneIsNotHeldBack() async throws {
  let events = Events()
  let sent = Sends()
  let gate = HeldGate()
  let input = TerminalInputQueue(
    limitBytes: 1 << 20, chunkBytes: 8,
    pause: { _ in
      await gate.wait()
      try await Task.sleep(for: .milliseconds(15))
    },
    send: { pane, chunk in
      await sent.piece(chunk)
      await events.add("sent \(pane) \(String(decoding: chunk, as: UTF8.self))")
      return pane == "stuck" ? 0 : chunk.count
    },
    failed: { error in
      Task { await events.add("failed \((error as? ClientFailure).map { "\($0)" } ?? "?")") }
    })
  #expect(input.enqueue(Data("first".utf8), paneId: "stuck"))
  while !(await events.has("sent stuck first")) { await Task.yield() }
  // Typed into the stuck pane while it is waiting, and into another pane.
  #expect(input.enqueue(Data("second".utf8), paneId: "stuck"))
  #expect(input.enqueue(Data("typed".utf8), paneId: "other"))
  while !(await events.has("sent other typed")) { await Task.yield() }
  // The other pane's keys left while the stuck pane was still trying.
  #expect(await !events.all.contains { $0.hasPrefix("failed") })
  await gate.open()
  while !input.isIdle { try await Task.sleep(for: .milliseconds(5)) }
  try await Task.sleep(for: .milliseconds(50))
  let all = await events.all
  #expect(all.filter { $0.hasPrefix("failed") }.count == 1)
  #expect(all.last { $0.hasPrefix("failed") }?.contains("terminalNotTakingInput") == true)
  // The second input of the stuck pane was dropped with the first, not sent in a stall of its own.
  #expect(!all.contains("sent stuck second"))
  // The pane takes new input afterwards, as a new attempt.
  #expect(input.enqueue(Data("again".utf8), paneId: "other"))
  while !(await events.has("sent other again")) { await Task.yield() }
}

@Test func aPaneThatClosesInTheMiddleOfAWaitEndsItsInputAtOnceAndNobodyIsTold() async throws {
  let events = Events()
  let input = TerminalInputQueue(
    limitBytes: 64, chunkBytes: 8,
    // A wait far longer than the test: only closing the pane ends it.
    pause: { _ in
      await events.add("waiting")
      do { try await Task.sleep(for: .seconds(600)) } catch {
        await events.add("wait ended")
        throw error
      }
    },
    send: { pane, chunk in
      await events.add("sent \(pane)")
      return pane == "stuck" ? 0 : chunk.count
    },
    failed: { _ in Task { await events.add("failed") } })
  #expect(input.enqueue(Data("hello".utf8), paneId: "stuck"))
  #expect(input.enqueue(Data("typed".utf8), paneId: "other"))
  while !(await events.has("waiting")) { await Task.yield() }
  #expect(input.enqueue(Data("more".utf8), paneId: "stuck"))
  input.cancel(paneId: "stuck")
  while !(await events.has("wait ended")) { try await Task.sleep(for: .milliseconds(2)) }
  while !input.isIdle { try await Task.sleep(for: .milliseconds(5)) }
  try await Task.sleep(for: .milliseconds(50))
  let all = await events.all
  #expect(!all.contains("failed"))
  #expect(all.filter { $0 == "sent stuck" }.count == 1)
  // The queue's byte budget was given back: a whole queue of input is accepted again.
  #expect(input.enqueue(Data(repeating: 1, count: 64), paneId: "other"))
}

/// An input queue that holds its first piece until `gate` is released, and what it sent.
@MainActor private func gatedInput(
  _ client: EngineClient, gate: AsyncStream<Void>, log: Sends
) {
  client.terminalInput = TerminalInputQueue(
    limitBytes: 1 << 20, chunkBytes: 4,
    send: { _, chunk in
      await log.piece(chunk)
      if await log.pieces.count == 1 { for await _ in gate { break } }
      return chunk.count
    },
    failed: { Issue.record("Input failed: \($0.localizedDescription)") })
}

/// A paste of ten bytes in pieces of four, the first piece held back while `leaving` happens to
/// the pane, then released: every piece that was sent.
@MainActor private func piecesSent(whileLeaving leaving: (EngineClient) -> Void) async throws
  -> [Data]
{
  let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
  let (gate, release) = AsyncStream.makeStream(of: Void.self)
  let log = Sends()
  gatedInput(client, gate: gate, log: log)
  #expect(client.terminalInput.enqueue(Data("abcdefghij".utf8), paneId: "p"))
  while await log.pieces.isEmpty { await Task.yield() }
  leaving(client)
  release.yield()
  while !client.terminalInput.isIdle { try await Task.sleep(for: .milliseconds(2)) }
  return await log.pieces
}

@MainActor @Test func aViewGoingAwayDoesNotCutOffAPasteThatIsStillOnItsWay() async throws {
  // What a terminal view being dismantled does (a tab or workspace switch).
  let pieces = try await piecesSent { $0.discardTerminalPane("p") }
  #expect(
    String(decoding: pieces.reduce(into: Data()) { $0.append($1) }, as: UTF8.self) == "abcdefghij")
}

@MainActor @Test func aPaneThatIsRemovedEndsItsInputAtOnce() async throws {
  let pieces = try await piecesSent { $0.removePane("p") }
  #expect(pieces.count == 1)
}

private final class Answers: @unchecked Sendable {
  private let lock = NSLock()
  private var values: [Int]
  init(_ values: [Int]) { self.values = values }
  func next() -> Int { lock.withLock { values.removeFirst() } }
}

#if os(macOS)
  @MainActor @Test func aRetryOfAZeroAnswerIsANewRequestWithANewIdempotencyKey() async throws {
    let answers = Answers([0, 0, 3])
    let link = try await Link(answer: { request in
      guard request.method == RequestMethod.paneInput.rawValue else { return nil }
      return .object(["acceptedBytes": .integer(Int64(answers.next()))])
    })
    defer { link.stop() }
    let input = TerminalInputQueue.sending(
      through: link.channel, isConnected: { true }, pause: { _ in },
      failed: { Issue.record("Input failed: \($0.localizedDescription)") })
    #expect(input.enqueue(Data("hey".utf8), paneId: "p"))
    let server = link.server
    while !input.isIdle { try await Task.sleep(for: .milliseconds(5)) }
    let inputs = server.requests.filter { $0.method == RequestMethod.paneInput.rawValue }
    #expect(inputs.count == 3)
    let keys = inputs.compactMap { $0.params["idempotencyKey"].string }
    #expect(Set(keys).count == 3)
    #expect(Set(inputs.compactMap { $0.params["bytes"].string }).count == 1)
  }

  @MainActor @Test func aConnectionThatDiedTakesNoTryBeforeTheNextOneIsThere() async throws {
    let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
    let taking = try await Link(
      answer: { _ in .object(["acceptedBytes": .integer(1)]) }, channel: client.channel)
    defer { taking.stop() }
    let dying = try await Link(answer: { _ in nil }, channel: client.channel)
    client.connected = true
    #expect(client.canReachEngine)
    #expect(client.terminalInput.enqueue(Data("x".utf8), paneId: "p"))
    while dying.server.requests.isEmpty { try await Task.sleep(for: .milliseconds(5)) }
    // Lost with the key in flight: the wire is closed and the client still says it is connected.
    dying.wire.close()
    client.channel.pending.failAll(ClientFailure.disconnected)
    #expect(client.connected && !client.canReachEngine)
    // Three tries on the dead wire would all be over by now.
    try await Task.sleep(for: .milliseconds(300))
    #expect(!client.terminalInput.isIdle)
    client.channel.attach(taking.wire)
    while !client.terminalInput.isIdle { try await Task.sleep(for: .milliseconds(5)) }
    let keys = [dying.server, taking.server].map {
      $0.requests.compactMap { $0.params["idempotencyKey"].string }
    }
    #expect(keys[0].count == 1)
    #expect(keys[0] == keys[1])
    #expect(client.problem == nil)
    dying.stop()
  }

  @MainActor @Test func inputWhoseConnectionDoesNotComeBackFailsOnceWithNoMoreTries() async throws {
    let link = try await Link(answer: { _ in nil })
    let log = Sends()
    let input = TerminalInputQueue.sending(
      through: link.channel, isConnected: { false }, pause: { await log.waited($0) },
      failed: { error in Task { await log.failed(error) } })
    #expect(input.enqueue(Data("x".utf8), paneId: "p"))
    while link.server.requests.isEmpty { try await Task.sleep(for: .milliseconds(5)) }
    link.channel.pending.failAll(ClientFailure.disconnected)
    try await wait(for: input) { await !log.failures.isEmpty }
    #expect(await log.waits == Array(repeating: 100, count: 120))
    #expect(await log.failures.count == 1)
    #expect(link.server.requests.count == 1)
    link.stop()
  }
#endif

@MainActor @Test func whatIsTypedWithNoConnectionIsRefusedInWords() {
  let client = EngineClient(socket: "/tmp/sn-render-only/engine.sock")
  // A focus report: the terminal sent it, not the person.
  #expect(!client.type(Data("\u{1B}[I".utf8), into: "p"))
  #expect(client.problem == nil)
  #expect(!client.type(Data("l".utf8), into: "p"))
  #expect(client.problem == ClientFailure.disconnected.localizedDescription)
  #expect(client.problemIsLostConnection)
}
