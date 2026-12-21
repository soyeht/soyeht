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
  let input = TerminalInputQueue(
    limitBytes: 1 << 20, chunkBytes: 8,
    pause: { await log.waited($0) },
    send: { _, chunk in
      await log.piece(chunk)
      return 0
    },
    failed: { error in Task { await log.failed(error) } })
  #expect(input.enqueue(Data("pasted".utf8), paneId: "p"))
  // Typed later, behind the stuck piece: it is not sent either, and nothing says it was.
  #expect(input.enqueue(Data("later".utf8), paneId: "p"))
  try await wait(for: input) { await !log.failures.isEmpty }
  let waits = try #require(vector["waitsMs"].array).compactMap(\.int)
  #expect(await log.waits == waits)
  #expect(await log.pieces.count == vector["requestsBeforeGivingUp"].int)
  // The same piece every time: nothing moved on, and what was typed later was not sent.
  let stuck = Set(await log.pieces)
  #expect(stuck.count == 1)
  let text = String(decoding: try #require(stuck.first), as: UTF8.self)
  #expect(["pasted", "pastedla"].contains(text))
  #expect(waits.reduce(0, +) >= vector["stallMs"].int ?? .max)
  #expect(ClientPolicy.terminalInputStallMs == vector["stallMs"].int)
  let failure = try #require(await log.failures.first as? ClientFailure)
  guard case .terminalNotTakingInput = failure else {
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
#endif
