import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private let notSigned =
  "This engine does not carry the Soyeht signature, so it cannot tell the Soyeht app from other programs and starts no pairing, approves none and revokes no device; install the signed engine (docs/dev-local.md)"

private let refusal = ClientFailure.remote(ErrorKind.forbidden_role.rawValue, notSigned)

private func windowAnswer() throws -> JsonValue {
  try .encoded(
    DevicePairStartResult(
      code: "code", expiresAt: "2026-12-23T12:00:00Z", uri: "soyeht-next://pair?host=a.example"))
}

private func request() throws -> PairPrompt {
  let json =
    #"{"kind":"device_pair","requestId":"r","deviceName":"Phone","fingerprint":"00","expiresAt":"2026-12-23T12:00:00Z"}"#
  return PairPrompt(try JSONDecoder().decode(DevicePairPending.self, from: Data(json.utf8)))
}

/// A client whose engine refuses every request as an unsigned one does.
@MainActor private func refusedClient() -> EngineClient {
  let client = EngineClient(socket: "/tmp/sheet-failure-\(UUID().uuidString.prefix(8)).sock")
  client.requestStub = { _, _ in throw refusal }
  return client
}

/// Holds an answer back until the test lets it go.
private actor Held {
  private var waiting: CheckedContinuation<Void, Never>?
  private var released = false

  func wait() async {
    if released { return }
    await withCheckedContinuation { waiting = $0 }
  }

  func release() {
    released = true
    waiting?.resume()
    waiting = nil
  }
}

@MainActor @Test func aRefusedPairingWindowIsSaidInTheSheetAtOnce() async {
  let client = refusedClient()
  #expect(client.pairingSheetCode == .waiting)
  client.beginPairing()
  await settle { client.pairingStart.notice != nil }

  #expect(
    client.pairingStart.notice
      == SheetNotice(message: ClientPolicy.pairingUnavailable, reason: notSigned))
  // Neither a spinner nor the window's alert, which a sheet would hide until it closed.
  #expect(client.pairingSheetCode == .failed)
  #expect(client.problem == nil)
}

@MainActor @Test func anotherTryClearsWhatThePairingSheetSaid() async throws {
  let client = refusedClient()
  client.beginPairing()
  await settle { client.pairingStart.notice != nil }

  let answer = try windowAnswer()
  client.requestStub = { _, _ in answer }
  client.beginPairing()
  #expect(client.pairingStart.notice == nil)
  #expect(client.pairingSheetCode == .waiting)
  await settle { client.pairCode != nil }
  #expect(client.pairingSheetCode == .code)
}

/// Also while the sheet is still animating out after its Close button, before it has gone.
@MainActor @Test(arguments: [false, true])
func aFailureAfterThePairingSheetClosedIsSaidByTheWindow(_ stillClosing: Bool) async {
  let client = refusedClient()
  let held = Held()
  client.requestStub = { _, _ in
    await held.wait()
    throw refusal
  }
  let start = client.beginPairing()
  if stillClosing { client.closePairingSheet() } else { client.clearPairCode() }
  await held.release()
  await start.value

  #expect(client.problem == "\(ClientPolicy.pairingUnavailable) \(notSigned)")
  #expect(client.pairingStart.notice == nil)
}

@MainActor @Test func aDecisionThatSucceedsKeepsThePairingWindowsFailure() async throws {
  let client = refusedClient()
  client.beginPairing()
  await settle { client.pairingSheetCode == .failed }

  client.requestStub = { _, _ in .object([:]) }
  let prompt = try request()
  client.pairRequests = [prompt]
  client.decidePairing(prompt, approve: false, from: client.pairingFailure)
  await settle { client.pairRequests.isEmpty }

  // No start is in flight: neither a spinner nor the instruction to scan comes back.
  #expect(client.pairingSheetCode == .failed)
  #expect(client.pairingStart.notice != nil)
}

/// The sheet closed and opened again while the first window was still being asked for.
@MainActor @Test(arguments: [true, false])
func aSupersededPairingStartIsDropped(_ firstFails: Bool) async throws {
  let client = refusedClient()
  let held = Held()
  let answer = try windowAnswer()
  let late = try JsonValue.encoded(
    DevicePairStartResult(
      code: "late", expiresAt: "2026-12-23T12:00:00Z", uri: "soyeht-next://pair?host=b.example"))
  var asked = 0
  client.requestStub = { _, _ in
    asked += 1
    if asked > 1 { return answer }
    await held.wait()
    if firstFails { throw refusal }
    return late
  }
  let first = client.beginPairing()
  await settle { asked == 1 }
  client.clearPairCode()
  client.beginPairing()
  await settle { client.pairCode != nil }

  await held.release()
  await first.value

  #expect(client.pairCode?.code == "code")
  #expect(client.pairingSheetCode == .code)
  #expect(client.pairingStart.notice == nil)
  #expect(client.problem == nil)
}

@MainActor @Test func aDenialOrARevocationThatFailsIsSaidInThePairingSheet() async throws {
  let calls: [@MainActor (EngineClient, PairPrompt) -> Void] = [
    { $0.decidePairing($1, approve: false, from: $0.pairingFailure) },
    { client, _ in client.revokeDevice("d", from: client.pairingFailure) },
  ]
  for call in calls {
    let client = refusedClient()
    let prompt = try request()
    client.pairRequests = [prompt]
    call(client, prompt)
    await settle { client.pairingFailure.notice != nil }

    #expect(client.pairingFailure.notice == SheetNotice(message: notSigned))
    #expect(client.problem == nil)
    // Nothing was decided: the request still waits.
    #expect(client.pairRequests.map(\.requestId) == ["r"])
  }
}

@MainActor @Test func aDecisionMadeOutsideTheSheetKeepsTheWindowsAlert() async throws {
  let client = refusedClient()
  client.decidePairing(try request(), approve: false)
  await settle { client.problem != nil }

  #expect(client.problem == notSigned)
  #expect(client.pairingFailure.notice == nil)
}

@MainActor @Test func aSheetsOwnSentenceHasTheEnginesWordsUnderIt() async {
  let client = refusedClient()
  let failure = SheetFailure()
  await failure.run(in: client, saying: "Could not create it.") { throw refusal }.value
  #expect(failure.notice == SheetNotice(message: "Could not create it.", reason: notSigned))

  await failure.run(in: client) {}.value
  #expect(failure.notice == nil)
}

@MainActor @Test func aCancelledCallOfASheetSaysNothing() async {
  let client = refusedClient()
  let failure = SheetFailure()
  await failure.run(in: client) { throw CancellationError() }.value
  #expect(failure.notice == nil)
  #expect(client.problem == nil)
}
